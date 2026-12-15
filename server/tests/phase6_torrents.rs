//! Fase 6: torrent baixado pelo próprio servidor, com um seed local de
//! verdade (outro cliente librqbit em 127.0.0.1, sem DHT nem trackers).
#![cfg(feature = "torrent")]
mod support;
use librqbit::{
    AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerMode, ListenerOptions, Session,
    SessionOptions, create_torrent, spawn_utils::BlockingSpawner,
};
use std::{net::SocketAddr, time::Duration};
use support::*;

fn no_network() {
    // This test binary only: nothing here may reach the internet.
    unsafe { std::env::set_var("SONAM_TORRENT_DHT", "off") };
}

/// Seeds `dir/<name>` from 127.0.0.1 and returns (magnet with x.pe, seeder).
async fn seed(dir: &std::path::Path, name: &str) -> (String, std::sync::Arc<Session>) {
    let made = create_torrent(
        &dir.join(name),
        CreateTorrentOptions {
            name: Some(name),
            trackers: vec![],
            piece_length: Some(16 * 1024),
        },
        &BlockingSpawner::new(2),
    )
    .await
    .unwrap();
    let session = Session::new_with_opts(
        dir.into(),
        SessionOptions {
            dht: None,
            persistence: None,
            fastresume: false,
            disable_local_service_discovery: true,
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let h = session
        .add_torrent(
            AddTorrent::TorrentFileBytes(made.as_bytes().unwrap()),
            Some(AddTorrentOptions {
                // Multi-file torrents live in <dir>/<name>, where they were made.
                overwrite: true,
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .into_handle()
        .unwrap();
    for _ in 0..200 {
        if h.stats().finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(h.stats().finished, "seed verified: {:?}", h.stats());
    let addr = session.listen_addr().expect("seed listening");
    let magnet = format!("{}&dn={name}&x.pe={addr}", made.as_magnet());
    (magnet, session)
}

async fn wait_for(s: &Server, cookie: &str, id: &str, states: &[&str]) -> serde_json::Value {
    for _ in 0..300 {
        let list = call("GET", "/api/torrents")
            .cookie(cookie)
            .send(s)
            .await
            .json();
        if let Some(t) = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            && states.contains(&t["state"].as_str().unwrap())
        {
            return t.clone();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("torrent {id} never reached {states:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_magnet_from_a_local_seed_lands_in_the_library_without_the_executable() {
    no_network();
    let s = server();
    let admin = owner(&s).await;
    let seed_dir = tempfile::tempdir().unwrap();
    let folder = seed_dir.path().join("Filme de Teste");
    std::fs::create_dir_all(&folder).unwrap();
    let mut video = b"\x1aE\xdf\xa3".to_vec();
    video.extend((0..300_000u32).map(|i| (i % 251) as u8));
    std::fs::write(folder.join("filme.webm"), &video).unwrap();
    std::fs::write(folder.join("setup.exe"), b"MZ\x90\x00 programa qualquer").unwrap();
    let (magnet, _seeder) = seed(seed_dir.path(), "Filme de Teste").await;

    let r = call("POST", "/api/torrents")
        .cookie(&admin)
        .json(serde_json::json!({ "magnet": magnet }))
        .send(&s)
        .await;
    assert_eq!(r.status, 202, "{:?}", r.json());
    let id = r.json()["id"].as_str().unwrap().to_string();
    let t = wait_for(&s, &admin, &id, &["done", "error"]).await;
    assert_eq!(t["state"], "done", "{t}");
    assert_eq!(t["name"], "Filme de Teste");
    assert_eq!(
        (t["imported"].as_i64(), t["skipped"].as_i64()),
        (Some(1), Some(1))
    );

    let media = call("GET", "/api/media")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    let m = media
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "filme.webm")
        .expect("indexed");
    assert_eq!(m["path"], "Vídeos/Filme de Teste/filme.webm");
    assert_eq!(m["size"], video.len());
    let drive = s.dir.path().join("drive");
    assert!(!drive.join("Vídeos/Filme de Teste/setup.exe").exists());
    assert!(!drive.join("Arquivos/Filme de Teste").exists());
    assert!(
        std::fs::read_dir(s.dir.path().join("torrents/incomplete"))
            .unwrap()
            .next()
            .is_none(),
        "download folder cleaned"
    );
    // The same torrent again is refused.
    let again = call("POST", "/api/torrents")
        .cookie(&admin)
        .json(serde_json::json!({ "magnet": magnet }))
        .send(&s)
        .await;
    let again_id = again.json()["id"].as_str().unwrap().to_string();
    let t = wait_for(&s, &admin, &again_id, &["error"]).await;
    assert!(t["error"].as_str().unwrap().contains("já está"), "{t}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn permission_quota_and_input_are_checked() {
    no_network();
    let s = server();
    let admin = owner(&s).await;
    for (name, can) in [("Sem", false), ("Com", true)] {
        call("POST", "/api/users")
            .cookie(&admin)
            .json(serde_json::json!({"name":name,"password":"senha-longa-123","can_upload":false,"can_torrent":can,"blocked_genres":[],"blocked_collections":[]}))
            .send(&s)
            .await;
    }
    let without = login(&s, "Sem", "senha-longa-123", "x").await.cookie();
    let with = login(&s, "Com", "senha-longa-123", "x").await.cookie();
    let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";

    let r = call("POST", "/api/torrents")
        .cookie(&without)
        .json(serde_json::json!({ "magnet": magnet }))
        .send(&s)
        .await;
    assert_eq!(r.status, 403);
    let list = call("GET", "/api/torrents")
        .cookie(&without)
        .send(&s)
        .await
        .json();
    assert_eq!(list["allowed"], false);

    // Only magnets or .torrent files: the server never fetches URLs.
    for bad in [
        "http://127.0.0.1/a.torrent",
        "file:///etc/passwd",
        "magnet:?dn=x",
    ] {
        let r = call("POST", "/api/torrents")
            .cookie(&with)
            .json(serde_json::json!({ "magnet": bad }))
            .send(&s)
            .await;
        assert_eq!(r.status, 400, "{bad}");
    }

    // A download larger than the profile's quota stops before any byte.
    let users = call("GET", "/api/users")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    let com = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "Com")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        users
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["name"] == "Com")
            .unwrap()["can_torrent"],
        true
    );
    let r = call("PUT", format!("/api/users/{com}/quota"))
        .cookie(&admin)
        .json(serde_json::json!({ "quota": 100_000 }))
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
    let seed_dir = tempfile::tempdir().unwrap();
    let folder = seed_dir.path().join("Grande");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("grande.webm"), vec![7u8; 400_000]).unwrap();
    std::fs::write(folder.join("info.txt"), b"x").unwrap();
    let (magnet, _seeder) = seed(seed_dir.path(), "Grande").await;
    let r = call("POST", "/api/torrents")
        .cookie(&with)
        .json(serde_json::json!({ "magnet": magnet }))
        .send(&s)
        .await;
    assert_eq!(r.status, 202);
    let id = r.json()["id"].as_str().unwrap().to_string();
    let t = wait_for(&s, &with, &id, &["error", "done", "downloading"]).await;
    assert_eq!(t["state"], "error", "{t}");
    assert_eq!(t["done"], 0);
    assert!(t["error"].as_str().unwrap().contains("cota"), "{t}");
    // Others' downloads are not visible; the admin sees all.
    let mine = call("GET", "/api/torrents")
        .cookie(&with)
        .send(&s)
        .await
        .json();
    assert_eq!(mine["items"].as_array().unwrap().len(), 1);
    let r = call("DELETE", format!("/api/torrents/{id}"))
        .cookie(&without)
        .send(&s)
        .await;
    assert_eq!(r.status, 403);
    let r = call("DELETE", format!("/api/torrents/{id}"))
        .cookie(&with)
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
}
