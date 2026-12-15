//! Fase 4: assistir junto (salas por WebSocket).
mod support;
use futures_util::{SinkExt, StreamExt};
use support::*;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn join(port: u16, code: &str, cookie: &str) -> Result<Ws, u16> {
    let mut req = format!("ws://127.0.0.1:{port}/api/party/{code}/ws")
        .into_client_request()
        .unwrap();
    let h = req.headers_mut();
    h.insert("cookie", cookie.parse().unwrap());
    h.insert(
        "origin",
        format!("http://127.0.0.1:{port}").parse().unwrap(),
    );
    h.insert("host", format!("127.0.0.1:{port}").parse().unwrap());
    match tokio_tungstenite::connect_async(req).await {
        Ok((ws, _)) => Ok(ws),
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => Err(r.status().as_u16()),
        Err(e) => panic!("{e}"),
    }
}

/// Next "state" message (skips pongs).
async fn state(ws: &mut Ws) -> serde_json::Value {
    loop {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next())
            .await
            .expect("message in time")
            .unwrap()
            .unwrap();
        if let Message::Text(t) = msg {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["t"] == "state" {
                return v;
            }
        }
    }
}

async fn send(ws: &mut Ws, v: serde_json::Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

#[tokio::test]
async fn two_people_share_play_pause_and_seek() {
    let s = server();
    let ana = owner(&s).await;
    call("POST", "/api/users")
        .cookie(&ana)
        .json(serde_json::json!({"name":"Beto","password":"senha-do-beto-1","can_upload":false,"blocked_genres":["Terror"],"blocked_collections":[]}))
        .send(&s)
        .await;
    let beto = login(&s, "Beto", "senha-do-beto-1", "x").await.cookie();
    let up = upload(&s, &ana, "filme.wav", wav(4000)).await.json();
    let mid = up[0]["id"].as_str().unwrap().to_string();

    let r = call("POST", "/api/party")
        .cookie(&ana)
        .json(serde_json::json!({"media_id": mid, "position": 12.5}))
        .send(&s)
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let code = r.json()["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 6);

    let info = call("GET", format!("/api/party/{}", code.to_lowercase()))
        .cookie(&beto)
        .send(&s)
        .await;
    assert_eq!(info.status, 200, "codes are case-insensitive");
    assert_eq!(info.json()["media"]["id"], mid.as_str());

    let port = listen(&s).await;
    let mut a = join(port, &code, &ana).await.unwrap();
    let first = state(&mut a).await;
    assert_eq!(first["paused"], true);
    assert_eq!(first["position"], 12.5);

    let mut b = join(port, &code, &beto).await.unwrap();
    let joined = state(&mut b).await;
    assert_eq!(joined["members"], 2);
    assert_eq!(state(&mut a).await["members"], 2, "A sees B arrive");

    send(&mut a, serde_json::json!({"t":"play","position":20.0})).await;
    let got = state(&mut b).await;
    assert_eq!(got["paused"], false);
    assert_eq!(got["position"], 20.0);
    assert_eq!(got["by"], "Dona");
    let _ = state(&mut a).await;

    send(&mut b, serde_json::json!({"t":"seek","position":95.0})).await;
    let got = state(&mut a).await;
    assert_eq!(got["position"], 95.0);
    assert_eq!(got["by"], "Beto");
    let _ = state(&mut b).await;

    send(&mut b, serde_json::json!({"t":"ping","id":7})).await;
    loop {
        if let Some(Ok(Message::Text(t))) = b.next().await {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["t"] == "pong" {
                assert_eq!(v["id"], 7);
                assert!(v["server_time"].as_f64().unwrap() > 1.0e12);
                break;
            }
        }
    }

    b.close(None).await.unwrap();
    assert_eq!(state(&mut a).await["members"], 1, "A sees B leave");
}

#[tokio::test]
async fn blocked_profiles_cannot_join_and_strangers_need_a_login() {
    let s = server();
    let ana = owner(&s).await;
    call("POST", "/api/users")
        .cookie(&ana)
        .json(serde_json::json!({"name":"Kid","password":"senha-da-crianca","can_upload":false,"blocked_genres":["Terror"],"blocked_collections":[]}))
        .send(&s)
        .await;
    let kid = login(&s, "Kid", "senha-da-crianca", "x").await.cookie();
    let up = upload(&s, &ana, "medo.wav", wav(2000)).await.json();
    let mid = up[0]["id"].as_str().unwrap().to_string();
    call("PUT", format!("/api/media/{mid}"))
        .cookie(&ana)
        .json(serde_json::json!({"name":"medo.wav","genre":"Terror"}))
        .send(&s)
        .await;
    let code = call("POST", "/api/party")
        .cookie(&ana)
        .json(serde_json::json!({"media_id": mid}))
        .send(&s)
        .await
        .json()["code"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        call("GET", format!("/api/party/{code}"))
            .cookie(&kid)
            .send(&s)
            .await
            .status,
        403
    );
    let port = listen(&s).await;
    assert_eq!(join(port, &code, &kid).await.err(), Some(403));
    assert_eq!(join(port, &code, "hs_session=nada").await.err(), Some(401));
    assert_eq!(join(port, "ZZZZZZ", &ana).await.err(), Some(404));
}
