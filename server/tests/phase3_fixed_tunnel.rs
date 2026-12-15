//! Fase 3: túnel Cloudflare com endereço fixo (token + hostname), testado com
//! um cloudflared falso: nada sai para a internet.
#![cfg(unix)]
mod support;
use std::os::unix::fs::PermissionsExt;
use support::*;

#[tokio::test]
async fn fixed_tunnel_uses_the_token_from_env_and_serves_the_public_host() {
    let s = server();
    let bin = s.dir.path().join("fake-cloudflared");
    let log = s.dir.path().join("args.txt");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo 'cloudflared version 2026.1.0'; exit 0; }}\necho \"$@|$TUNNEL_TOKEN\" > '{}'\necho 'INF Registered tunnel connection connIndex=0' >&2\nexec sleep 30\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    // This test binary only: no other test reads these.
    unsafe {
        std::env::set_var("SONAM_CLOUDFLARED", &bin);
        std::env::set_var("SONAM_TUNNEL_PORT", port.to_string());
    }
    let admin = owner(&s).await;
    let r = call("PUT", "/api/settings")
        .cookie(&admin)
        .json(serde_json::json!({
            "tunnel_host": "https://Casa.Exemplo.com.br/",
            "tunnel_token": "cloudflared service install eyJhIjoiZmFrZSJ9",
            "tunnel": true
        }))
        .send(&s)
        .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));

    let mut url = None;
    for _ in 0..100 {
        let st = call("GET", "/api/settings")
            .cookie(&admin)
            .send(&s)
            .await
            .json();
        assert!(st["tunnel"].get("token").is_none(), "token never returned");
        assert_eq!(st["tunnel"]["named"], true);
        if st["tunnel"]["status"]["state"] == "on" {
            url = st["tunnel"]["status"]["url"].as_str().map(String::from);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(url.as_deref(), Some("https://casa.exemplo.com.br"));
    let args = std::fs::read_to_string(&log).unwrap();
    assert!(args.starts_with("tunnel --no-autoupdate run|"), "{args}");
    assert!(
        args.trim_end().ends_with("|eyJhIjoiZmFrZSJ9"),
        "token via env: {args}"
    );
    assert!(
        !args.split('|').next().unwrap().contains("eyJ"),
        "token not in argv"
    );

    // What cloudflared would forward: the public Host on the fixed loopback port.
    let raw = tokio::task::spawn_blocking(move || {
        use std::io::{Read, Write};
        let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(
            b"GET /api/status HTTP/1.1\r\nHost: casa.exemplo.com.br\r\ncf-connecting-ip: 198.51.100.7\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).unwrap();
        out
    })
    .await
    .unwrap();
    assert!(raw.starts_with("HTTP/1.1 200"), "{raw}");
    assert!(
        raw.contains("\"local\":false"),
        "visitors through the tunnel are never local"
    );

    let r = call("PUT", "/api/settings")
        .cookie(&admin)
        .json(serde_json::json!({"tunnel": false}))
        .send(&s)
        .await;
    assert_eq!(r.status, 200);
}

#[tokio::test]
async fn invalid_tunnel_hostnames_are_refused() {
    let s = server();
    let admin = owner(&s).await;
    for host in ["sonam.local", "203.0.113.7", "sem-ponto"] {
        let r = call("PUT", "/api/settings")
            .cookie(&admin)
            .json(serde_json::json!({ "tunnel_host": host }))
            .send(&s)
            .await;
        assert_eq!(r.status, 400, "{host}");
    }
}
