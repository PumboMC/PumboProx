//! Downloads from the game: progress on a boss bar, and stopping them.

use super::*;

// ------------------------------------------------------------------ downloads

const SLOW_A: &str = "0.4.0+26.3-26.70";
const SLOW_B: &str = "0.5.0+26.3-26.80";

/// Releases `SLOW_A` and `SLOW_B` with checksums; the file comes in 2 KiB
/// pieces every `ms` milliseconds.
async fn fake_github(file: &'static [u8], ms: u64) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asset = pumbo_engines::pumpkin::pumpkin_asset(
        std::env::consts::ARCH,
        std::env::consts::OS,
        cfg!(target_env = "musl"),
    )
    .unwrap();
    let sum = pumbo_servers::versions::hex(
        aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, file).as_ref(),
    );
    let b = base.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let (base, sum) = (b.clone(), sum.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let rel = |tag: &str| {
                    format!(
                        r#"{{"tag_name":"{tag}","prerelease":false,"assets":[{{"name":"{asset}","browser_download_url":"{base}/dl/{tag}/{asset}"}},{{"name":"checksums.sha256","browser_download_url":"{base}/dl/{tag}/checksums.sha256"}}]}}"#
                    )
                };
                let body: Vec<u8> = if path.starts_with("/releases") {
                    format!("[{},{}]", rel(SLOW_A), rel(SLOW_B)).into_bytes()
                } else if path.ends_with("checksums.sha256") {
                    format!("{sum}  {asset}\n").into_bytes()
                } else {
                    file.to_vec()
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes()).await;
                if path.ends_with(asset) {
                    for piece in body.chunks(2048) {
                        if s.write_all(piece).await.is_err() {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                    }
                } else {
                    let _ = s.write_all(&body).await;
                }
            });
        }
    });
    base
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_shows_its_progress_on_a_boss_bar() {
    static FILE: [u8; 60_000] = [3; 60_000];
    let api = fake_github(&FILE, 40).await;
    let (proxy, addr, dir, _) = proxy_with("bar", "Admin", Some(&api)).await;
    let mut p = Player::join(addr, module(777), JoinOptions::new("Admin"))
        .await
        .unwrap();
    assert!(p.pump(WAIT, |p| !p.logins.is_empty()).await.unwrap());
    p.command(&format!("prox download pumpkin {SLOW_A}"))
        .await
        .unwrap();
    let ready = format!("Pumpkin {SLOW_A} ready · SHA256 OK");
    assert!(
        p.pump(WAIT, |p| p.bossbars.iter().any(|b| b == &ready))
            .await
            .unwrap(),
        "{:?}",
        p.bossbars
    );
    let first = &p.bossbars[0];
    assert!(
        first.starts_with(&format!("Downloading Pumpkin {SLOW_A} · ")) && first.contains(" MB"),
        "{first}"
    );
    assert!(common::message(&mut p, "Downloaded pumpkin").await);
    let file = dir.join("../versions/pumpkin").join(SLOW_A).join("pumpkin");
    assert_eq!(std::fs::read(file).unwrap().len(), FILE.len());
    for m in &p.messages {
        clean(m);
    }
    p.close().await;
    drop(proxy);
}

#[tokio::test(flavor = "multi_thread")]
async fn running_downloads_can_be_stopped() {
    static FILE: [u8; 400_000] = [5; 400_000];
    let api = fake_github(&FILE, 50).await;
    let (proxy, _, dir, _) = proxy_with("stopdl", "Admin", Some(&api)).await;
    let m = proxy.servers.get().unwrap().clone();
    let _cleanup = Cleanup(m.clone());
    let mut said = console(&proxy, "prox download stop");
    assert!(said[0].contains("No downloads are running"), "{said:?}");
    said.extend(console(&proxy, &format!("prox download pumpkin {SLOW_A}")));
    said.extend(console(&proxy, &format!("prox download pumpkin {SLOW_B}")));
    wait("two downloads", 10, || m.versions.downloads().len() == 2).await;
    let shown = console(&proxy, "prox download");
    assert!(
        shown
            .iter()
            .any(|l| l.contains(&format!("Downloading now: pumpkin {SLOW_A}"))),
        "{shown:?}"
    );
    let one = console(&proxy, &format!("prox download stop {SLOW_B}"));
    assert_eq!(one.len(), 1, "{one:?}");
    assert!(one[0].contains(&format!("Stopped the download of pumpkin {SLOW_B}")));
    wait("one left", 10, || m.versions.downloads().len() == 1).await;
    // Without a name: every running download.
    console(&proxy, &format!("prox download pumpkin {SLOW_B}"));
    wait("two again", 10, || m.versions.downloads().len() == 2).await;
    let all = console(&proxy, "prox download stop");
    assert_eq!(all.len(), 2, "{all:?}");
    wait("none left", 10, || m.versions.downloads().is_empty()).await;
    let versions = dir.join("../versions/pumpkin");
    assert!(!versions.join(SLOW_A).exists() && !versions.join(SLOW_B).exists());
    // Every console text of the feature is plain.
    for line in [
        "prox download",
        "prox download nope",
        "prox servers",
        "prox servers",
        "prox servers new",
        "prox servers new BAD_name",
        "prox servers start ghost",
        "prox servers logs",
        "prox servers delete x",
    ] {
        said.extend(console(&proxy, line));
    }
    said.extend(shown);
    said.extend(one);
    said.extend(all);
    for l in &said {
        clean(l);
        assert!(
            [
                "PumboProx » ",
                "Downloading now",
                "paper: coming soon",
                "Commands:"
            ]
            .iter()
            .any(|p| l.starts_with(p)),
            "{l}"
        );
    }
}
