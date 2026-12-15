//! Fase 2: envio retomável (subconjunto tus 1.0).
mod support;
use support::*;

async fn create(s: &Server, cookie: &str, name: &str, size: usize) -> Reply {
    call("POST", "/api/uploads")
        .cookie(cookie)
        .header("tus-resumable", "1.0.0")
        .header("upload-length", &size.to_string())
        .header("upload-metadata", &format!("filename {}", b64(name)))
        .send(s)
        .await
}
async fn patch(s: &Server, cookie: &str, url: &str, offset: usize, bytes: &[u8]) -> Reply {
    call("PATCH", url)
        .cookie(cookie)
        .header("tus-resumable", "1.0.0")
        .header("content-type", "application/offset+octet-stream")
        .header("upload-offset", &offset.to_string())
        .bytes(bytes.to_vec())
        .send(s)
        .await
}
async fn offset(s: &Server, cookie: &str, url: &str) -> (u16, Option<u64>) {
    let r = call("HEAD", url).cookie(cookie).send(s).await;
    (
        r.status.as_u16(),
        r.headers
            .get("upload-offset")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok()),
    )
}

#[tokio::test]
async fn upload_resumes_after_a_restart_and_lands_in_the_library() {
    let s = server();
    let cookie = owner(&s).await;
    let file = wav(50_000);
    let r = create(&s, &cookie, "Férias.wav", file.len()).await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let url = r.headers["location"].to_str().unwrap().to_string();

    let half = file.len() / 2;
    let r = patch(&s, &cookie, &url, 0, &file[..half]).await;
    assert_eq!(r.status, 204);
    assert_eq!(r.headers["upload-offset"], half.to_string().as_str());
    assert!(
        r.headers.get("sonam-media-id").is_none(),
        "not finished yet"
    );

    // Server restarts in the middle of the upload.
    let s = restart(s);
    assert_eq!(offset(&s, &cookie, &url).await, (200, Some(half as u64)));

    // A stale client that thinks it is at 0 is told the real offset.
    let r = patch(&s, &cookie, &url, 0, &file[..10]).await;
    assert_eq!(r.status, 409);
    assert_eq!(r.headers["upload-offset"], half.to_string().as_str());

    let r = patch(&s, &cookie, &url, half, &file[half..]).await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    let mid = r.headers["sonam-media-id"].to_str().unwrap().to_string();

    let media = call("GET", "/api/media")
        .cookie(&cookie)
        .send(&s)
        .await
        .json();
    let item = media
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == mid.as_str())
        .expect("indexed");
    assert_eq!(item["name"], "Férias.wav");
    assert_eq!(item["kind"], "audio");
    let got = call("GET", format!("/api/media/{mid}/stream"))
        .cookie(&cookie)
        .send(&s)
        .await;
    assert_eq!(got.body, file, "bytes identical after resume");
    assert_eq!(
        offset(&s, &cookie, &url).await.0,
        404,
        "finished upload is gone"
    );
}

#[tokio::test]
async fn another_profile_cannot_see_or_continue_my_upload() {
    let s = server();
    let admin = owner(&s).await;
    call("POST", "/api/users")
        .cookie(&admin)
        .json(serde_json::json!({"name":"Beto","password":"senha-do-beto-1","can_upload":true,"blocked_genres":[],"blocked_collections":[]}))
        .send(&s)
        .await;
    let beto = login(&s, "Beto", "senha-do-beto-1", "x").await.cookie();
    let r = create(&s, &admin, "a.wav", 100).await;
    let url = r.headers["location"].to_str().unwrap().to_string();
    assert_eq!(offset(&s, &beto, &url).await.0, 404);
    assert_eq!(patch(&s, &beto, &url, 0, &[0; 10]).await.status, 404);
    assert_eq!(
        call("DELETE", &url).cookie(&beto).send(&s).await.status,
        404
    );
}

#[tokio::test]
async fn profiles_without_upload_permission_are_refused() {
    let s = server();
    let admin = owner(&s).await;
    call("POST", "/api/users")
        .cookie(&admin)
        .json(serde_json::json!({"name":"Vó","password":"senha-da-vo-123","can_upload":false,"blocked_genres":[],"blocked_collections":[]}))
        .send(&s)
        .await;
    let vo = login(&s, "Vó", "senha-da-vo-123", "x").await.cookie();
    assert_eq!(create(&s, &vo, "a.wav", 100).await.status, 403);
}

#[tokio::test]
async fn quota_counts_uploads_in_progress() {
    let s = server();
    let admin = owner(&s).await;
    let me = call("GET", "/api/me").cookie(&admin).send(&s).await.json();
    call(
        "PUT",
        format!("/api/users/{}/quota", me["id"].as_str().unwrap()),
    )
    .cookie(&admin)
    .json(serde_json::json!({"quota": 10_000}))
    .send(&s)
    .await;
    assert_eq!(create(&s, &admin, "a.wav", 6_000).await.status, 201);
    assert_eq!(
        create(&s, &admin, "b.wav", 6_000).await.status,
        413,
        "the first upload already reserved its size"
    );
}

#[tokio::test]
async fn bytes_past_the_declared_length_and_unknown_formats_are_rejected() {
    let s = server();
    let cookie = owner(&s).await;
    let r = create(&s, &cookie, "a.wav", 10).await;
    let url = r.headers["location"].to_str().unwrap().to_string();
    assert_eq!(patch(&s, &cookie, &url, 0, &[0; 20]).await.status, 400);
    assert_eq!(offset(&s, &cookie, &url).await.1, Some(0));

    let exe = b"MZ\x90\x00 not a media file at all......";
    let r = create(&s, &cookie, "virus.mp4", exe.len()).await;
    let url = r.headers["location"].to_str().unwrap().to_string();
    let r = patch(&s, &cookie, &url, 0, exe).await;
    assert_eq!(r.status, 415);
    assert_eq!(
        offset(&s, &cookie, &url).await.0,
        404,
        "rejected file removed"
    );
    let media = call("GET", "/api/media")
        .cookie(&cookie)
        .send(&s)
        .await
        .json();
    assert!(media.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn giving_up_removes_the_partial_file() {
    let s = server();
    let cookie = owner(&s).await;
    let r = create(&s, &cookie, "a.wav", 1000).await;
    let url = r.headers["location"].to_str().unwrap().to_string();
    patch(&s, &cookie, &url, 0, &[1; 100]).await;
    let id = url.rsplit('/').next().unwrap();
    let file = s.dir.path().join("uploads").join(format!("{id}.part"));
    assert!(file.exists());
    assert_eq!(
        call("DELETE", &url).cookie(&cookie).send(&s).await.status,
        204
    );
    assert!(!file.exists());
    assert_eq!(offset(&s, &cookie, &url).await.0, 404);
}
