//! Fase 4: várias pessoas assistindo ao mesmo tempo, e biblioteca paginada.
mod support;
use support::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forty_viewers_seek_and_save_progress_at_the_same_time() {
    let s = server();
    let admin = owner(&s).await;
    let file = wav(2 * 1024 * 1024);
    let up = upload(&s, &admin, "filme.wav", file.clone()).await.json();
    let mid = up[0]["id"].as_str().unwrap().to_string();
    let s = std::sync::Arc::new(s);
    let file = std::sync::Arc::new(file);
    let started = std::time::Instant::now();
    let mut tasks = vec![];
    for viewer in 0..40u64 {
        let (s, file, mid, admin) = (s.clone(), file.clone(), mid.clone(), admin.clone());
        tasks.push(tokio::spawn(async move {
            for k in 0..5u64 {
                let start = ((viewer * 7919 + k * 104_729) % (file.len() as u64 - 70_000)) as usize;
                let end = start + 65_535;
                let r = call("GET", format!("/api/media/{mid}/stream"))
                    .cookie(&admin)
                    .header("range", &format!("bytes={start}-{end}"))
                    .send(&s)
                    .await;
                assert_eq!(r.status, 206);
                assert_eq!(
                    r.body,
                    file[start..=end],
                    "viewer {viewer} got the right bytes"
                );
                let p = call("PUT", format!("/api/media/{mid}/progress"))
                    .cookie(&admin)
                    .json(serde_json::json!({"seconds": (viewer * 10 + k) as f64}))
                    .send(&s)
                    .await;
                assert_eq!(p.status, 200);
            }
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    let took = started.elapsed();
    eprintln!("200 range reads + 200 progress writes in {took:?}");
    assert!(took < std::time::Duration::from_secs(30), "took {took:?}");
}

#[tokio::test]
async fn library_comes_in_pages_with_the_total() {
    let s = server();
    let admin = owner(&s).await;
    for i in 0..7 {
        assert_eq!(
            upload(&s, &admin, &format!("faixa-{i}.wav"), wav(100 + i))
                .await
                .status,
            200
        );
    }
    let all = call("GET", "/api/media").cookie(&admin).send(&s).await;
    assert_eq!(
        all.json().as_array().unwrap().len(),
        7,
        "no limit: everything"
    );
    assert_eq!(all.headers["x-total-count"], "7");
    let p1 = call("GET", "/api/media?limit=3&sort=name")
        .cookie(&admin)
        .send(&s)
        .await;
    let p3 = call("GET", "/api/media?limit=3&offset=6&sort=name")
        .cookie(&admin)
        .send(&s)
        .await;
    let names = |r: &Reply| -> Vec<String> {
        r.json()
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names(&p1), ["faixa-0.wav", "faixa-1.wav", "faixa-2.wav"]);
    assert_eq!(names(&p3), ["faixa-6.wav"]);
    assert_eq!(p3.headers["x-total-count"], "7");
}
