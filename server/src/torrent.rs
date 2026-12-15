//! Torrent downloads made by the server itself (Fase 6).
//!
//! - Only admins and profiles with `can_torrent` may add them; only magnet
//!   links or `.torrent` files are accepted (no URLs fetched by the server).
//! - The metadata is read first: the size is checked against the profile's
//!   quota and the free disk before any byte is downloaded.
//! - Bytes go to `DADOS/torrents/incomplete/<id>/`, never to the drive. When
//!   complete, only files recognised as photo, music or video by their
//!   content (`sniff`) are moved to the drive's type folder and indexed;
//!   everything else (executables, archives, text) is discarded.
//! - No seeding: upload is throttled to a trickle while downloading and the
//!   torrent leaves the session once complete. No incoming port or UPnP: the
//!   router is never changed.
//! - The engine is a port (`Engine`), with librqbit as the adapter behind the
//!   `torrent` cargo feature, off in the phone build. `SONAM_TORRENTS=off`
//!   also turns it off.

use crate::{ApiResult, AppState, User, bad, error, now};
use axum::{
    Json,
    extract::{Multipart, Path as UrlPath, State},
    http::{HeaderMap, StatusCode},
};
use rusqlite::params;
use serde::Serialize;
use std::{
    future::Future,
    net::SocketAddr,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::Duration,
};

pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What to download: `.torrent` bytes or a magnet link, plus peer hints.
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub torrent: Option<Vec<u8>>,
    pub magnet: Option<String>,
    pub peers: Vec<SocketAddr>,
}

#[derive(Clone, Debug)]
pub struct Meta {
    pub hash: String,
    pub name: String,
    pub total: u64,
    /// The `.torrent` itself, so a magnet is not resolved again on restart.
    pub torrent: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    /// Bytes per second.
    pub speed: u64,
    pub finished: bool,
    pub error: Option<String>,
}

/// Port: anything able to download a torrent into a folder.
pub trait Engine: Send + Sync {
    fn resolve<'a>(&'a self, src: &'a Source) -> Fut<'a, Result<Meta, String>>;
    fn start<'a>(
        &'a self,
        torrent: &'a [u8],
        peers: &'a [SocketAddr],
        dir: &'a Path,
        paused: bool,
    ) -> Fut<'a, Result<(), String>>;
    fn progress(&self, hash: &str) -> Option<Progress>;
    fn pause<'a>(&'a self, hash: &'a str) -> Fut<'a, Result<(), String>>;
    fn resume<'a>(&'a self, hash: &'a str) -> Fut<'a, Result<(), String>>;
    /// Forget the torrent; its files are removed when `delete_files`.
    fn remove<'a>(&'a self, hash: &'a str, delete_files: bool) -> Fut<'a, Result<(), String>>;
}

#[derive(Default)]
pub struct Manager {
    engine: tokio::sync::OnceCell<Option<Arc<dyn Engine>>>,
    worker: std::sync::Once,
}
pub type Shared = Arc<Manager>;

pub fn compiled() -> bool {
    cfg!(feature = "torrent")
}
fn enabled() -> bool {
    compiled() && crate::env_var("TORRENTS").as_deref() != Ok("off")
}

fn dir(s: &AppState) -> PathBuf {
    s.root.join("torrents")
}
fn incomplete(s: &AppState, id: &str) -> PathBuf {
    dir(s).join("incomplete").join(id)
}
fn torrent_file(s: &AppState, id: &str) -> PathBuf {
    dir(s).join(format!("{id}.torrent"))
}

/// The engine, created on first use; also starts the worker that follows
/// downloads and resumes the unfinished ones after a restart.
pub async fn engine(s: &AppState) -> Option<Arc<dyn Engine>> {
    let e = s
        .torrents
        .engine
        .get_or_init(|| async {
            if !enabled() {
                return None;
            }
            match make_engine(&dir(s)).await {
                Ok(e) => {
                    // Before any new download is added: only rows from
                    // before this start are resumed.
                    resume_all(s, &e).await;
                    Some(e)
                }
                Err(err) => {
                    eprintln!("torrent: {err}");
                    None
                }
            }
        })
        .await
        .clone()?;
    s.torrents.worker.call_once(|| {
        tokio::spawn(worker(s.clone(), e.clone()));
    });
    Some(e)
}

/// Resume downloads at boot without waiting for the first request.
pub fn boot(s: &AppState) {
    let pending: i64 = s
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM torrents WHERE state IN ('metadata','downloading','paused','importing')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if pending > 0 && enabled() {
        let s = s.clone();
        tokio::spawn(async move {
            engine(&s).await;
        });
    }
}

#[cfg(feature = "torrent")]
async fn make_engine(base: &Path) -> Result<Arc<dyn Engine>, String> {
    rqbit::RqbitEngine::new(base)
        .await
        .map(|e| Arc::new(e) as Arc<dyn Engine>)
}
#[cfg(not(feature = "torrent"))]
async fn make_engine(_: &Path) -> Result<Arc<dyn Engine>, String> {
    Err("torrent não incluído nesta versão".into())
}

/// `x.pe=ip:port` peer hints of a magnet link (BEP 9), at most 20.
pub fn magnet_peers(magnet: &str) -> Vec<SocketAddr> {
    magnet
        .split_once('?')
        .map(|(_, q)| q)
        .unwrap_or("")
        .split('&')
        .filter_map(|kv| kv.strip_prefix("x.pe="))
        .filter_map(|v| v.replace("%3A", ":").replace("%3a", ":").parse().ok())
        .take(20)
        .collect()
}

fn valid_magnet(m: &str) -> bool {
    m.len() <= 8192
        && m.starts_with("magnet:?")
        && m.split(['?', '&'])
            .any(|kv| kv.starts_with("xt=urn:btih:") || kv.starts_with("xt=urn:btmh:"))
}

#[derive(Serialize)]
pub struct Row {
    id: String,
    user_id: String,
    user: String,
    name: String,
    state: String,
    total: i64,
    done: i64,
    speed: i64,
    error: String,
    imported: i64,
    skipped: i64,
    created: i64,
    finished: Option<i64>,
}

fn allowed(u: &User) -> ApiResult<()> {
    if u.admin || u.can_torrent {
        Ok(())
    } else {
        Err(error(
            StatusCode::FORBIDDEN,
            "Este perfil não pode baixar torrents. Peça ao administrador.",
        ))
    }
}
fn unavailable() -> crate::ApiError {
    error(
        StatusCode::NOT_IMPLEMENTED,
        "Downloads por torrent não estão disponíveis neste servidor",
    )
}

pub async fn list(State(s): State<AppState>, h: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let u = crate::authenticate(&s, &h)?;
    let rows: Vec<Row> = {
        let db = s.db.lock().unwrap();
        let mut q = db.prepare(
            "SELECT t.id,t.user_id,coalesce(u.name,''),t.name,t.state,t.total,t.done,t.speed,t.error,t.imported,t.skipped,t.created,t.finished
             FROM torrents t LEFT JOIN users u ON u.id=t.user_id
             WHERE ?1 OR t.user_id=?2 ORDER BY t.created DESC",
        )?;
        q.query_map(params![u.admin, u.id], |r| {
            Ok(Row {
                id: r.get(0)?,
                user_id: r.get(1)?,
                user: r.get(2)?,
                name: r.get(3)?,
                state: r.get(4)?,
                total: r.get(5)?,
                done: r.get(6)?,
                speed: r.get(7)?,
                error: r.get(8)?,
                imported: r.get(9)?,
                skipped: r.get(10)?,
                created: r.get(11)?,
                finished: r.get(12)?,
            })
        })?
        .collect::<Result<_, _>>()?
    };
    Ok(Json(serde_json::json!({
        "available": enabled(),
        "allowed": u.admin || u.can_torrent,
        "items": rows,
    })))
}

/// `POST /api/torrents`: JSON `{"magnet": "..."}` or a multipart `.torrent`.
pub async fn add(
    State(s): State<AppState>,
    h: HeaderMap,
    req: axum::extract::Request,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    let u = crate::authenticate(&s, &h)?;
    allowed(&u)?;
    if !enabled() {
        return Err(unavailable());
    }
    let multipart = h
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("multipart/"));
    let src = if multipart {
        let mut mp = <Multipart as axum::extract::FromRequest<()>>::from_request(req, &())
            .await
            .map_err(|_| bad("Envio inválido"))?;
        let mut bytes = None;
        while let Some(field) = mp.next_field().await.map_err(|_| bad("Envio inválido"))? {
            let data = field
                .bytes()
                .await
                .map_err(|_| bad("Arquivo grande demais"))?;
            if data.len() > 8 * 1024 * 1024 {
                return Err(bad("Arquivo .torrent grande demais"));
            }
            if !data.starts_with(b"d") {
                return Err(bad("Isso não é um arquivo .torrent"));
            }
            bytes = Some(data.to_vec());
            break;
        }
        Source {
            torrent: Some(bytes.ok_or_else(|| bad("Escolha um arquivo .torrent"))?),
            ..Default::default()
        }
    } else {
        let body = axum::body::to_bytes(req.into_body(), 16 * 1024)
            .await
            .map_err(|_| bad("Pedido grande demais"))?;
        let v: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| bad("Pedido inválido"))?;
        let magnet = v["magnet"].as_str().unwrap_or("").trim().to_string();
        if !valid_magnet(&magnet) {
            return Err(bad("Cole um link magnet (começa com magnet:?xt=urn:btih:)"));
        }
        Source {
            peers: magnet_peers(&magnet),
            magnet: Some(magnet),
            torrent: None,
        }
    };
    let engine = engine(&s).await.ok_or_else(unavailable)?;
    let id = crate::id();
    std::fs::create_dir_all(dir(&s)).map_err(|_| bad("Não foi possível criar a pasta"))?;
    s.db.lock().unwrap().execute(
        "INSERT INTO torrents(id,user_id,name,source,magnet,state,created) VALUES(?,?,?,?,?,'metadata',?)",
        params![
            id,
            u.id,
            src.magnet.as_deref().and_then(magnet_name).unwrap_or_default(),
            if src.torrent.is_some() { "file" } else { "magnet" },
            src.magnet,
            now()
        ],
    )?;
    tokio::spawn(begin(s.clone(), engine, id.clone(), u, src));
    Ok((StatusCode::ACCEPTED, Json(serde_json::json!({"id": id}))))
}

fn magnet_name(m: &str) -> Option<String> {
    m.split(['?', '&'])
        .find_map(|kv| kv.strip_prefix("dn="))
        .map(|v| percent_decode(&v.replace('+', " ")))
}
fn percent_decode(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(h) = v
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(h);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn fail(s: &AppState, id: &str, msg: &str) {
    let _ = s.db.lock().unwrap().execute(
        "UPDATE torrents SET state='error',error=?,speed=0 WHERE id=?",
        params![msg, id],
    );
}

/// Read the metadata, check room, then start downloading.
async fn begin(s: AppState, engine: Arc<dyn Engine>, id: String, u: User, src: Source) {
    let meta = match tokio::time::timeout(Duration::from_secs(180), engine.resolve(&src)).await {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => return fail(&s, &id, &format!("Torrent inválido: {e}")),
        Err(_) => {
            return fail(
                &s,
                &id,
                "Ninguém respondeu com os dados deste magnet em 3 minutos. Tente de novo mais tarde.",
            );
        }
    };
    let duplicate: Option<String> =
        s.db.lock()
            .unwrap()
            .query_row(
                "SELECT id FROM torrents WHERE info_hash=? AND id<>?",
                params![meta.hash, id],
                |r| r.get(0),
            )
            .ok();
    if duplicate.is_some() {
        return fail(&s, &id, "Este torrent já está na lista");
    }
    // Room for the whole download, under the profile quota and the disk.
    if let Err(e) = crate::storage::check_room(&s, &u, meta.total) {
        return fail(&s, &id, &e.1);
    }
    if let (Some(free), _) = crate::drive::free_space(&s.root)
        && free < meta.total.saturating_add(crate::storage::RESERVE)
    {
        return fail(&s, &id, "Não há espaço livre no disco para este download");
    }
    if std::fs::write(torrent_file(&s, &id), &meta.torrent).is_err() {
        return fail(&s, &id, "Não foi possível salvar o torrent");
    }
    let _ = s.db.lock().unwrap().execute(
        "UPDATE torrents SET info_hash=?,name=?,total=?,state='downloading' WHERE id=?",
        params![meta.hash, meta.name, meta.total as i64, id],
    );
    let target = incomplete(&s, &id);
    let _ = std::fs::create_dir_all(&target);
    if let Err(e) = engine
        .start(&meta.torrent, &src.peers, &target, false)
        .await
    {
        fail(&s, &id, &format!("Não foi possível iniciar: {e}"));
    }
}

struct Active {
    id: String,
    hash: String,
    state: String,
    user_id: String,
    name: String,
}

/// Follows downloads: progress, completion and import into the drive.
async fn worker(s: AppState, engine: Arc<dyn Engine>) {
    loop {
        let rows: Vec<Active> = {
            let db = s.db.lock().unwrap();
            let mut q = match db.prepare(
                "SELECT id,info_hash,state,user_id,name FROM torrents WHERE state IN ('downloading','importing') AND info_hash IS NOT NULL",
            ) {
                Ok(q) => q,
                Err(_) => break,
            };
            q.query_map([], |r| {
                Ok(Active {
                    id: r.get(0)?,
                    hash: r.get(1)?,
                    state: r.get(2)?,
                    user_id: r.get(3)?,
                    name: r.get(4)?,
                })
            })
            .and_then(|r| r.collect())
            .unwrap_or_default()
        };
        for t in rows {
            if t.state == "importing" {
                finish(&s, &engine, &t).await;
                continue;
            }
            let Some(p) = engine.progress(&t.hash) else {
                continue;
            };
            if let Some(e) = p.error {
                fail(&s, &t.id, &format!("O download parou: {e}"));
                continue;
            }
            let _ = s.db.lock().unwrap().execute(
                "UPDATE torrents SET done=?,total=max(total,?),speed=? WHERE id=? AND state='downloading'",
                params![p.done as i64, p.total as i64, p.speed as i64, t.id],
            );
            if p.finished {
                let _ = s.db.lock().unwrap().execute(
                    "UPDATE torrents SET state='importing',speed=0 WHERE id=?",
                    [&t.id],
                );
                finish(&s, &engine, &t).await;
            }
        }
        tokio::time::sleep(Duration::from_millis(if cfg!(test) { 200 } else { 1000 })).await;
    }
}

async fn resume_all(s: &AppState, engine: &Arc<dyn Engine>) {
    let rows: Vec<(String, String, String)> = {
        let db = s.db.lock().unwrap();
        let mut q = match db.prepare(
            "SELECT id,state,coalesce(magnet,'') FROM torrents WHERE state IN ('metadata','downloading','paused')",
        ) {
            Ok(q) => q,
            Err(_) => return,
        };
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .and_then(|r| r.collect())
            .unwrap_or_default()
    };
    for (id, state, magnet) in rows {
        let Ok(bytes) = std::fs::read(torrent_file(s, &id)) else {
            // Metadata never arrived: the magnet is asked again by the user.
            fail(
                s,
                &id,
                "O servidor reiniciou antes de receber os dados. Adicione de novo.",
            );
            continue;
        };
        let peers = magnet_peers(&magnet);
        let target = incomplete(s, &id);
        let _ = std::fs::create_dir_all(&target);
        if let Err(e) = engine
            .start(&bytes, &peers, &target, state == "paused")
            .await
        {
            fail(s, &id, &format!("Não foi possível retomar: {e}"));
        }
    }
}

async fn finish(s: &AppState, engine: &Arc<dyn Engine>, t: &Active) {
    // Stop sharing and release the files before moving them.
    let _ = engine.remove(&t.hash, false).await;
    let st = s.clone();
    let (id, name, user) = (t.id.clone(), t.name.clone(), t.user_id.clone());
    let result =
        tokio::task::spawn_blocking(move || import(&st, &incomplete(&st, &id), &name, &user)).await;
    match result {
        Ok(Ok((imported, skipped))) => {
            let _ = std::fs::remove_dir_all(incomplete(s, &t.id));
            let _ = std::fs::remove_file(torrent_file(s, &t.id));
            let _ = s.db.lock().unwrap().execute(
                "UPDATE torrents SET state='done',done=total,imported=?,skipped=?,finished=? WHERE id=?",
                params![imported, skipped, now(), t.id],
            );
        }
        Ok(Err(e)) => fail(
            s,
            &t.id,
            &format!("Não foi possível guardar os arquivos: {e}"),
        ),
        Err(_) => fail(s, &t.id, "Não foi possível guardar os arquivos"),
    }
}

/// Moves recognised media from a finished download into the drive, in a
/// folder named after the torrent, and indexes it for `owner`. Returns
/// (imported, skipped). Symlinks, hidden files and anything not recognised
/// by content are skipped.
pub(crate) fn import(
    s: &AppState,
    from: &Path,
    name: &str,
    owner: &str,
) -> std::io::Result<(i64, i64)> {
    let mut files = vec![];
    collect(from, PathBuf::new(), 0, &mut files);
    let folder = crate::drive::safe_name(if name.trim().is_empty() {
        "Torrent"
    } else {
        name
    });
    let (mut imported, mut skipped) = (0i64, 0i64);
    let mut placed = vec![];
    for rel in files {
        let full = from.join(&rel);
        let mut head = [0u8; 64];
        let n = std::fs::File::open(&full)
            .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
            .unwrap_or(0);
        let Some((kind, _)) = crate::sniff(&head[..n]) else {
            skipped += 1;
            continue;
        };
        // Keep the torrent's own sub-folders, each part made safe.
        let mut dir = crate::drive::root(s)
            .join(crate::drive::folder_for_kind(kind))
            .join(&folder);
        let parts: Vec<String> = rel
            .components()
            .map(|c| crate::drive::safe_name(&c.as_os_str().to_string_lossy()))
            .collect();
        let (file, subdirs) = parts.split_last().expect("file has a name");
        // The torrent's top folder usually repeats its name: do not nest twice.
        let subdirs = match subdirs.first() {
            Some(first) if *first == folder => &subdirs[1..],
            _ => subdirs,
        };
        for d in subdirs {
            dir = dir.join(d);
        }
        std::fs::create_dir_all(&dir)?;
        let target = crate::drive::unique_free(s, &dir, file);
        if std::fs::rename(&full, &target).is_err() {
            std::fs::copy(&full, &target)?;
            let _ = std::fs::remove_file(&full);
        }
        if let Some(r) = crate::drive::relative(s, &target) {
            placed.push(r);
        }
        imported += 1;
    }
    crate::drive::scan(s).map_err(std::io::Error::other)?;
    let db = s.db.lock().unwrap();
    for rel in placed {
        let _ = db.execute("UPDATE media SET owner=? WHERE path=?", params![owner, rel]);
    }
    Ok((imported, skipped))
}

fn collect(dir: &Path, rel: PathBuf, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 12 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(meta) = e.path().symlink_metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect(&e.path(), rel.join(&name), depth + 1, out);
        } else if meta.is_file() {
            out.push(rel.join(&name));
        }
    }
}

fn owned_row(s: &AppState, u: &User, id: &str) -> ApiResult<(Option<String>, String)> {
    s.db.lock()
        .unwrap()
        .query_row(
            "SELECT info_hash,state FROM torrents WHERE id=? AND (?2 OR user_id=?3)",
            params![id, u.admin, u.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| error(StatusCode::NOT_FOUND, "Download não encontrado"))
}

pub async fn pause(
    State(s): State<AppState>,
    h: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let u = crate::authenticate(&s, &h)?;
    allowed(&u)?;
    let (hash, state) = owned_row(&s, &u, &id)?;
    let (Some(hash), "downloading") = (hash, state.as_str()) else {
        return Err(bad("Só dá para pausar um download em andamento"));
    };
    let e = engine(&s).await.ok_or_else(unavailable)?;
    e.pause(&hash).await.map_err(|e| bad(&e))?;
    s.db.lock().unwrap().execute(
        "UPDATE torrents SET state='paused',speed=0 WHERE id=?",
        [&id],
    )?;
    Ok(Json(serde_json::json!({"ok": true})))
}

pub async fn resume(
    State(s): State<AppState>,
    h: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let u = crate::authenticate(&s, &h)?;
    allowed(&u)?;
    let (hash, state) = owned_row(&s, &u, &id)?;
    let (Some(hash), "paused") = (hash, state.as_str()) else {
        return Err(bad("Este download não está pausado"));
    };
    let e = engine(&s).await.ok_or_else(unavailable)?;
    e.resume(&hash).await.map_err(|e| bad(&e))?;
    s.db.lock()
        .unwrap()
        .execute("UPDATE torrents SET state='downloading' WHERE id=?", [&id])?;
    Ok(Json(serde_json::json!({"ok": true})))
}

/// Cancel (and delete what was downloaded) or clear a finished entry.
pub async fn remove(
    State(s): State<AppState>,
    h: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let u = crate::authenticate(&s, &h)?;
    allowed(&u)?;
    let (hash, _) = owned_row(&s, &u, &id)?;
    if let Some(hash) = hash
        && let Some(e) = s.torrents.engine.get().cloned().flatten()
    {
        let _ = e.remove(&hash, true).await;
    }
    let _ = std::fs::remove_dir_all(incomplete(&s, &id));
    let _ = std::fs::remove_file(torrent_file(&s, &id));
    s.db.lock()
        .unwrap()
        .execute("DELETE FROM torrents WHERE id=?", [&id])?;
    Ok(Json(serde_json::json!({"ok": true})))
}

#[cfg(feature = "torrent")]
mod rqbit {
    use super::*;
    use librqbit::{
        AddTorrent, AddTorrentOptions, AddTorrentResponse, Session, SessionOptions,
        api::TorrentIdOrHash, dht::Id20,
    };
    use std::str::FromStr;

    pub struct RqbitEngine {
        session: Arc<Session>,
    }

    fn key(hash: &str) -> Result<TorrentIdOrHash, String> {
        Id20::from_str(hash)
            .map(TorrentIdOrHash::Hash)
            .map_err(|e| e.to_string())
    }

    impl RqbitEngine {
        pub async fn new(base: &Path) -> Result<Self, String> {
            std::fs::create_dir_all(base.join("incomplete")).map_err(|e| e.to_string())?;
            let local_only = crate::env_var("TORRENT_DHT").as_deref() == Ok("off");
            let limit = crate::env_var("TORRENT_LIMIT_KBPS")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .and_then(|k| std::num::NonZeroU32::new(k.saturating_mul(1024)));
            let opts = SessionOptions {
                dht: (!local_only).then(|| librqbit::DhtSessionConfig {
                    persistence: None,
                    ..Default::default()
                }),
                persistence: None,
                fastresume: false,
                // No inbound port, no UPnP: the router is never touched.
                listen: None,
                disable_local_service_discovery: true,
                ratelimits: librqbit::limits::LimitsConfig {
                    download_bps: limit,
                    // Not a seeder: while downloading, peers get only a
                    // trickle back, and the torrent leaves the session as
                    // soon as it completes. `SONAM_TORRENT_UPLOAD_KBPS` raises it.
                    upload_bps: std::num::NonZeroU32::new(
                        crate::env_var("TORRENT_UPLOAD_KBPS")
                            .ok()
                            .and_then(|v| v.parse::<u32>().ok())
                            .unwrap_or(4)
                            .saturating_mul(1024),
                    ),
                },
                ..Default::default()
            };
            let session = Session::new_with_opts(base.join("incomplete"), opts)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Self { session })
        }
    }

    impl Engine for RqbitEngine {
        fn resolve<'a>(&'a self, src: &'a Source) -> Fut<'a, Result<Meta, String>> {
            Box::pin(async move {
                let add = match (&src.torrent, &src.magnet) {
                    (Some(b), _) => AddTorrent::TorrentFileBytes(b.clone().into()),
                    (None, Some(m)) => AddTorrent::Url(m.clone().into()),
                    _ => return Err("sem torrent".into()),
                };
                let r = self
                    .session
                    .add_torrent(
                        add,
                        Some(AddTorrentOptions {
                            list_only: true,
                            initial_peers: (!src.peers.is_empty()).then(|| src.peers.clone()),
                            ..Default::default()
                        }),
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                match r {
                    AddTorrentResponse::ListOnly(l) => Ok(Meta {
                        hash: l.info_hash.as_string(),
                        name: l.info.name().map(|n| n.to_string()).unwrap_or_default(),
                        total: l.info.iter_file_lengths().sum(),
                        torrent: l.torrent_bytes.to_vec(),
                    }),
                    AddTorrentResponse::AlreadyManaged(..) => {
                        Err("este torrent já está sendo baixado".into())
                    }
                    AddTorrentResponse::Added(..) => Err("resposta inesperada".into()),
                }
            })
        }

        fn start<'a>(
            &'a self,
            torrent: &'a [u8],
            peers: &'a [SocketAddr],
            dir: &'a Path,
            paused: bool,
        ) -> Fut<'a, Result<(), String>> {
            Box::pin(async move {
                self.session
                    .add_torrent(
                        AddTorrent::TorrentFileBytes(torrent.to_vec().into()),
                        Some(AddTorrentOptions {
                            paused,
                            overwrite: true,
                            output_folder: Some(dir.to_string_lossy().into_owned()),
                            initial_peers: (!peers.is_empty()).then(|| peers.to_vec()),
                            ..Default::default()
                        }),
                    )
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
        }

        fn progress(&self, hash: &str) -> Option<Progress> {
            let h = self.session.get(key(hash).ok()?)?;
            let st = h.stats();
            Some(Progress {
                done: st.progress_bytes,
                total: st.total_bytes,
                speed: st
                    .live
                    .as_ref()
                    .map(|l| (l.download_speed.mbps * 1024.0 * 1024.0) as u64)
                    .unwrap_or(0),
                finished: st.finished,
                error: st.error,
            })
        }

        fn pause<'a>(&'a self, hash: &'a str) -> Fut<'a, Result<(), String>> {
            Box::pin(async move {
                let h = self.session.get(key(hash)?).ok_or("não encontrado")?;
                self.session.pause(&h).await.map_err(|e| e.to_string())
            })
        }

        fn resume<'a>(&'a self, hash: &'a str) -> Fut<'a, Result<(), String>> {
            Box::pin(async move {
                let h = self.session.get(key(hash)?).ok_or("não encontrado")?;
                self.session.unpause(&h).await.map_err(|e| e.to_string())
            })
        }

        fn remove<'a>(&'a self, hash: &'a str, delete_files: bool) -> Fut<'a, Result<(), String>> {
            Box::pin(async move {
                self.session
                    .delete(key(hash)?, delete_files)
                    .await
                    .map_err(|e| e.to_string())
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnet_links_are_checked() {
        assert!(valid_magnet(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=x"
        ));
        assert!(!valid_magnet("http://example.com/a.torrent"));
        assert!(!valid_magnet("magnet:?dn=sem-hash"));
        assert_eq!(
            magnet_peers(
                "magnet:?xt=urn:btih:00&x.pe=127.0.0.1:6881&x.pe=bad&x.pe=10.0.0.2%3A51413"
            ),
            vec![
                "127.0.0.1:6881".parse::<SocketAddr>().unwrap(),
                "10.0.0.2:51413".parse().unwrap()
            ]
        );
        assert_eq!(
            magnet_name("magnet:?xt=urn:btih:00&dn=Meu+Filme%20(2024)").as_deref(),
            Some("Meu Filme (2024)")
        );
    }

    #[test]
    fn only_recognised_media_reaches_the_drive() {
        let d = tempfile::tempdir().unwrap();
        let s = crate::state(d.path().into()).unwrap();
        s.db.lock()
            .unwrap()
            .execute(
                "INSERT INTO users(id,name,password,admin,can_upload) VALUES('adm','Admin','x',1,1)",
                [],
            )
            .unwrap();
        s.db.lock()
            .unwrap()
            .execute(
                "INSERT INTO users(id,name,password,admin,can_upload,can_torrent) VALUES('ana','Ana','x',0,0,1)",
                [],
            )
            .unwrap();
        let from = d.path().join("dl");
        let top = from.join("Serie");
        std::fs::create_dir_all(top.join("Temporada 1")).unwrap();
        std::fs::create_dir_all(top.join(".hidden")).unwrap();
        let webm = b"\x1aE\xdf\xa3 resto do arquivo";
        std::fs::write(top.join("Temporada 1").join("ep1.webm"), webm).unwrap();
        std::fs::write(top.join("capa.jpg"), b"\xff\xd8\xff\xe0 jpeg").unwrap();
        std::fs::write(top.join("leia-me.txt"), b"texto").unwrap();
        std::fs::write(top.join("setup.exe"), b"MZ\x90\x00 programa").unwrap();
        std::fs::write(top.join("falso.mp4"), b"#!/bin/sh\nrm -rf /").unwrap();
        std::fs::write(top.join(".hidden").join("x.webm"), webm).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/passwd", top.join("link.webm")).unwrap();

        let (imported, skipped) = import(&s, &from, "Serie", "ana").unwrap();
        assert_eq!((imported, skipped), (2, 3));
        let drive = crate::drive::root(&s);
        assert!(drive.join("Vídeos/Serie/Temporada 1/ep1.webm").is_file());
        assert!(drive.join("Fotos/Serie/capa.jpg").is_file());
        assert!(!drive.join("Vídeos/Serie/falso.mp4").exists());
        assert!(!drive.join("Arquivos/Serie").exists());
        let owners: Vec<(String, String)> = {
            let db = s.db.lock().unwrap();
            let mut q = db
                .prepare("SELECT path,owner FROM media ORDER BY path")
                .unwrap();
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            owners,
            vec![
                ("Fotos/Serie/capa.jpg".to_string(), "ana".to_string()),
                (
                    "Vídeos/Serie/Temporada 1/ep1.webm".to_string(),
                    "ana".to_string()
                )
            ]
        );
    }
}
