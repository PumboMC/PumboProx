//! Packet floods, full queues, compression limits and a client that reads slowly.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn packet_flood_is_kicked_and_suggestion_flood_dropped() {
    let (backend, log) = fake_backend(BackendOpts::default()).await;
    let (proxy, addr) = start_proxy(&config(backend, "")).await;
    let mut c = login_to_play(addr, "Spammer").await;
    for i in 0..100 {
        c.send(&CommandSuggestion {
            id: i,
            text: "/tim".into(),
        })
        .await
        .unwrap();
    }
    // Still connected: the next keep-alive arrives and is answered.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut answered = None;
    while tokio::time::Instant::now() < deadline {
        if let Ok((Some(PacketKind::KeepAlive), f)) = c.recv_within(Duration::from_secs(1)).await {
            let k: KeepAlive = c.decode(&f).unwrap();
            c.send(&k).await.unwrap();
            answered = Some(k.id);
            break;
        }
    }
    let id = answered.expect("still connected");
    // The answer travels behind the suggestions on the same stream, so once the
    // backend has it, every forwarded suggestion has been counted.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !log.lock().unwrap().keep_alive_answers.contains(&id) {
        assert!(tokio::time::Instant::now() < deadline, "answer lost");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let suggestions = log.lock().unwrap().suggestions;
    assert!(
        (10..=12).contains(&suggestions),
        "{suggestions} suggestions reached the backend"
    );
    // 2000 packets at once: over 500/s.
    for i in 0..2000 {
        if c.send(&Pong { id: i }).await.is_err() {
            break;
        }
    }
    assert_eq!(
        wait_kick(&mut c, Duration::from_secs(5)).await.as_deref(),
        Some("Too many packets.")
    );
    assert!(
        proxy
            .metrics
            .kicked_packet_rate
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kick_is_not_lost_behind_a_full_queue() {
    use pumbo_prox::server::SessionCmd;
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    let (proxy, addr) = start_proxy(&config(backend, "")).await;
    let mut c = login_to_play(addr, "Banned").await;
    let id = proxy.find_player("Banned").unwrap().id;
    let text = |t: &str| Box::new(pumbo_text::Component::text(t));
    // Far more than the queue holds, faster than the session takes them.
    let dropped = (0..5000)
        .filter(|_| !proxy.send_to(id, SessionCmd::Message(text("spam"))))
        .count();
    assert!(dropped > 0);
    assert!(proxy.send_to(id, SessionCmd::Kick(text("You are banned."))));
    assert!(proxy.send_to(id, SessionCmd::Kick(text("Kicked."))));
    assert_eq!(
        wait_kick(&mut c, Duration::from_secs(10)).await.as_deref(),
        Some("You are banned.")
    );
    let metrics = proxy.metrics.render();
    let line = format!("pumboprox_dropped_packets_total{{kind=\"session_command\"}} {dropped}");
    assert!(metrics.contains(&line), "{line}: {metrics}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_stops_reading_does_not_stop_the_session() {
    use pumbo_prox::server::SessionCmd;
    let (backend, _) = fake_backend(BackendOpts {
        deaf: true,
        ..BackendOpts::default()
    })
    .await;
    let extra = "  client-bytes-per-second: 1000000000\n  client-packets-per-second: 1000000\n";
    let (proxy, addr) = start_proxy(&config(backend, extra)).await;
    let mut c = login_to_play(addr, "Stuffed").await;
    let id = module(777)
        .packet_id(Phase::Play, Direction::Serverbound, PacketKind::Pong)
        .unwrap();
    // Data that does not compress, until the proxy stops taking it.
    let mut x: u32 = 1;
    let chunk: Vec<u8> = (0..32 * 1024)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            x.to_be_bytes()[0]
        })
        .collect();
    let started = tokio::time::Instant::now();
    while let Ok(Ok(())) =
        tokio::time::timeout(Duration::from_secs(1), c.send_raw(id, &chunk)).await
    {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the proxy kept taking data"
        );
    }
    // The session still takes commands at once, not after the write timeout.
    let player = proxy.find_player("Stuffed").unwrap().id;
    let bye = Box::new(pumbo_text::Component::text("Bye."));
    assert!(proxy.send_to(player, SessionCmd::Kick(bye)));
    assert_eq!(
        wait_kick(&mut c, Duration::from_secs(3)).await.as_deref(),
        Some("Bye.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn decompressed_bytes_are_limited_too() {
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    let (proxy, addr) = start_proxy(&config(backend, "")).await;
    let mut c = login_to_play(addr, "Inflater").await;
    let id = module(777)
        .packet_id(Phase::Play, Direction::Serverbound, PacketKind::Pong)
        .unwrap();
    // 40 packets of 512 KiB zeros: about 20 KiB on the wire (under the
    // 1 MiB/s byte limit and the packet limit), 20 MiB to inflate.
    let zeros = vec![0u8; 512 * 1024];
    for _ in 0..40 {
        if c.send_raw(id, &zeros).await.is_err() {
            break;
        }
    }
    assert_eq!(
        wait_kick(&mut c, Duration::from_secs(5)).await.as_deref(),
        Some("Too many packets.")
    );
    assert!(
        proxy
            .metrics
            .kicked_packet_rate
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_frame_is_charged_its_declared_size_before_inflating() {
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    // 400 KB of decompressed data per second.
    let extra = "  client-bytes-per-second: 100000\n";
    let (_proxy, addr) = start_proxy(&config(backend, extra)).await;
    let mut c = login_to_play(addr, "Declarer").await;
    // A real 512 KiB packet uses the limit up.
    let id = module(777)
        .packet_id(Phase::Play, Direction::Serverbound, PacketKind::Pong)
        .unwrap();
    c.send_raw(id, &vec![0u8; 512 * 1024]).await.unwrap();
    // A few bytes that declare 1 MiB: refused before any inflating, so
    // the kick is the limit, not broken compressed data.
    let mut body = Vec::new();
    body.put_varint(1 << 20);
    body.extend_from_slice(&[0x78, 0x9C, 0x03, 0x00]);
    let mut frame = Vec::new();
    frame.put_varint(body.len() as i32);
    frame.extend_from_slice(&body);
    c.write_bytes(&frame).await.unwrap();
    assert_eq!(
        wait_kick(&mut c, Duration::from_secs(3)).await.as_deref(),
        Some("Too many packets.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn compression_bomb_and_oversized_frames_close_the_connection() {
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    let (proxy, addr) = start_proxy(&config(backend, "")).await;
    let mut c = login_to_play(addr, "Bomber").await;
    // Declares 2 GiB uncompressed (threshold 256 is on).
    let mut body = Vec::new();
    body.put_varint(i32::MAX);
    body.extend_from_slice(&[0x78, 0x9C, 0x03, 0x00]);
    let mut frame = Vec::new();
    frame.put_varint(body.len() as i32);
    frame.extend_from_slice(&body);
    c.write_bytes(&frame).await.unwrap();
    assert_eq!(
        wait_kick(&mut c, Duration::from_secs(3)).await.as_deref(),
        Some(""),
        "closed without a message"
    );
    assert!(
        proxy
            .metrics
            .protocol_errors
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 1
    );
    // A login frame over 8 KiB is refused before decoding.
    let mut s = TcpStream::connect(addr).await.unwrap();
    let mut hs = Vec::new();
    Intention {
        protocol: 777,
        address: "x".into(),
        port: 1,
        intent: 2,
    }
    .encode(&mut hs, &Ctx::new(&*module(777), Direction::Serverbound))
    .unwrap();
    let mut out = Vec::new();
    out.put_varint(hs.len() as i32 + 1);
    out.put_varint(0);
    out.extend_from_slice(&hs);
    out.put_varint(20_000);
    out.extend_from_slice(&[0u8; 100]);
    s.write_all(&out).await.unwrap();
    let mut rest = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(3), s.read_to_end(&mut rest)).await;
    assert!(matches!(read, Ok(Ok(_))), "closed");
    // The proxy keeps serving.
    let out = pumbo_testclient::run(addr, module(777), &opts("AfterBomb"))
        .await
        .unwrap();
    assert_eq!(out.ending, Ending::Finished);
}

#[tokio::test(flavor = "multi_thread")]
async fn three_thousand_idle_connections() {
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    // Far longer than the 3000 connects take, so no slot frees up meanwhile.
    let (proxy, addr) = start_proxy(&config(backend, "  handshake-timeout-ms: 10000")).await;
    let mut conns = Vec::new();
    for _ in 0..3000 {
        conns.push(TcpStream::connect(addr).await.unwrap());
    }
    let relaxed = std::sync::atomic::Ordering::Relaxed;
    let m = &proxy.metrics;
    let rejected = || i64::try_from(m.rejected_pending.load(relaxed)).unwrap();
    let pending = || m.pending_logins.load(relaxed);
    wait_for("every connection counted", || {
        rejected() + pending() == 3000
    })
    .await;
    assert!(
        rejected() >= 1000,
        "over max-pending-logins (2000) closed at once"
    );
    // After the handshake timeout every slot is free again.
    wait_for("the handshake timeout", || pending() == 0).await;
    let mut closed = 0;
    for mut s in conns {
        let mut b = [0u8; 1];
        if let Ok(Ok(0)) = tokio::time::timeout(Duration::from_millis(50), s.read(&mut b)).await {
            closed += 1;
        }
    }
    assert_eq!(closed, 3000);
    let out = pumbo_testclient::run(addr, module(777), &opts("AfterFlood"))
        .await
        .unwrap();
    assert_eq!(out.ending, Ending::Finished);
}

/// A client whose downlink is slower than its server (a mobile link, a long
/// chunk load) is still read while the proxy waits to write to it: its
/// packets go on at their own pace, not in one burst once it reads again,
/// which the proxy's and Pumpkin's limit of 500 a second would kick.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_reads_slowly_is_still_read() {
    // 20 MiB of chunks after the join, more than the socket buffers hold.
    let chunk = module(777)
        .packet_id(
            Phase::Play,
            Direction::Clientbound,
            PacketKind::LevelChunkWithLight,
        )
        .unwrap();
    let mut noise = vec![0u8; 32 * 1024];
    aws_lc_rs::rand::fill(&mut noise).unwrap();
    let (backend, log) = fake_backend(BackendOpts {
        play: vec![(chunk, noise); 640],
        ..BackendOpts::default()
    })
    .await;
    let (proxy, addr) = start_proxy(&config(backend, "")).await;
    let mut c = login_to_play(addr, "SlowReader").await;
    // 4 s without reading, sending 200 packets a second (the limit is 500).
    for _ in 0..40 {
        for _ in 0..20 {
            c.send(&ClientTickEnd).await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let mut chunks = 0;
    while chunks < 640 {
        match c.recv_within(Duration::from_secs(10)).await {
            Ok((Some(PacketKind::LevelChunkWithLight), _)) => chunks += 1,
            Ok((Some(PacketKind::Disconnect), f)) => {
                let d: pumbo_protocol::packets::common::Disconnect = c.decode(&f).unwrap();
                let why = pumbo_text::Component::from_nbt(&d.reason).unwrap();
                panic!("kicked after {chunks} chunks: {}", why.plain_text());
            }
            Ok(_) => {}
            Err(e) => panic!("after {chunks} chunks: {e}"),
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let got = log.lock().unwrap().tick_ends;
        if got == 800 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{got} of 800 reached the backend"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        proxy
            .metrics
            .kicked_packet_rate
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}
