//! In-process HTTP helpers for integration tests (real router, real SQLite in
//! a temporary folder, no network).
#![allow(dead_code)]
use axum::{
    Router,
    body::Body,
    extract::ConnectInfo,
    http::{HeaderMap, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use std::net::SocketAddr;
use tower::ServiceExt;

pub const HOST: &str = "127.0.0.1:8096";
pub const ORIGIN: &str = "http://127.0.0.1:8096";

pub struct Server {
    pub dir: tempfile::TempDir,
    pub state: sonam_server::AppState,
    pub app: Router,
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}
impl Reply {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null)
    }
    pub fn cookie(&self) -> String {
        self.headers
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .unwrap_or("")
            .to_string()
    }
}

pub fn server() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let state = sonam_server::state_with(
        dir.path().into(),
        sonam_server::Options {
            trust_loopback: true,
            setup_token: None,
        },
    )
    .unwrap();
    let app = sonam_server::router(state.clone());
    Server { dir, state, app }
}

pub struct Call<'a> {
    method: &'a str,
    path: String,
    cookie: Option<String>,
    headers: Vec<(String, String)>,
    body: Body,
}

pub fn call<'a>(method: &'a str, path: impl Into<String>) -> Call<'a> {
    Call {
        method,
        path: path.into(),
        cookie: None,
        headers: vec![],
        body: Body::empty(),
    }
}

impl<'a> Call<'a> {
    pub fn cookie(mut self, c: &str) -> Self {
        self.cookie = Some(c.into());
        self
    }
    pub fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
    pub fn json(mut self, v: serde_json::Value) -> Self {
        self.headers
            .push(("content-type".into(), "application/json".into()));
        self.body = Body::from(v.to_string());
        self
    }
    pub fn bytes(mut self, b: Vec<u8>) -> Self {
        self.body = Body::from(b);
        self
    }
    pub async fn send(self, s: &Server) -> Reply {
        let mut b = Request::builder()
            .method(self.method)
            .uri(&self.path)
            .header("host", HOST)
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
        if let Some(c) = &self.cookie {
            b = b.header("cookie", c);
        }
        // A test that sets its own Origin replaces the same-site one.
        if !self
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("origin"))
        {
            b = b.header("origin", ORIGIN);
        }
        for (k, v) in &self.headers {
            b = b.header(k, v);
        }
        let r = s
            .app
            .clone()
            .oneshot(b.body(self.body).unwrap())
            .await
            .unwrap();
        let status = r.status();
        let headers = r.headers().clone();
        let body = r.into_body().collect().await.unwrap().to_bytes().to_vec();
        Reply {
            status,
            headers,
            body,
        }
    }
}

pub const PASSWORD: &str = "senha-de-teste-123";

/// Creates the owner and returns its session cookie.
pub async fn owner(s: &Server) -> String {
    let r = call("POST", "/api/setup")
        .json(serde_json::json!({"name":"Dona","password":PASSWORD}))
        .send(s)
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    r.cookie()
}

pub async fn login(s: &Server, name: &str, password: &str, ua: &str) -> Reply {
    call("POST", "/api/login")
        .header("user-agent", ua)
        .json(serde_json::json!({"name":name,"password":password}))
        .send(s)
        .await
}

/// A tiny valid WAV file (sniffed as audio).
pub fn wav(bytes: usize) -> Vec<u8> {
    let data = vec![0u8; bytes];
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&((36 + data.len()) as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&8000u32.to_le_bytes());
    v.extend_from_slice(&8000u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&8u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(&data);
    v
}

pub async fn upload(s: &Server, cookie: &str, name: &str, content: Vec<u8>) -> Reply {
    let boundary = "sonam-test-boundary";
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(&content);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let len = body.len().to_string();
    call("POST", "/api/media")
        .cookie(cookie)
        .header(
            "content-type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .header("content-length", &len)
        .bytes(body)
        .send(s)
        .await
}

/// Same data folder, new server process state (simulates a restart).
pub fn restart(s: Server) -> Server {
    let Server { dir, state, .. } = s;
    drop(state);
    let state = sonam_server::state_with(
        dir.path().into(),
        sonam_server::Options {
            trust_loopback: true,
            setup_token: None,
        },
    )
    .unwrap();
    let app = sonam_server::router(state.clone());
    Server { dir, state, app }
}

pub fn b64(s: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(s)
}

/// Serves the router on a real loopback port (needed for WebSockets).
pub async fn listen(s: &Server) -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let app = s
        .app
        .clone()
        .into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    port
}
