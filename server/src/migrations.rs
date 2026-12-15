//! Versioned schema migrations, applied at boot before the port opens.
//!
//! Rules:
//! - Every change to the schema is a new entry in [`MIGRATIONS`] with the next
//!   version number. Never edit or reorder an entry that was released: the
//!   checksum of each applied migration is stored and verified on every boot,
//!   and a mismatch stops the server.
//! - Each migration runs in its own transaction and is recorded in
//!   `schema_migrations` in that same transaction.
//! - A database written by a newer Sonam (unknown version) is refused instead
//!   of being silently used by an older binary.
//! - Before applying anything to a database that already has data, a copy is
//!   written next to it (`library.sqlite3.bak-v<N>`, `VACUUM INTO`).

use rusqlite::{Connection, Transaction, params};
use sha2::{Digest, Sha256};
use std::path::Path;

pub enum Up {
    Sql(&'static str),
    /// For changes plain SQL cannot express idempotently (the baseline, which
    /// must adopt databases created before migrations existed).
    Code(&'static str, fn(&Transaction) -> rusqlite::Result<()>),
}

pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub up: Up,
}

impl Migration {
    fn checksum(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.name.as_bytes());
        match &self.up {
            Up::Sql(sql) => h.update(sql.as_bytes()),
            Up::Code(tag, _) => h.update(tag.as_bytes()),
        }
        hex::encode(h.finalize())
    }
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "baseline",
        up: Up::Code(
            concat!(
                "baseline-v1:",
                include_str!("../migrations/0001_baseline.sql")
            ),
            baseline,
        ),
    },
    Migration {
        version: 2,
        name: "devices_and_quotas",
        up: Up::Sql(include_str!("../migrations/0002_devices_and_quotas.sql")),
    },
    Migration {
        version: 3,
        name: "resumable_uploads",
        up: Up::Sql(include_str!("../migrations/0003_resumable_uploads.sql")),
    },
    Migration {
        version: 4,
        name: "torrents",
        up: Up::Sql(include_str!("../migrations/0004_torrents.sql")),
    },
    Migration {
        version: 5,
        name: "trash",
        up: Up::Sql(include_str!("../migrations/0005_trash.sql")),
    },
];

/// Schema of v0.1.x plus the columns that used to be added on the fly.
/// Idempotent, so it adopts both empty and pre-migration databases.
fn baseline(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("../migrations/0001_baseline.sql"))?;
    let has = |table: &str, column: &str| -> rusqlite::Result<bool> {
        tx.prepare("SELECT 1 FROM pragma_table_info(?1) WHERE name=?2")?
            .exists(params![table, column])
    };
    if !has("media", "path")? {
        tx.execute_batch(
            "ALTER TABLE media ADD COLUMN path TEXT;
             ALTER TABLE media ADD COLUMN mtime INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    tx.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS media_path ON media(path) WHERE path IS NOT NULL;",
    )?;
    if !has("media", "cloud_only")? {
        tx.execute_batch("ALTER TABLE media ADD COLUMN cloud_only INTEGER NOT NULL DEFAULT 0;")?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS cloud(
            id TEXT PRIMARY KEY,
            key TEXT NOT NULL UNIQUE,
            media_id TEXT,
            path TEXT NOT NULL,
            name TEXT NOT NULL,
            kind TEXT NOT NULL,
            mime TEXT NOT NULL,
            size INTEGER NOT NULL,
            mtime INTEGER NOT NULL,
            genre TEXT NOT NULL DEFAULT '',
            created INTEGER NOT NULL,
            md5 TEXT NOT NULL,
            drive_id TEXT NOT NULL,
            uploaded INTEGER NOT NULL,
            lost INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS cloud_media ON cloud(media_id);
        CREATE TABLE IF NOT EXISTS cloud_folders(path TEXT PRIMARY KEY, drive_id TEXT NOT NULL);",
    )
}

#[derive(Debug)]
pub enum Error {
    Db(rusqlite::Error),
    Changed { version: i64, name: String },
    Newer { version: i64 },
    Backup(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Db(e) => write!(f, "migração do banco falhou: {e}"),
            Error::Changed { version, name } => write!(
                f,
                "a migração {version} ({name}) aplicada neste banco é diferente da desta versão do Sonam"
            ),
            Error::Newer { version } => write!(
                f,
                "o banco foi atualizado por um Sonam mais novo (migração {version}); instale a versão mais recente"
            ),
            Error::Backup(e) => write!(f, "não foi possível copiar o banco antes de migrar: {e}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Db(e)
    }
}

/// Connection-level settings; run on every open, outside any transaction.
pub fn configure(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;")
}

/// Applies the pending migrations. `file` is the database path, used for the
/// safety copy; `None` (tests, in-memory) skips the copy.
pub fn run(db: &mut Connection, file: Option<&Path>) -> Result<Vec<i64>, Error> {
    run_list(db, file, MIGRATIONS)
}

pub fn run_list(
    db: &mut Connection,
    file: Option<&Path>,
    list: &[Migration],
) -> Result<Vec<i64>, Error> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations(
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            checksum TEXT NOT NULL,
            applied INTEGER NOT NULL
        );",
    )?;
    let applied: Vec<(i64, String)> = {
        let mut q =
            db.prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (version, checksum) in &applied {
        match list.iter().find(|m| m.version == *version) {
            None => return Err(Error::Newer { version: *version }),
            Some(m) if &m.checksum() != checksum => {
                return Err(Error::Changed {
                    version: m.version,
                    name: m.name.into(),
                });
            }
            Some(_) => {}
        }
    }
    let pending: Vec<&Migration> = list
        .iter()
        .filter(|m| !applied.iter().any(|(v, _)| *v == m.version))
        .collect();
    if pending.is_empty() {
        return Ok(vec![]);
    }
    if let Some(file) = file {
        let has_data: bool = db.query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE type='table' AND name <> 'schema_migrations'",
            [],
            |r| r.get(0),
        )?;
        if has_data {
            let target = file.with_file_name(format!(
                "{}.bak-v{}",
                file.file_name().and_then(|n| n.to_str()).unwrap_or("db"),
                applied.last().map(|(v, _)| *v).unwrap_or(0)
            ));
            let _ = std::fs::remove_file(&target);
            db.execute("VACUUM INTO ?1", [target.to_string_lossy()])
                .map_err(|e| Error::Backup(e.to_string()))?;
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut done = vec![];
    for m in pending {
        let tx = db.transaction()?;
        match &m.up {
            Up::Sql(sql) => tx.execute_batch(sql)?,
            Up::Code(_, f) => f(&tx)?,
        }
        tx.execute(
            "INSERT INTO schema_migrations(version, name, checksum, applied) VALUES(?,?,?,?)",
            params![m.version, m.name, m.checksum(), now],
        )?;
        tx.commit()?;
        done.push(m.version);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        configure(&db).unwrap();
        db
    }

    #[test]
    fn fresh_database_gets_every_migration_once() {
        let mut db = open();
        let all: Vec<i64> = MIGRATIONS.iter().map(|m| m.version).collect();
        assert_eq!(run(&mut db, None).unwrap(), all);
        assert!(
            run(&mut db, None).unwrap().is_empty(),
            "second boot applies nothing"
        );
        let path: bool = db
            .prepare("SELECT 1 FROM pragma_table_info('media') WHERE name='path'")
            .unwrap()
            .exists([])
            .unwrap();
        assert!(path);
    }

    #[test]
    fn adopts_a_database_from_before_migrations() {
        let mut db = open();
        // v0.1.0 layout: tables from the old schema.sql and data in them, no
        // `path`/`cloud_only` columns, no schema_migrations.
        db.execute_batch(include_str!("../migrations/0001_baseline.sql"))
            .unwrap();
        db.execute(
            "INSERT INTO users(id,name,password,admin) VALUES('u','ana','x',1)",
            [],
        )
        .unwrap();
        run(&mut db, None).unwrap();
        let name: String = db
            .query_row("SELECT name FROM users WHERE id='u'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "ana", "existing rows survive");
        db.execute(
            "INSERT INTO media(id,name,kind,mime,size,created,owner,path,cloud_only) VALUES('m','a','video','video/mp4',1,0,'u','Vídeos/a.mp4',0)",
            [],
        )
        .unwrap();
    }

    #[test]
    fn edited_migration_stops_the_boot() {
        let mut db = open();
        run(&mut db, None).unwrap();
        db.execute(
            "UPDATE schema_migrations SET checksum='tampered' WHERE version=1",
            [],
        )
        .unwrap();
        assert!(matches!(
            run(&mut db, None),
            Err(Error::Changed { version: 1, .. })
        ));
    }

    #[test]
    fn database_from_a_newer_version_is_refused() {
        let mut db = open();
        run(&mut db, None).unwrap();
        db.execute(
            "INSERT INTO schema_migrations VALUES(999,'future','x',0)",
            [],
        )
        .unwrap();
        assert!(matches!(
            run(&mut db, None),
            Err(Error::Newer { version: 999 })
        ));
    }

    #[test]
    fn failed_migration_rolls_back_and_is_not_recorded() {
        let mut db = open();
        let list = [
            Migration {
                version: 1,
                name: "ok",
                up: Up::Sql("CREATE TABLE a(x);"),
            },
            Migration {
                version: 2,
                name: "broken",
                up: Up::Sql("CREATE TABLE b(x); THIS IS NOT SQL;"),
            },
        ];
        assert!(run_list(&mut db, None, &list).is_err());
        let b: bool = db
            .prepare("SELECT 1 FROM sqlite_master WHERE name='b'")
            .unwrap()
            .exists([])
            .unwrap();
        assert!(!b, "partial migration rolled back");
        let versions: i64 = db
            .query_row("SELECT max(version) FROM schema_migrations", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(versions, 1);
    }

    #[test]
    fn copies_the_database_before_migrating_existing_data() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("library.sqlite3");
        let mut db = Connection::open(&file).unwrap();
        configure(&db).unwrap();
        db.execute_batch("CREATE TABLE users(id TEXT);").unwrap();
        let list = [Migration {
            version: 1,
            name: "one",
            up: Up::Sql("CREATE TABLE c(x);"),
        }];
        run_list(&mut db, Some(&file), &list).unwrap();
        assert!(dir.path().join("library.sqlite3.bak-v0").exists());
    }
}
