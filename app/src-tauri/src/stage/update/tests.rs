use super::*;
use std::fs;

#[test]
fn marker_and_final_gate() {
    let stage = super::super::tests::playing_stage();
    fs::create_dir_all(&stage.dir).unwrap();
    let marker = stage.dir.join("updated-version");
    fs::write(&marker, "2.0.0").unwrap();
    assert_eq!(consume(&marker, "1.0.0"), Launch::Unfinished);
    assert_eq!(fs::read_to_string(&marker).unwrap(), "2.0.0");
    assert_eq!(consume(&marker, "1.0.0"), Launch::Unfinished);
    assert_eq!(consume(&marker, "2.0.0"), Launch::Updated);
    assert!(!marker.exists());
    assert_eq!(consume(&marker, "2.0.0"), Launch::Normal);
    fs::write(&marker, "3").unwrap();
    fs::File::options()
        .write(true)
        .open(&marker)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(601))
        .unwrap();
    assert_eq!(consume(&marker, "2"), Launch::Normal);
    assert!(!marker.exists());
    stage.finish_update(0, "2", Some(vec![]), |_| panic!("playing"));
    {
        let mut s = stage.inner.lock().unwrap();
        s.view.screen = "ended";
        s.view.ended_at = 1;
    }
    stage.finish_update(0, "2", Some(vec![]), |_| panic!("pending"));
    stage.inner.lock().unwrap().view.restored = true;
    let mut called = false;
    stage.finish_update(0, "2", Some(vec![]), |_| {
        assert_eq!(fs::read_to_string(&marker).unwrap(), "2");
        assert!(stage.inner.lock().unwrap().delivery.installing);
        assert!(!stage.start());
        called = true;
        false
    });
    assert!(called && !marker.exists());
    assert!(!stage.inner.lock().unwrap().delivery.installing);
    stage.inner.lock().unwrap().cancel_update();
    stage.finish_update(0, "2", Some(vec![]), |_| panic!("cancelled"));
    fs::remove_dir_all(&stage.dir).unwrap();
}

#[cfg(feature = "update-fixture")]
#[tokio::test]
async fn missing_manifest_keeps_finish_clear() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::{Ipv4Addr, TcpListener},
    };
    use tauri::test::{mock_builder, mock_context, noop_assets};
    let stage = super::super::tests::playing_stage();
    {
        let mut s = stage.inner.lock().unwrap();
        s.view.screen = "ended";
        s.view.restored = true;
        s.view.ended_at = 1;
    }
    let mut ctx = mock_context(noop_assets());
    ctx.config_mut().identifier = "test.huebeat.missing".into();
    ctx.config_mut().plugins.0.insert("updater".into(), serde_json::json!({"pubkey":KEY.trim(),"dangerousInsecureTransportProtocol":true,"requireSignedVersion":true}));
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(ctx)
        .unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/latest.json", listener.local_addr().unwrap());
    let client = app
        .updater_builder()
        .no_proxy()
        .endpoints(vec![url.parse().unwrap()])
        .unwrap()
        .build()
        .unwrap();
    let (sent, received) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(&socket).lines();
        assert!(lines
            .next()
            .unwrap()
            .unwrap()
            .starts_with("GET /latest.json "));
        for line in lines {
            if line.unwrap().is_empty() {
                break;
            }
        }
        socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
        sent.send(()).unwrap();
    });
    stage.check_with(move || Some(client));
    time::timeout(Duration::from_secs(6), async {
        received.await.unwrap();
        while !stage
            .inner
            .lock()
            .unwrap()
            .delivery
            .job
            .as_ref()
            .unwrap()
            .is_finished()
        {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let s = stage.inner.lock().unwrap();
    assert!(s.idle_end() && s.view.offer.is_none() && s.delivery.request.is_none());
}

// Point HUEBEAT_TEST_SIGNATURE at the directory containing the public
// key and signature for the literal bytes "fixture". Never execute them.
#[cfg(feature = "update-fixture")]
#[tokio::test]
#[ignore]
async fn local_release() {
    use std::{
        io::{Read, Write},
        net::{Ipv4Addr, TcpListener},
    };
    use tauri::test::{mock_builder, mock_context, noop_assets};
    let dir = PathBuf::from(std::env::var_os("HUEBEAT_TEST_SIGNATURE").unwrap());
    let key = fs::read_to_string(dir.join("fixture.pub")).unwrap();
    let sig = fs::read_to_string(dir.join("fixture.sig")).unwrap();
    let mut ctx = mock_context(noop_assets());
    ctx.config_mut().identifier = "test.huebeat.update".into();
    ctx.config_mut().plugins.0.insert(
        "updater".into(),
        serde_json::json!({"pubkey":key,"dangerousInsecureTransportProtocol":true,"requireSignedVersion":true}),
    );
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(ctx)
        .unwrap();
    let current = app.package_info().version.to_string();
    for case in [
        "none", "old", "same", "broken", "offline", "slow", "new", "bad", "cut", "large", "stall",
        "start",
    ] {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let client = app
            .updater_builder()
            .no_proxy()
            .endpoints(vec![url.parse().unwrap()])
            .unwrap()
            .build()
            .unwrap();
        if case == "none" {
            let stage = super::super::tests::playing_stage();
            let probe = app
                .updater_builder()
                .no_proxy()
                .endpoints(vec![url.parse().unwrap()])
                .unwrap()
                .build()
                .unwrap();
            stage.check_with(move || Some(probe));
            time::sleep(Duration::from_millis(150)).await;
            listener.set_nonblocking(true).unwrap();
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            listener.set_nonblocking(false).unwrap();
            println!("playing: 0 requests");
        }
        let version = match case {
            "same" => &current,
            "old" => "0.0.0",
            _ => "999.0.0",
        };
        let json=serde_json::json!({"version":version,"url":format!("{url}/fixture-setup.exe"),"signature":sig}).to_string();
        if case == "offline" {
            drop(listener)
        } else {
            std::thread::spawn(move || {
                for index in 0..=1 {
                    let (mut sock, _) = listener.accept().unwrap();
                    let mut buf = [0; 4096];
                    sock.read_exact(&mut buf[..4]).unwrap();
                    let _ = sock.read(&mut buf);
                    let body = match (index, case) {
                        (_, "none") => {
                            write!(sock, "HTTP/1.1 204 No Content\r\n\r\n").unwrap();
                            break;
                        }
                        (_, "broken") => "{",
                        (_, "slow") => {
                            std::thread::sleep(Duration::from_secs(6));
                            break;
                        }
                        (0, _) => &json,
                        (_, "bad") => "changed",
                        (_, "cut" | "stall" | "start") => "f",
                        _ => "fixture",
                    };
                    let size = if index == 1 && case == "large" {
                        300_000_001
                    } else if index == 1 {
                        7
                    } else {
                        body.len()
                    };
                    write!(sock,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {size}\r\n\r\n{body}").unwrap();
                    if index == 1 && matches!(case, "stall" | "start") {
                        std::thread::sleep(Duration::from_secs(31));
                    }
                    if matches!(case, "broken" | "old" | "same") {
                        break;
                    }
                }
            });
        }
        let result = time::timeout(Duration::from_secs(5), client.check()).await;
        match case {
            "slow" => assert!(result.is_err()),
            "offline" | "broken" => assert!(result.unwrap().is_err()),
            "old" | "same" | "none" => assert!(result.unwrap().unwrap().is_none()),
            _ => {
                let u = result.unwrap().unwrap().unwrap();
                if case == "start" {
                    let stage = super::super::tests::playing_stage();
                    {
                        let mut s = stage.inner.lock().unwrap();
                        s.view.screen = "ended";
                        s.view.restored = true;
                        s.view.ended_at = 1;
                        s.prefs.input = Input::Synthetic {
                            fixture: "test".into(),
                        };
                        s.prefs.target = Some(Target::Hue {
                            bridge_id: "fixture".into(),
                            area_id: "test".into(),
                        });
                        s.prefs.setup.audio = true;
                        s.prefs.setup.lamps = true;
                        s.prefs.setup.checked = true;
                        s.prefs.confirmed = true;
                        s.delivery.request = Some(u);
                        s.view.offer = Some(Offer {
                            version: "test".into(),
                            notes: String::new(),
                            phase: "ready",
                            received: 0,
                            total: None,
                        });
                    }
                    stage.download_update();
                    time::timeout(Duration::from_secs(3), async {
                        while stage.view().offer.unwrap().received == 0 {
                            time::sleep(Duration::from_millis(10)).await
                        }
                    })
                    .await
                    .unwrap();
                    assert!(stage.start());
                    assert!(stage.view().offer.is_none());
                    stage.stop().await;
                } else {
                    let data = fetch(&u, |_, _| {}).await;
                    assert_eq!(data.is_some(), case == "new");
                }
            }
        }
        println!("passed {case}");
    }
}
