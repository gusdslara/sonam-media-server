//! Resumable uploads: a subset of the tus 1.0 protocol (core + creation +
//! termination), <https://tus.io/protocols/resumable-upload>.
//!
//! - `POST /api/uploads` with `Upload-Length` and `Upload-Metadata: filename <base64>`
//!   creates the upload (quota and free space are checked here) and answers
//!   `201` with `Location`.
//! - `HEAD /api/uploads/{id}` gives `Upload-Offset`: where to continue after a
//!   dropped connection, a closed tab or a server restart.
//! - `PATCH /api/uploads/{id}` with `Upload-Offset` appends bytes. When the
//!   last byte arrives the file is checked (`sniff`), moved to the drive's
//!   type folder and indexed; the answer carries `Sonam-Media-Id`.
//! - `DELETE /api/uploads/{id}` gives up and removes the partial file.
//!
//! The bytes already on disk are the offset (no separate counter to drift).
//! Unfinished uploads survive restarts and expire after [`TTL`].
use crate::{ApiResult, AppState, User, authenticate, clean, error, id, now, sniff, storage};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::Engine;
use futures_core::Stream;
use rusqlite::{OptionalExtension, params};
use std::{collections::HashSet, path::PathBuf, pin::Pin};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Unfinished uploads are kept this long since their creation.
pub(crate) const TTL: i64 = 7 * 86400;
/// The largest single file (same as the multipart route).
const MAX: u64 = 64 << 30;
const TUS: &str = "1.0.0";

pub(crate) fn dir(s: &AppState) -> PathBuf {
    s.root.join("uploads")
}
fn part(s: &AppState, uid: &str) -> PathBuf {
    dir(s).join(format!("{uid}.part"))
}

/// Remove expired uploads (rows and files) and files without a row.
pub(crate) fn sweep(s: &AppState) -> rusqlite::Result<()> {
    let expired: Vec<String> = {
        let db = s.db.lock().unwrap();
        let mut q = db.prepare("SELECT id FROM uploads WHERE expires<?")?;
        let rows = q.query_map([now()], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for u in &expired {
        let _ = std::fs::remove_file(part(s, u));
    }
    s.db.lock()
        .unwrap()
        .execute("DELETE FROM uploads WHERE expires<?", [now()])?;
    if let Ok(entries) = std::fs::read_dir(dir(s)) {
        let db = s.db.lock().unwrap();
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(uid) = name.strip_suffix(".part") else {
                continue;
            };
            let known: bool = db
                .query_row("SELECT count(*)>0 FROM uploads WHERE id=?", [uid], |r| {
                    r.get(0)
                })
                .unwrap_or(true);
            if !known {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}

fn tus_headers(h: &mut HeaderMap) {
    h.insert("tus-resumable", HeaderValue::from_static(TUS));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

fn uploader(s: &AppState, h: &HeaderMap) -> ApiResult<User> {
    let u = authenticate(s, h)?;
    if !u.admin && !u.can_upload {
        return Err(error(
            StatusCode::FORBIDDEN,
            "Este perfil não pode enviar arquivos",
        ));
    }
    Ok(u)
}

fn header_u64(h: &HeaderMap, name: &str) -> Option<u64> {
    h.get(name)?.to_str().ok()?.trim().parse().ok()
}

/// `Upload-Metadata: filename <b64>,other <b64>` → filename.
fn filename(h: &HeaderMap) -> Option<String> {
    let meta = h.get("upload-metadata")?.to_str().ok()?;
    meta.split(',').find_map(|pair| {
        let mut it = pair.trim().splitn(2, ' ');
        if it.next()? != "filename" {
            return None;
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(it.next()?.trim())
            .ok()?;
        String::from_utf8(bytes).ok()
    })
}

struct Row {
    user_id: String,
    name: String,
    size: u64,
}
fn row(s: &AppState, uid: &str, u: &User) -> ApiResult<Row> {
    let found =
        s.db.lock()
            .unwrap()
            .query_row(
                "SELECT user_id, name, size FROM uploads WHERE id=? AND expires>?",
                params![uid, now()],
                |r| {
                    Ok(Row {
                        user_id: r.get(0)?,
                        name: r.get(1)?,
                        size: r.get::<_, i64>(2)?.max(0) as u64,
                    })
                },
            )
            .optional()?;
    match found {
        Some(r) if r.user_id == u.id => Ok(r),
        _ => Err(error(
            StatusCode::NOT_FOUND,
            "Envio não encontrado ou expirado",
        )),
    }
}

async fn on_disk(s: &AppState, uid: &str) -> u64 {
    tokio::fs::metadata(part(s, uid))
        .await
        .map(|m| m.len())
        .unwrap_or(0)
}

pub(crate) async fn options() -> Response {
    let mut h = HeaderMap::new();
    tus_headers(&mut h);
    h.insert("tus-version", HeaderValue::from_static(TUS));
    h.insert(
        "tus-extension",
        HeaderValue::from_static("creation,termination"),
    );
    h.insert("tus-max-size", HeaderValue::from(MAX));
    (StatusCode::NO_CONTENT, h).into_response()
}

pub(crate) async fn create(State(s): State<AppState>, h: HeaderMap) -> ApiResult<Response> {
    let u = uploader(&s, &h)?;
    let size = header_u64(&h, "upload-length").ok_or(error(
        StatusCode::BAD_REQUEST,
        "Informe o tamanho do arquivo (Upload-Length)",
    ))?;
    if size == 0 || size > MAX {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Envie arquivos de até 64 GiB",
        ));
    }
    let name = clean(&filename(&h).unwrap_or_else(|| "Arquivo".into()), 240)?;
    // Count what this profile is already sending against its quota too.
    let pending: u64 = s.db.lock().unwrap().query_row(
        "SELECT coalesce(sum(size),0) FROM uploads WHERE user_id=? AND expires>?",
        params![u.id, now()],
        |r| r.get::<_, i64>(0).map(|v| v.max(0) as u64),
    )?;
    storage::check_room(&s, &u, size.saturating_add(pending))?;
    let _ = tokio::task::spawn_blocking({
        let s = s.clone();
        move || sweep(&s)
    })
    .await;
    tokio::fs::create_dir_all(dir(&s)).await?;
    let uid = id();
    tokio::fs::File::create(part(&s, &uid)).await?;
    s.db.lock().unwrap().execute(
        "INSERT INTO uploads(id,user_id,name,size,created,expires) VALUES(?,?,?,?,?,?)",
        params![uid, u.id, name, size as i64, now(), now() + TTL],
    )?;
    let mut out = HeaderMap::new();
    tus_headers(&mut out);
    out.insert(
        header::LOCATION,
        HeaderValue::from_str(&format!("/api/uploads/{uid}")).unwrap(),
    );
    out.insert("upload-offset", HeaderValue::from(0u64));
    Ok((StatusCode::CREATED, out).into_response())
}

pub(crate) async fn head(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(uid): Path<String>,
) -> ApiResult<Response> {
    let u = uploader(&s, &h)?;
    let r = row(&s, &uid, &u)?;
    let mut out = HeaderMap::new();
    tus_headers(&mut out);
    out.insert("upload-offset", HeaderValue::from(on_disk(&s, &uid).await));
    out.insert("upload-length", HeaderValue::from(r.size));
    Ok((StatusCode::OK, out).into_response())
}

/// Only one PATCH per upload at a time (two tabs resuming the same file).
struct Active(std::sync::Arc<std::sync::Mutex<HashSet<String>>>, String);
impl Drop for Active {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

pub(crate) async fn patch(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(uid): Path<String>,
    body: Body,
) -> ApiResult<Response> {
    let u = uploader(&s, &h)?;
    let r = row(&s, &uid, &u)?;
    if h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok())
        != Some("application/offset+octet-stream")
    {
        return Err(error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Use Content-Type application/offset+octet-stream",
        ));
    }
    let claimed = header_u64(&h, "upload-offset")
        .ok_or(error(StatusCode::BAD_REQUEST, "Informe Upload-Offset"))?;
    if !s.active_uploads.lock().unwrap().insert(uid.clone()) {
        return Err(error(
            StatusCode::LOCKED,
            "Este arquivo já está sendo enviado em outra janela",
        ));
    }
    let _active = Active(s.active_uploads.clone(), uid.clone());
    let path = part(&s, &uid);
    let offset = on_disk(&s, &uid).await;
    if claimed != offset {
        let mut out = HeaderMap::new();
        tus_headers(&mut out);
        out.insert("upload-offset", HeaderValue::from(offset));
        return Ok((StatusCode::CONFLICT, out).into_response());
    }
    let mut file = tokio::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .await?;
    let mut written = offset;
    let mut stream: Pin<Box<dyn Stream<Item = Result<axum::body::Bytes, axum::Error>> + Send>> =
        Box::pin(body.into_data_stream());
    let mut failed = false;
    while let Some(chunk) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        let Ok(chunk) = chunk else {
            // Connection dropped: keep what arrived, the client resumes from HEAD.
            failed = true;
            break;
        };
        if written + chunk.len() as u64 > r.size {
            // Keep only the bytes that fit; this chunk is rejected.
            file.flush().await?;
            drop(file);
            if let Ok(f) = tokio::fs::OpenOptions::new().write(true).open(&path).await {
                let _ = f.set_len(written).await;
            }
            return Err(error(
                StatusCode::BAD_REQUEST,
                "O arquivo é maior que o tamanho informado",
            ));
        }
        file.write_all(&chunk).await?;
        written += chunk.len() as u64;
    }
    file.sync_data().await?;
    drop(file);
    let mut out = HeaderMap::new();
    tus_headers(&mut out);
    out.insert("upload-offset", HeaderValue::from(written));
    if failed || written < r.size {
        return Ok((StatusCode::NO_CONTENT, out).into_response());
    }
    // Complete: same checks and placement as the one-shot upload.
    let mut probe = tokio::fs::File::open(&path).await?;
    let mut bytes = [0u8; 64];
    let n = probe.read(&mut bytes).await?;
    drop(probe);
    let Some((kind, mut mime)) = sniff(&bytes[..n]) else {
        discard(&s, &uid).await;
        return Err(error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Formato não permitido. Envie uma foto, áudio ou vídeo compatível",
        ));
    };
    if mime == "video/webm" && r.name.to_lowercase().ends_with(".mkv") {
        mime = "video/x-matroska";
    }
    if let Err(e) = storage::check_room(&s, &u, 0) {
        discard(&s, &uid).await;
        return Err(e);
    }
    let mid = id();
    let size = written as i64;
    crate::drive::place_upload(&s, &path, &r.name, kind, |rel, mtime| {
        s.db.lock().unwrap().execute(
            "INSERT INTO media(id,name,kind,mime,size,created,owner,path,mtime) VALUES(?,?,?,?,?,?,?,?,?)",
            params![mid, r.name, kind, mime, size, now(), u.id, rel, mtime],
        )
    })?;
    s.db.lock()
        .unwrap()
        .execute("DELETE FROM uploads WHERE id=?", [&uid])?;
    out.insert("sonam-media-id", HeaderValue::from_str(&mid).unwrap());
    Ok((StatusCode::NO_CONTENT, out).into_response())
}

async fn discard(s: &AppState, uid: &str) {
    let _ = tokio::fs::remove_file(part(s, uid)).await;
    let _ =
        s.db.lock()
            .unwrap()
            .execute("DELETE FROM uploads WHERE id=?", [uid]);
}

pub(crate) async fn terminate(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(uid): Path<String>,
) -> ApiResult<Response> {
    let u = uploader(&s, &h)?;
    row(&s, &uid, &u)?;
    if s.active_uploads.lock().unwrap().contains(&uid) {
        return Err(error(StatusCode::LOCKED, "O envio ainda está em andamento"));
    }
    discard(&s, &uid).await;
    let mut out = HeaderMap::new();
    tus_headers(&mut out);
    Ok((StatusCode::NO_CONTENT, out).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_the_tus_filename() {
        let mut h = HeaderMap::new();
        h.insert(
            "upload-metadata",
            "filetype dmlkZW8vbXA0,filename RsOpcmlhcy5tcDQ="
                .parse()
                .unwrap(),
        );
        assert_eq!(filename(&h).as_deref(), Some("Férias.mp4"));
        assert_eq!(filename(&HeaderMap::new()), None);
    }
}
