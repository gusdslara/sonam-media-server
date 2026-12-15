//! Fase 5: versão do arquivo e posições salvas offline.
mod support;
use support::*;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[tokio::test]
async fn media_has_a_version_that_changes_with_the_bytes() {
    let s = server();
    let admin = owner(&s).await;
    let up = upload(&s, &admin, "a.wav", wav(1000)).await.json();
    let v = up[0]["version"].as_str().unwrap().to_string();
    assert!(v.starts_with(&format!("{}-", 1000 + 44)), "{v}");
    let list = call("GET", "/api/media")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert_eq!(list[0]["version"], v.as_str());
}

#[tokio::test]
async fn offline_positions_sync_and_the_newest_wins() {
    let s = server();
    let admin = owner(&s).await;
    let id = upload(&s, &admin, "a.wav", wav(1000)).await.json()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Watched on the TV just now (server clock).
    call("PUT", format!("/api/media/{id}/progress"))
        .cookie(&admin)
        .json(serde_json::json!({"seconds": 300.0}))
        .send(&s)
        .await;
    // A phone that was offline yesterday syncs an older position: ignored.
    let r = call("PUT", "/api/progress/batch")
        .cookie(&admin)
        .json(serde_json::json!([{"media_id": id, "seconds": 50.0, "updated": now() - 86400}]))
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["applied"], 0);
    let m = call("GET", "/api/media")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert_eq!(m[0]["seconds"], 300.0);

    // A position from the future (wrong device clock) is clamped to now and,
    // being as new as the server's, can still win later ones only by order.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let r = call("PUT", "/api/progress/batch")
        .cookie(&admin)
        .json(serde_json::json!([
            {"media_id": id, "seconds": 700.0, "updated": now() + 999_999},
            {"media_id": "nao-existe", "seconds": 1.0, "updated": now()},
            {"media_id": id, "seconds": -5.0, "updated": now()}
        ]))
        .send(&s)
        .await;
    assert_eq!(r.json()["applied"], 1);
    let m = call("GET", "/api/media")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert_eq!(m[0]["seconds"], 700.0);
    assert!(
        m[0]["progress_updated"].as_i64().unwrap() <= now(),
        "future clamped"
    );
}

#[tokio::test]
async fn offline_positions_respect_profile_blocks() {
    let s = server();
    let admin = owner(&s).await;
    call("POST", "/api/users")
        .cookie(&admin)
        .json(serde_json::json!({"name":"Kid","password":"senha-da-crianca","can_upload":false,"blocked_genres":["Terror"],"blocked_collections":[]}))
        .send(&s)
        .await;
    let kid = login(&s, "Kid", "senha-da-crianca", "x").await.cookie();
    let id = upload(&s, &admin, "medo.wav", wav(500)).await.json()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    call("PUT", format!("/api/media/{id}"))
        .cookie(&admin)
        .json(serde_json::json!({"name":"medo.wav","genre":"Terror"}))
        .send(&s)
        .await;
    let r = call("PUT", "/api/progress/batch")
        .cookie(&kid)
        .json(serde_json::json!([{"media_id": id, "seconds": 10.0, "updated": now()}]))
        .send(&s)
        .await;
    assert_eq!(r.json()["applied"], 0);
}
