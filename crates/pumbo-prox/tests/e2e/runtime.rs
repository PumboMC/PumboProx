//! Reload, metrics, stopping and the particle repair of a running proxy.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn reload_and_metrics_endpoint() {
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let text = config(backend, "") + &format!("\nlogging:\n  metrics-bind: \"127.0.0.1:{port}\"\n");
    let path = std::env::temp_dir().join(format!("pumbo-e3-reload-{}.yml", std::process::id()));
    std::fs::write(&path, format!("{text}\nstatus:\n  motd: first\n")).unwrap();
    let (proxy, addr) =
        start_proxy_at(&std::fs::read_to_string(&path).unwrap(), Some(path.clone())).await;
    let status = || async {
        let json = pumbo_testclient::status(addr, module(777)).await.unwrap().1;
        serde_json::from_str::<serde_json::Value>(&json).unwrap()
    };
    let motd = |json: String| {
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        pumbo_text::Component::from_json_value(&v["description"])
            .unwrap()
            .plain_text()
    };
    assert_eq!(
        motd(pumbo_testclient::status(addr, module(777)).await.unwrap().1),
        "first"
    );
    // No server-icon.png: the Pumbo icon.
    let pumbo = status().await["favicon"].as_str().unwrap().to_string();
    // The server icon comes with a reload, without a restart.
    let icon = path.with_extension("png");
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend([0, 0, 0, 64, 0, 0, 0, 64, 8, 6, 0, 0, 0]);
    std::fs::write(&icon, png).unwrap();
    std::fs::write(
        &path,
        format!("{text}\nstatus:\n  motd: second\n  favicon: {icon:?}\n"),
    )
    .unwrap();
    proxy.reload().unwrap();
    assert_eq!(
        motd(pumbo_testclient::status(addr, module(777)).await.unwrap().1),
        "second"
    );
    let favicon = status().await["favicon"].as_str().unwrap().to_string();
    assert!(
        favicon.starts_with("data:image/png;base64,iVBORw0KGgo") && favicon != pumbo,
        "{favicon}"
    );
    // A broken file keeps the old config: a value of the wrong type...
    std::fs::write(&path, "listener:\n  - bind: [5]\n").unwrap();
    assert!(proxy.reload().is_err());
    // ...and a file that is not valid YAML (bad indentation), with its line.
    std::fs::write(
        &path,
        format!("{text}\nstatus:\n    motd: third\n  max-players: 5\n"),
    )
    .unwrap();
    let err = proxy.reload().unwrap_err().to_string();
    assert!(err.contains("line"), "{err}");
    assert_eq!(
        motd(pumbo_testclient::status(addr, module(777)).await.unwrap().1),
        "second"
    );

    let get = |path: &'static str| async move {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).await.unwrap();
        reply
    };
    let reply = get("/metrics").await;
    assert!(reply.starts_with("HTTP/1.1 200 OK"), "{reply}");
    assert!(
        reply.contains("pumboprox_status_total{kind=\"modern\"} 5"),
        "{reply}"
    );
    let ready = get("/ready").await;
    assert!(ready.starts_with("HTTP/1.1 200 OK"), "{ready}");
    // Stopping: not ready at once, while the process still lives.
    proxy.stop();
    let ready = get("/ready").await;
    assert!(ready.starts_with("HTTP/1.1 503"), "{ready}");
    let health = get("/health").await;
    assert!(health.starts_with("HTTP/1.1 200 OK"), "{health}");
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_file(&icon).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_kicks_players_and_closes_listeners() {
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    let (proxy, addr) = start_proxy(&config(backend, "")).await;
    let mut c = login_to_play(addr, "Leaver").await;
    proxy.stop();
    assert_eq!(
        wait_kick(&mut c, Duration::from_secs(3)).await.as_deref(),
        Some("The proxy is shutting down.")
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(TcpStream::connect(addr).await.is_err(), "listener closed");
}

/// Pumpkin 0.2.0 sends an eyeblossom's `trail` without options (Pumpkin issue
/// #3065); a 26.3 client gets it with vanilla's options, correct packets
/// unchanged, compressed or not (D-COMPAT-1).
#[tokio::test(flavor = "multi_thread")]
async fn pumpkin_trail_particle_is_repaired() {
    let particles = pumbo_data::tables(pumbo_protocol::ProtocolVersion::V777)
        .unwrap()
        .registry("particle_type")
        .unwrap();
    let particle = |name| i32::try_from(particles.id(name).unwrap()).unwrap();
    let (trail, flame) = (particle("trail"), particle("flame"));
    let packet = |particle: i32, options: &[u8]| {
        let mut p = Vec::new();
        p.put_varint(particle);
        p.put_bytes(options);
        p.put_bool(false);
        p.put_bool(false);
        [10.5, 64.5, -3.5].iter().for_each(|v| p.put_f64(*v));
        (0..6).for_each(|_| p.put_f32(0.0));
        p.put_varint(1);
        p.put_varint(0);
        p
    };
    let options = |target: [f64; 3], color: i32, duration: i32| {
        let mut o = Vec::new();
        target.iter().for_each(|v| o.put_f64(*v));
        o.put_i32(color);
        o.put_varint(duration);
        o
    };
    let broken = packet(trail, &[]);
    let repaired = packet(trail, &options([10.5, 66.0, -3.5], 0xFC7812, 20));
    let correct = packet(trail, &options([1.0, 2.0, 3.0], 0x5F5F5F, 7));
    let other = packet(flame, &[]);
    let id = module(777)
        .packet_id(
            Phase::Play,
            Direction::Clientbound,
            PacketKind::LevelParticles,
        )
        .unwrap();
    // 256: the particles go uncompressed; 16: compressed.
    for compression in [256, 16] {
        let sent = [&broken, &correct, &other, &broken];
        let (backend, _) = fake_backend(BackendOpts {
            compression: Some(compression),
            play: sent.iter().map(|p| (id, p.to_vec())).collect(),
            ..BackendOpts::default()
        })
        .await;
        let (proxy, addr) = start_proxy(&config(backend, "")).await;
        let mut c = login_to_play(addr, "Bloom").await;
        let mut got = Vec::new();
        while got.len() < sent.len() {
            let (k, f) = c.recv().await.unwrap();
            if k == Some(PacketKind::LevelParticles) {
                got.push(f.payload.to_vec());
            }
        }
        let want = [&repaired, &correct, &other, &repaired].map(Vec::clone);
        assert_eq!(got, want, "{compression}");
        assert_eq!(
            proxy
                .metrics
                .fixed_trails
                .load(std::sync::atomic::Ordering::Relaxed),
            2
        );
    }
}
