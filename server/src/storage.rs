//! Disk space and per-profile quotas.
use crate::{ApiResult, AppState, User, admin, authenticate, error};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use rusqlite::params;
use serde::Deserialize;

/// Always keep this much free on the server's disk (the database, thumbnails
/// and the system need room too).
pub(crate) const RESERVE: u64 = 512 * 1024 * 1024;

pub(crate) fn used_by(s: &AppState, uid: &str) -> rusqlite::Result<u64> {
    s.db.lock().unwrap().query_row(
        "SELECT coalesce(sum(size),0) FROM media WHERE owner=?",
        [uid],
        |r| r.get::<_, i64>(0).map(|v| v.max(0) as u64),
    )
}

pub(crate) fn quota_of(s: &AppState, uid: &str) -> rusqlite::Result<Option<u64>> {
    s.db.lock()
        .unwrap()
        .query_row("SELECT quota_bytes FROM users WHERE id=?", [uid], |r| {
            r.get::<_, Option<i64>>(0)
                .map(|v| v.map(|q| q.max(0) as u64))
        })
}

/// Refuse a write of `incoming` bytes that would pass the profile's quota or
/// leave the server's disk without its reserve.
pub(crate) fn check_room(s: &AppState, u: &User, incoming: u64) -> ApiResult<()> {
    if let Some(q) = quota_of(s, &u.id)? {
        let used = used_by(s, &u.id)?;
        if used.saturating_add(incoming) > q {
            return Err(error(
                StatusCode::PAYLOAD_TOO_LARGE,
                &format!(
                    "Sem espaço na sua cota ({} de {} usados). Peça mais espaço ao administrador ou apague arquivos.",
                    human(used),
                    human(q)
                ),
            ));
        }
    }
    if let (Some(free), _) = crate::drive::free_space(&s.root) {
        if free < incoming.saturating_add(RESERVE) {
            return Err(error(
                StatusCode::INSUFFICIENT_STORAGE,
                &format!(
                    "O disco do servidor está quase cheio ({} livres). Libere espaço antes de enviar.",
                    human(free)
                ),
            ));
        }
    }
    Ok(())
}

pub(crate) fn human(bytes: u64) -> String {
    const G: f64 = 1024.0 * 1024.0 * 1024.0;
    const M: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= G {
        format!("{:.1} GB", b / G).replace('.', ",")
    } else {
        format!("{:.0} MB", (b / M).max(1.0))
    }
}

pub(crate) async fn mine(
    State(s): State<AppState>,
    h: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let u = authenticate(&s, &h)?;
    let (free, total) = crate::drive::free_space(&s.root);
    Ok(Json(serde_json::json!({
        "used": used_by(&s, &u.id)?,
        "quota": quota_of(&s, &u.id)?,
        "free": free,
        "total": total,
        "reserve": RESERVE,
    })))
}

/// Usage and quota of every profile, for the admin.
pub(crate) async fn all(
    State(s): State<AppState>,
    h: HeaderMap,
) -> ApiResult<Json<Vec<serde_json::Value>>> {
    admin(&s, &h)?;
    let db = s.db.lock().unwrap();
    let mut q = db.prepare(
        "SELECT u.id, u.quota_bytes, coalesce((SELECT sum(size) FROM media m WHERE m.owner=u.id),0)
         FROM users u ORDER BY u.name",
    )?;
    let rows = q.query_map([], |r| {
        Ok(serde_json::json!({
            "id": r.get::<_, String>(0)?,
            "quota": r.get::<_, Option<i64>>(1)?,
            "used": r.get::<_, i64>(2)?,
        }))
    })?;
    Ok(Json(rows.collect::<rusqlite::Result<_>>()?))
}

#[derive(Deserialize)]
pub(crate) struct Quota {
    /// `null` removes the limit.
    quota: Option<u64>,
}

pub(crate) async fn set_quota(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(uid): Path<String>,
    Json(q): Json<Quota>,
) -> ApiResult<Json<serde_json::Value>> {
    admin(&s, &h)?;
    let n = s.db.lock().unwrap().execute(
        "UPDATE users SET quota_bytes=? WHERE id=?",
        params![q.quota.map(|v| v.min(i64::MAX as u64) as i64), uid],
    )?;
    if n == 0 {
        return Err(error(StatusCode::NOT_FOUND, "Perfil não encontrado"));
    }
    Ok(Json(serde_json::json!({"ok":true})))
}

#[cfg(test)]
mod tests {
    #[test]
    fn human_sizes() {
        assert_eq!(super::human(3 * 1024 * 1024 * 1024 / 2), "1,5 GB");
        assert_eq!(super::human(10), "1 MB");
    }
}
