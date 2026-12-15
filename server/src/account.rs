//! Signed-in devices (sessions), password changes and revocation.
use crate::{
    ApiResult, AppState, User, admin, authenticate, bad, digest, error, now, session_token,
    valid_password,
};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
};
use rusqlite::params;
use serde::{Deserialize, Serialize};

/// Short human label for the device of a new session ("Chrome no Windows").
pub(crate) fn device_label(h: &HeaderMap) -> String {
    let ua = h
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let l = ua.to_lowercase();
    let os = if l.contains("roku") {
        return "Roku".into();
    } else if l.contains("sonam-tv") || (l.contains("android") && l.contains(" tv")) {
        "Android TV"
    } else if l.contains("iphone") {
        "iPhone"
    } else if l.contains("ipad") {
        "iPad"
    } else if l.contains("android") {
        "Android"
    } else if l.contains("windows") {
        "Windows"
    } else if l.contains("mac os") || l.contains("macintosh") {
        "Mac"
    } else if l.contains("linux") {
        "Linux"
    } else {
        ""
    };
    let app = if l.contains("sonam") {
        "App Sonam"
    } else if l.contains("edg/") {
        "Edge"
    } else if l.contains("firefox/") {
        "Firefox"
    } else if l.contains("chrome/") || l.contains("chromium/") {
        "Chrome"
    } else if l.contains("safari/") {
        "Safari"
    } else {
        ""
    };
    match (app, os) {
        ("", "") => "Aparelho desconhecido".into(),
        ("", os) => os.into(),
        (app, "") => app.into(),
        (app, os) => format!("{app} no {os}"),
    }
}

#[derive(Serialize)]
pub(crate) struct Device {
    id: String,
    device: String,
    created: i64,
    last_seen: i64,
    current: bool,
}

pub(crate) async fn devices(
    State(s): State<AppState>,
    h: HeaderMap,
) -> ApiResult<Json<Vec<Device>>> {
    let u = authenticate(&s, &h)?;
    let current = session_token(&h).map(|t| digest(t)).unwrap_or_default();
    let db = s.db.lock().unwrap();
    let mut q = db.prepare(
        "SELECT id, device, created, last_seen, token FROM sessions
         WHERE user_id=? AND expires>? ORDER BY last_seen DESC",
    )?;
    let rows = q.query_map(params![u.id, now()], |r| {
        Ok(Device {
            id: r.get(0)?,
            device: r.get(1)?,
            created: r.get(2)?,
            last_seen: r.get(3)?,
            current: r.get::<_, String>(4)? == current,
        })
    })?;
    Ok(Json(rows.collect::<rusqlite::Result<_>>()?))
}

/// Sign out one of my devices (a lost phone, a TV at a friend's house).
pub(crate) async fn revoke(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let u = authenticate(&s, &h)?;
    let n = s.db.lock().unwrap().execute(
        "DELETE FROM sessions WHERE id=? AND user_id=?",
        params![id, u.id],
    )?;
    if n == 0 {
        return Err(error(StatusCode::NOT_FOUND, "Aparelho não encontrado"));
    }
    Ok(Json(serde_json::json!({"ok":true})))
}

/// Sign out every other device.
pub(crate) async fn revoke_others(
    State(s): State<AppState>,
    h: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let u = authenticate(&s, &h)?;
    let current = session_token(&h).map(|t| digest(t)).unwrap_or_default();
    let n = s.db.lock().unwrap().execute(
        "DELETE FROM sessions WHERE user_id=? AND token<>?",
        params![u.id, current],
    )?;
    Ok(Json(serde_json::json!({"ok":true,"removed":n})))
}

fn hash(password: &str) -> ApiResult<String> {
    Argon2::default()
        .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
        .map(|h| h.to_string())
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Falha ao proteger a senha",
            )
        })
}

#[derive(Deserialize)]
pub(crate) struct PasswordChange {
    current: String,
    new: String,
}

/// Change my password; every other device is signed out.
pub(crate) async fn change_password(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(p): Json<PasswordChange>,
) -> ApiResult<Json<serde_json::Value>> {
    let u = authenticate(&s, &h)?;
    crate::throttle(&s, format!("password:{}", u.id))?;
    valid_password(&p.new)?;
    let stored: String =
        s.db.lock()
            .unwrap()
            .query_row("SELECT password FROM users WHERE id=?", [&u.id], |r| {
                r.get(0)
            })?;
    let current = p.current;
    let ok = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&stored).is_ok_and(|h| {
            Argon2::default()
                .verify_password(current.as_bytes(), &h)
                .is_ok()
        })
    })
    .await
    .unwrap_or(false);
    if !ok {
        return Err(error(StatusCode::UNAUTHORIZED, "Senha atual incorreta"));
    }
    let new = p.new;
    let hashed = tokio::task::spawn_blocking(move || hash(&new))
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Falha ao proteger a senha",
            )
        })??;
    let keep = session_token(&h).map(|t| digest(t)).unwrap_or_default();
    let mut db = s.db.lock().unwrap();
    let tx = db.transaction()?;
    tx.execute(
        "UPDATE users SET password=? WHERE id=?",
        params![hashed, u.id],
    )?;
    tx.execute(
        "DELETE FROM sessions WHERE user_id=? AND token<>?",
        params![u.id, keep],
    )?;
    tx.commit()?;
    Ok(Json(serde_json::json!({"ok":true})))
}

#[derive(Deserialize)]
pub(crate) struct PasswordReset {
    password: String,
}

/// Admin sets a new password for a profile (forgotten password); the profile
/// is signed out everywhere.
pub(crate) async fn reset_password(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(uid): Path<String>,
    Json(p): Json<PasswordReset>,
) -> ApiResult<Json<serde_json::Value>> {
    let me: User = admin(&s, &h)?;
    if me.id == uid {
        return Err(bad("Para a sua própria senha, use Trocar senha"));
    }
    valid_password(&p.password)?;
    let pw = p.password;
    let hashed = tokio::task::spawn_blocking(move || hash(&pw))
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Falha ao proteger a senha",
            )
        })??;
    let mut db = s.db.lock().unwrap();
    let tx = db.transaction()?;
    let n = tx.execute(
        "UPDATE users SET password=? WHERE id=?",
        params![hashed, uid],
    )?;
    if n == 0 {
        return Err(error(StatusCode::NOT_FOUND, "Perfil não encontrado"));
    }
    tx.execute("DELETE FROM sessions WHERE user_id=?", [&uid])?;
    tx.commit()?;
    Ok(Json(serde_json::json!({"ok":true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ua(s: &str) -> String {
        let mut h = HeaderMap::new();
        h.insert(header::USER_AGENT, s.parse().unwrap());
        device_label(&h)
    }

    #[test]
    fn labels_common_devices() {
        assert_eq!(
            ua(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36"
            ),
            "Chrome no Windows"
        );
        assert_eq!(
            ua(
                "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1"
            ),
            "Safari no iPhone"
        );
        assert_eq!(ua("Roku/DVP-14.0 (14.0.0.4180)"), "Roku");
        assert_eq!(device_label(&HeaderMap::new()), "Aparelho desconhecido");
    }
}
