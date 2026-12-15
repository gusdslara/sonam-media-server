//! Fase 7: lixeira (restaura com o mesmo id, coleções e progresso) e backup
//! guiado do banco.
mod support;
use support::*;

async fn media(s: &Server, c: &str) -> Vec<serde_json::Value> {
    call("GET", "/api/media")
        .cookie(c)
        .send(s)
        .await
        .json()
        .as_array()
        .unwrap()
        .clone()
}

#[tokio::test]
async fn deleting_goes_to_the_trash_and_restores_everything() {
    let s = server();
    let admin = owner(&s).await;
    let up = upload(&s, &admin, "canção.wav", wav(2000)).await.json();
    let id = up[0]["id"].as_str().unwrap().to_string();
    let path = up[0]["path"].as_str().unwrap().to_string();
    let col = call("POST", "/api/collections")
        .cookie(&admin)
        .json(serde_json::json!({"name":"Favoritas","kind":"audio"}))
        .send(&s)
        .await
        .json()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call("PUT", format!("/api/collections/{col}/items/{id}"))
        .cookie(&admin)
        .send(&s)
        .await;
    assert!(r.status.is_success(), "{:?}", r.json());
    call("PUT", format!("/api/media/{id}/progress"))
        .cookie(&admin)
        .json(serde_json::json!({"seconds": 42.0}))
        .send(&s)
        .await;

    let r = call("DELETE", format!("/api/media/{id}"))
        .cookie(&admin)
        .send(&s)
        .await;
    assert_eq!(r.json()["trash"], true);
    assert!(media(&s, &admin).await.is_empty());
    let drive = s.dir.path().join("drive");
    assert!(!drive.join(&path).exists(), "left the drive");
    assert!(s.dir.path().join("lixeira").join(&id).is_file());
    let t = call("GET", "/api/trash")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert_eq!(t["items"][0]["id"], id.as_str());
    assert_eq!(t["items"][0]["days_left"], 30);

    // A rescan does not bring it back nor lose it.
    call("POST", "/api/drive/scan")
        .cookie(&admin)
        .send(&s)
        .await;
    assert!(media(&s, &admin).await.is_empty());

    let r = call("POST", format!("/api/trash/{id}/restore"))
        .cookie(&admin)
        .send(&s)
        .await;
    assert_eq!(r.status, 200, "{:?}", r.json());
    let back = media(&s, &admin).await;
    assert_eq!(back.len(), 1);
    assert_eq!(back[0]["id"], id.as_str(), "same id");
    assert_eq!(back[0]["path"], path.as_str(), "same place");
    assert_eq!(back[0]["seconds"], 42.0, "progress kept");
    assert_eq!(
        back[0]["collections"],
        serde_json::json!([col]),
        "collections kept"
    );
    assert!(drive.join(&path).is_file());
    let t = call("GET", "/api/trash")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert_eq!(t["items"], serde_json::json!([]));
}

#[tokio::test]
async fn restore_never_overwrites_and_old_items_expire() {
    let s = server();
    let admin = owner(&s).await;
    let a = upload(&s, &admin, "a.wav", wav(100)).await.json()[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    call("DELETE", format!("/api/media/{a}"))
        .cookie(&admin)
        .send(&s)
        .await;
    // Same name uploaded again meanwhile: the restored one goes next to it.
    upload(&s, &admin, "a.wav", wav(300)).await;
    call("POST", format!("/api/trash/{a}/restore"))
        .cookie(&admin)
        .send(&s)
        .await;
    let mut paths: Vec<String> = media(&s, &admin)
        .await
        .iter()
        .map(|m| m["path"].as_str().unwrap().to_string())
        .collect();
    paths.sort();
    assert_eq!(paths, vec!["Músicas/a (2).wav", "Músicas/a.wav"]);

    // Permanent delete, empty, and the 30-day expiry.
    let ids: Vec<String> = media(&s, &admin)
        .await
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    for id in &ids {
        call("DELETE", format!("/api/media/{id}"))
            .cookie(&admin)
            .send(&s)
            .await;
    }
    call("DELETE", format!("/api/trash/{}", ids[0]))
        .cookie(&admin)
        .send(&s)
        .await;
    assert!(!s.dir.path().join("lixeira").join(&ids[0]).exists());
    {
        let db = rusqlite::Connection::open(s.dir.path().join("library.sqlite3")).unwrap();
        db.execute("UPDATE trash SET trashed=trashed-31*86400", [])
            .unwrap();
    }
    let t = call("GET", "/api/trash")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert_eq!(t["items"], serde_json::json!([]), "expired");
    assert!(!s.dir.path().join("lixeira").join(&ids[1]).exists());
}

#[tokio::test]
async fn only_the_admin_handles_trash_and_backup() {
    let s = server();
    let admin = owner(&s).await;
    call("POST", "/api/users")
        .cookie(&admin)
        .json(serde_json::json!({"name":"Ana","password":"senha-longa-123","can_upload":true,"blocked_genres":[],"blocked_collections":[]}))
        .send(&s)
        .await;
    let ana = login(&s, "Ana", "senha-longa-123", "x").await.cookie();
    for (m, p) in [
        ("GET", "/api/trash"),
        ("DELETE", "/api/trash"),
        ("GET", "/api/backup"),
        ("GET", "/api/backup/database"),
    ] {
        assert_eq!(
            call(m, p).cookie(&ana).send(&s).await.status,
            403,
            "{m} {p}"
        );
    }

    let before = call("GET", "/api/backup")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert!(before["last_backup"].is_null());
    let r = call("GET", "/api/backup/database")
        .cookie(&admin)
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
    assert!(r.body.starts_with(b"SQLite format 3\0"));
    assert!(
        r.headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("sonam-banco-"),
        "named download"
    );
    let copy = s.dir.path().join("copia.sqlite3");
    std::fs::write(&copy, &r.body).unwrap();
    let db = rusqlite::Connection::open(&copy).unwrap();
    let users: i64 = db
        .query_row("SELECT count(*) FROM users", [], |r| r.get(0))
        .unwrap();
    assert_eq!(users, 2);
    let after = call("GET", "/api/backup")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert!(after["last_backup"].as_i64().unwrap() > 0);
    assert!(
        std::fs::read_dir(s.dir.path())
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with("backup-")),
        "temporary copy removed"
    );
}
