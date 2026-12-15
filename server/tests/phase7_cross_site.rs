//! Fase 7 (revisão de segurança local): as rotas novas recusam pedidos de
//! outro site, inclusive o WebSocket do assistir junto (sequestro de WS).
mod support;
use support::*;

#[tokio::test]
async fn new_routes_refuse_other_sites() {
    let s = server();
    let admin = owner(&s).await;
    let routes = [
        ("GET", "/api/party/ABC234/ws"),
        ("POST", "/api/party"),
        ("PUT", "/api/progress/batch"),
        ("POST", "/api/torrents"),
        ("GET", "/api/backup/database"),
        ("DELETE", "/api/trash"),
    ];
    for (m, p) in routes {
        let r = call(m, p)
            .cookie(&admin)
            .header("origin", "https://site-malicioso.example")
            .header("connection", "upgrade")
            .header("upgrade", "websocket")
            .send(&s)
            .await;
        assert_eq!(r.status, 403, "{m} {p} com Origin de outro site");
        let r = call(m, p)
            .cookie(&admin)
            .header("sec-fetch-site", "cross-site")
            .send(&s)
            .await;
        assert_eq!(r.status, 403, "{m} {p} com Sec-Fetch-Site cross-site");
    }
}
