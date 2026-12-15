//! Fase 1: aparelhos conectados, troca/redefinição de senha, cota e download.
mod support;
use support::*;

#[tokio::test]
async fn devices_are_listed_and_can_be_signed_out() {
    let s = server();
    let first = owner(&s).await;
    let phone = login(
        &s,
        "Dona",
        PASSWORD,
        "Mozilla/5.0 (Linux; Android 14) Chrome/140.0 Mobile",
    )
    .await;
    assert_eq!(phone.status, 200);
    let phone = phone.cookie();

    let list = call("GET", "/api/me/devices").cookie(&first).send(&s).await;
    assert_eq!(list.status, 200);
    let devices = list.json();
    let devices = devices.as_array().unwrap();
    assert_eq!(devices.len(), 2);
    let other = devices
        .iter()
        .find(|d| d["current"] == false)
        .expect("the phone session");
    assert_eq!(other["device"], "Chrome no Android");

    let id = other["id"].as_str().unwrap();
    let r = call("DELETE", format!("/api/me/devices/{id}"))
        .cookie(&first)
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
    let r = call("GET", "/api/me").cookie(&phone).send(&s).await;
    assert_eq!(r.status, 401, "revoked device is signed out");
    let r = call("GET", "/api/me").cookie(&first).send(&s).await;
    assert_eq!(r.status, 200, "current device stays signed in");
}

#[tokio::test]
async fn cannot_revoke_someone_elses_device() {
    let s = server();
    let admin = owner(&s).await;
    let r = call("POST", "/api/users")
        .cookie(&admin)
        .json(serde_json::json!({"name":"Beto","password":"senha-do-beto-1","can_upload":false,"blocked_genres":[],"blocked_collections":[]}))
        .send(&s)
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let beto = login(&s, "Beto", "senha-do-beto-1", "Firefox/130.0")
        .await
        .cookie();
    let mine = call("GET", "/api/me/devices")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    let id = mine[0]["id"].as_str().unwrap().to_string();
    let r = call("DELETE", format!("/api/me/devices/{id}"))
        .cookie(&beto)
        .send(&s)
        .await;
    assert_eq!(r.status, 404);
    assert_eq!(
        call("GET", "/api/me").cookie(&admin).send(&s).await.status,
        200
    );
}

#[tokio::test]
async fn changing_the_password_signs_out_the_other_devices() {
    let s = server();
    let here = owner(&s).await;
    let tv = login(&s, "Dona", PASSWORD, "Roku/DVP-14.0").await.cookie();

    let wrong = call("POST", "/api/me/password")
        .cookie(&here)
        .json(serde_json::json!({"current":"errada-errada","new":"nova-senha-forte-1"}))
        .send(&s)
        .await;
    assert_eq!(wrong.status, 401);

    let r = call("POST", "/api/me/password")
        .cookie(&here)
        .json(serde_json::json!({"current":PASSWORD,"new":"nova-senha-forte-1"}))
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(
        call("GET", "/api/me").cookie(&tv).send(&s).await.status,
        401
    );
    assert_eq!(
        call("GET", "/api/me").cookie(&here).send(&s).await.status,
        200
    );
    assert_eq!(login(&s, "Dona", PASSWORD, "x").await.status, 401);
    assert_eq!(
        login(&s, "Dona", "nova-senha-forte-1", "x").await.status,
        200
    );
}

#[tokio::test]
async fn admin_resets_a_forgotten_password() {
    let s = server();
    let admin = owner(&s).await;
    call("POST", "/api/users")
        .cookie(&admin)
        .json(serde_json::json!({"name":"Beto","password":"senha-do-beto-1","can_upload":false,"blocked_genres":[],"blocked_collections":[]}))
        .send(&s)
        .await;
    let beto = login(&s, "Beto", "senha-do-beto-1", "x").await.cookie();
    let users = call("GET", "/api/users")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    let id = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "Beto")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call("PUT", format!("/api/users/{id}/password"))
        .cookie(&beto)
        .json(serde_json::json!({"password":"tentativa-123"}))
        .send(&s)
        .await;
    assert_eq!(r.status, 403, "only the admin");
    let r = call("PUT", format!("/api/users/{id}/password"))
        .cookie(&admin)
        .json(serde_json::json!({"password":"senha-nova-do-beto"}))
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(
        call("GET", "/api/me").cookie(&beto).send(&s).await.status,
        401
    );
    assert_eq!(
        login(&s, "Beto", "senha-nova-do-beto", "x").await.status,
        200
    );
}

#[tokio::test]
async fn quota_refuses_uploads_past_the_limit() {
    let s = server();
    let admin = owner(&s).await;
    let me = call("GET", "/api/me").cookie(&admin).send(&s).await.json();
    let id = me["id"].as_str().unwrap();
    let r = call("PUT", format!("/api/users/{id}/quota"))
        .cookie(&admin)
        .json(serde_json::json!({"quota": 6000}))
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(upload(&s, &admin, "a.wav", wav(4000)).await.status, 200);
    let r = upload(&s, &admin, "b.wav", wav(4000)).await;
    assert_eq!(r.status, 413, "{}", String::from_utf8_lossy(&r.body));
    let storage = call("GET", "/api/me/storage")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert_eq!(storage["quota"], 6000);
    assert!(storage["used"].as_u64().unwrap() >= 4000);
    let items = call("GET", "/api/media")
        .cookie(&admin)
        .send(&s)
        .await
        .json();
    assert_eq!(
        items.as_array().unwrap().len(),
        1,
        "refused file is not kept"
    );

    call("PUT", format!("/api/users/{id}/quota"))
        .cookie(&admin)
        .json(serde_json::json!({"quota": null}))
        .send(&s)
        .await;
    assert_eq!(upload(&s, &admin, "b.wav", wav(4000)).await.status, 200);
}

#[tokio::test]
async fn download_sends_the_file_as_an_attachment_with_its_name() {
    let s = server();
    let admin = owner(&s).await;
    let up = upload(&s, &admin, "Música ção.wav", wav(1000)).await.json();
    let id = up[0]["id"].as_str().unwrap();
    let inline = call("GET", format!("/api/media/{id}/stream"))
        .cookie(&admin)
        .send(&s)
        .await;
    assert_eq!(inline.headers["content-disposition"], "inline");
    let d = call("GET", format!("/api/media/{id}/stream?download=1"))
        .cookie(&admin)
        .send(&s)
        .await;
    assert_eq!(d.status, 200);
    let cd = d.headers["content-disposition"].to_str().unwrap();
    assert!(cd.starts_with("attachment;"), "{cd}");
    assert!(
        cd.contains("filename*=UTF-8''M%C3%BAsica%20%C3%A7%C3%A3o.wav"),
        "{cd}"
    );
    let ranged = call("GET", format!("/api/media/{id}/stream?download=1"))
        .cookie(&admin)
        .header("range", "bytes=0-9")
        .send(&s)
        .await;
    assert_eq!(ranged.status, 206, "downloads can resume");
    let anon = call("GET", format!("/api/media/{id}/stream?download=1"))
        .send(&s)
        .await;
    assert_eq!(anon.status, 401);
}
