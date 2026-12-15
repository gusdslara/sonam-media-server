//! Lixeira e backup guiado (Fase 7).
//!
//! Excluir pelo app move o arquivo para `DADOS/lixeira/<id>` por 30 dias; a
//! linha em `trash` guarda nome, gênero, dono, caminho, coleções e progresso
//! para restaurar com o mesmo id. Arquivos apagados direto na unidade de rede
//! (WebDAV/Explorer) não passam por aqui.
//!
//! O backup guiado entrega uma cópia consistente do banco (`VACUUM INTO`),
//! sem parar o servidor; os arquivos em si ficam na pasta `drive`.

use crate::{ApiResult, AppState, Media, admin, bad, drive, error, now, thumb_path};
use axum::{
    Json,
    body::Body,
    extract::{Path as UrlPath, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::params;
use serde::Serialize;
use std::path::PathBuf;

pub const KEEP_DAYS: i64 = 30;

fn dir(s: &AppState) -> PathBuf {
    s.root.join("lixeira")
}
fn file(s: &AppState, id: &str) -> PathBuf {
    dir(s).join(id)
}

/// Move one library item to the trash. Called by `DELETE /api/media/{id}`.
pub(crate) fn put(s: &AppState, m: &Media, from: Option<PathBuf>, by: &str) -> ApiResult<()> {
    std::fs::create_dir_all(dir(s))?;
    if let Some(from) = from.filter(|p| p.is_file()) {
        let to = file(s, &m.id);
        if std::fs::rename(&from, &to).is_err() {
            std::fs::copy(&from, &to)?;
            std::fs::remove_file(&from)?;
        }
    }
    let db = s.db.lock().unwrap();
    let (owner, mtime): (String, i64) = db.query_row(
        "SELECT owner,coalesce(mtime,0) FROM media WHERE id=?",
        [&m.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let collections: Vec<(String, i64)> = db
        .prepare("SELECT collection_id,position FROM collection_items WHERE media_id=?")?
        .query_map([&m.id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let progress: Vec<(String, f64, i64)> = db
        .prepare("SELECT user_id,seconds,updated FROM progress WHERE media_id=?")?
        .query_map([&m.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    db.execute(
        "INSERT OR REPLACE INTO trash(id,name,kind,mime,size,genre,created,owner,path,mtime,cloud_only,collections,progress,trashed,trashed_by)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            m.id,
            m.name,
            m.kind,
            m.mime,
            m.size,
            m.genre,
            m.created,
            owner,
            m.path,
            mtime,
            m.cloud_only,
            serde_json::to_string(&collections).unwrap(),
            serde_json::to_string(&progress).unwrap(),
            now(),
            by
        ],
    )?;
    db.execute("DELETE FROM media WHERE id=?", [&m.id])?;
    Ok(())
}

#[derive(Serialize)]
struct Item {
    id: String,
    name: String,
    kind: String,
    size: i64,
    path: Option<String>,
    trashed: i64,
    /// Days until it is deleted for good.
    days_left: i64,
}

/// Remove for good what has been in the trash longer than `KEEP_DAYS`.
pub(crate) fn purge_old(s: &AppState) -> rusqlite::Result<usize> {
    let old: Vec<String> = {
        let db = s.db.lock().unwrap();
        let mut q = db.prepare("SELECT id FROM trash WHERE trashed < ?")?;
        q.query_map([now() - KEEP_DAYS * 86400], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    for id in &old {
        forget(s, id)?;
    }
    Ok(old.len())
}

fn forget(s: &AppState, id: &str) -> rusqlite::Result<()> {
    let _ = std::fs::remove_file(file(s, id));
    let _ = std::fs::remove_file(thumb_path(&s.root, id));
    s.db.lock()
        .unwrap()
        .execute("DELETE FROM trash WHERE id=?", [id])?;
    Ok(())
}

pub async fn list(State(s): State<AppState>, h: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    admin(&s, &h)?;
    purge_old(&s)?;
    let items: Vec<Item> = {
        let db = s.db.lock().unwrap();
        let mut q =
            db.prepare("SELECT id,name,kind,size,path,trashed FROM trash ORDER BY trashed DESC")?;
        q.query_map([], |r| {
            let trashed: i64 = r.get(5)?;
            Ok(Item {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                size: r.get(3)?,
                path: r.get(4)?,
                trashed,
                days_left: (KEEP_DAYS - (now() - trashed) / 86400).max(0),
            })
        })?
        .collect::<Result<_, _>>()?
    };
    let bytes: i64 = items.iter().map(|i| i.size).sum();
    Ok(Json(serde_json::json!({
        "keep_days": KEEP_DAYS,
        "bytes": bytes,
        "items": items,
    })))
}

pub async fn restore(
    State(s): State<AppState>,
    h: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<serde_json::Value>> {
    admin(&s, &h)?;
    let st = s.clone();
    tokio::task::spawn_blocking(move || restore_one(&st, &id))
        .await
        .map_err(|_| bad("Não foi possível restaurar"))??;
    Ok(Json(serde_json::json!({"ok": true})))
}

type Row = (
    String,
    String,
    String,
    i64,
    String,
    i64,
    String,
    Option<String>,
    i64,
    bool,
    String,
    String,
);

fn restore_one(s: &AppState, id: &str) -> ApiResult<()> {
    let row: Row = s
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT name,kind,mime,size,genre,created,owner,path,mtime,cloud_only,collections,progress FROM trash WHERE id=?",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                ))
            },
        )
        .map_err(|_| error(StatusCode::NOT_FOUND, "Item não está na lixeira"))?;
    let (name, kind, mime, size, genre, created, owner, path, _mtime, cloud_only, cols, prog) = row;
    let _guard = s.scanning.lock().unwrap_or_else(|e| e.into_inner());
    let stored = file(s, id);
    // Back to where it was; if that place was taken meanwhile, next to it.
    let (rel, mtime) = match (&path, stored.is_file()) {
        (Some(p), true) => {
            let want = drive::root(s).join(p);
            let parent = want
                .parent()
                .map(PathBuf::from)
                .unwrap_or_else(|| drive::root(s));
            std::fs::create_dir_all(&parent)?;
            let file_name = want
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| name.clone());
            let target = drive::unique_free(s, &parent, &file_name);
            if std::fs::rename(&stored, &target).is_err() {
                std::fs::copy(&stored, &target)?;
                std::fs::remove_file(&stored)?;
            }
            (drive::relative(s, &target), drive::mtime_of(&target))
        }
        (None, true) => {
            let target = s.root.join("media").join(id);
            std::fs::rename(&stored, &target)?;
            (None, drive::mtime_of(&target))
        }
        // Only in Google Drive: the row comes back, the bytes stay there.
        (p, false) if cloud_only => (p.clone(), 0),
        _ => {
            return Err(error(
                StatusCode::GONE,
                "O arquivo da lixeira sumiu do disco",
            ));
        }
    };
    let db = s.db.lock().unwrap();
    db.execute(
        "INSERT INTO media(id,name,kind,mime,size,genre,created,owner,path,mtime,cloud_only) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
        params![id, name, kind, mime, size, genre, created, owner, rel, mtime, cloud_only],
    )?;
    for (c, pos) in serde_json::from_str::<Vec<(String, i64)>>(&cols).unwrap_or_default() {
        let _ = db.execute(
            "INSERT OR IGNORE INTO collection_items(collection_id,media_id,position) SELECT ?,?,? WHERE EXISTS(SELECT 1 FROM collections WHERE id=?1)",
            params![c, id, pos],
        );
    }
    for (u, sec, upd) in serde_json::from_str::<Vec<(String, f64, i64)>>(&prog).unwrap_or_default()
    {
        let _ = db.execute(
            "INSERT OR IGNORE INTO progress(user_id,media_id,seconds,updated) SELECT ?,?,?,? WHERE EXISTS(SELECT 1 FROM users WHERE id=?1)",
            params![u, id, sec, upd],
        );
    }
    db.execute("DELETE FROM trash WHERE id=?", [id])?;
    Ok(())
}

pub async fn remove(
    State(s): State<AppState>,
    h: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<serde_json::Value>> {
    admin(&s, &h)?;
    forget(&s, &id)?;
    Ok(Json(serde_json::json!({"ok": true})))
}

pub async fn empty(State(s): State<AppState>, h: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    admin(&s, &h)?;
    let ids: Vec<String> = {
        let db = s.db.lock().unwrap();
        let mut q = db.prepare("SELECT id FROM trash")?;
        q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for id in &ids {
        forget(&s, id)?;
    }
    Ok(Json(serde_json::json!({"ok": true, "removed": ids.len()})))
}

/// What a full backup needs, for the guided screen.
pub async fn backup_status(
    State(s): State<AppState>,
    h: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    admin(&s, &h)?;
    let (files, bytes, last): (i64, i64, Option<String>) = {
        let db = s.db.lock().unwrap();
        let (f, b) = db.query_row(
            "SELECT count(*),coalesce(sum(size),0) FROM media WHERE cloud_only=0",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let last = db
            .query_row(
                "SELECT value FROM settings WHERE key='last_backup'",
                [],
                |r| r.get(0),
            )
            .ok();
        (f, b, last)
    };
    let db_bytes = std::fs::metadata(s.root.join("library.sqlite3"))
        .map(|m| m.len())
        .unwrap_or(0);
    Ok(Json(serde_json::json!({
        "data_dir": s.root.display().to_string(),
        "drive_dir": drive::root(&s).display().to_string(),
        "files": files,
        "bytes": bytes,
        "database_bytes": db_bytes,
        "last_backup": last.and_then(|v| v.parse::<i64>().ok()),
    })))
}

/// `GET /api/backup/database`: consistent copy of the database (profiles,
/// collections, progress, settings), made while the server keeps running.
pub async fn backup_database(State(s): State<AppState>, h: HeaderMap) -> ApiResult<Response> {
    admin(&s, &h)?;
    let tmp = s.root.join(format!("backup-{}.sqlite3", crate::id()));
    {
        let db = s.db.lock().unwrap();
        db.execute("VACUUM INTO ?", [tmp.to_string_lossy()])?;
        db.execute(
            "INSERT INTO settings(key,value) VALUES('last_backup',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [now().to_string()],
        )?;
    }
    let bytes = tokio::fs::read(&tmp).await;
    let _ = tokio::fs::remove_file(&tmp).await;
    let bytes = bytes?;
    let day = chrono_day(now());
    Ok((
        [
            (header::CONTENT_TYPE, "application/vnd.sqlite3".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"sonam-banco-{day}.sqlite3\""),
            ),
        ],
        Body::from(bytes),
    )
        .into_response())
}

/// YYYY-MM-DD (UTC) without a date crate.
fn chrono_day(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    #[test]
    fn day_names() {
        assert_eq!(super::chrono_day(0), "1970-01-01");
        assert_eq!(super::chrono_day(1_797_292_800), "2026-12-15");
        assert_eq!(super::chrono_day(951_782_400), "2000-02-29");
    }
}
