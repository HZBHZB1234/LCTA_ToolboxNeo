use super::*;
use neo_game_enhancement::{
    ActiveOptions, FeatureId, Feedback, Message, ModId, SecurityId, SessionState, Snapshot,
};
use serde_json::json;
use std::fs;
use tokio::{
    io::{duplex, AsyncWriteExt, DuplexStream},
    sync::{mpsc, watch},
    time::timeout,
};

#[test]
fn consent_fails_closed_and_is_bound_to_one_installation() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("database/game-enhancement");
    let exe = dir.path().join("LimbusCompany.exe");
    let other = dir.path().join("another/LimbusCompany.exe");
    let mut consent = Consent::read(&db).unwrap();
    assert!(!consent.permits(Some(&exe)));
    consent.set(&db, Some(&exe)).unwrap();
    let grant = Consent::read(&db).unwrap();
    assert!(grant.permits(Some(&exe)));
    assert!(!grant.permits(Some(&other)));
    assert!(!grant.permits(None));
    fs::write(db.join("real-consent.json"), b"{").unwrap();
    let manager = Manager::new(db);
    assert!(!manager.consent.permits(Some(&exe)));
    assert_eq!(manager.errors[0].code, "storage");
}

#[tokio::test]
async fn saves_are_validated_separate_from_active_and_stop_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("database/game-enhancement");
    let mut m = Manager::new(db.clone());
    m.exe = Some(dir.path().join("LimbusCompany.exe"));
    m.env.game_dir = dir.path().display().to_string();
    let game = Some(m.env.game_dir.clone());
    let invalid = serde_json::from_value(json!({"display":{"E02":-2}})).unwrap();
    let e = m.save(invalid, Some(true), game.clone()).await.unwrap_err();
    assert_eq!(e.fields[0].field, "display.E02");
    assert!(!db.exists());
    assert!(m
        .save(OptionsDraft::default(), Some(true), Some("stale".into()))
        .await
        .is_err());
    assert!(!m.enabled());
    let draft = serde_json::from_value(json!({
        "display":{"E02":35},"mods":{"M07":true},"security":{"X02-in":true}
    }))
    .unwrap();
    m.save(draft, Some(true), game).await.unwrap();
    assert!(m.enabled());
    assert!(m.session().active.is_none());
    assert!(Preferences::read(&db).unwrap().options.mods.protect_hp);
    assert!(m.prefs.hotkey_enabled);
    m.persist(Preferences {
        hotkey_enabled: false,
        ..m.prefs
    })
    .unwrap();
    for _ in 0..2 {
        m.emergency().await;
        assert_eq!(m.session().phase, Phase::Stopped);
        assert!(!m.enabled());
        assert!(m.idle.stop_errors.is_empty());
        let saved = Preferences::read(&db).unwrap();
        assert_eq!(saved.options.display.shake_percent, 35);
        assert_eq!(saved.options.security, Default::default());
        assert_eq!(saved.options.mods, Default::default());
        assert!(!saved.hotkey_enabled);
        assert!(!Consent::read(&db).unwrap().permits(m.exe.as_deref()));
    }
}

#[tokio::test]
async fn unlicensed_game_never_creates_a_client() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Manager::new(dir.path().to_owned());
    let mut probe = Probe::default();
    let exe = dir.path().join("LimbusCompany.exe");
    probe.exe = Some(exe.clone());
    probe.game = Some(Game {
        pid: 42,
        created: 1,
        exe: exe.clone(),
    });
    for _ in 0..2 {
        m.reconcile(&probe, Environment::default()).await;
        assert_eq!(m.session().phase, Phase::WaitingConsent);
        assert!(m.client.is_none());
    }
    m.consent.set(&m.database, Some(&exe)).unwrap();
    m.reconcile(&probe, Environment::default()).await;
    assert_eq!(m.session().error.unwrap().code, "native_missing");
    assert!(m.client.is_none());
}

#[tokio::test]
async fn portable_lethe_wait_never_starts_a_client_and_can_be_cancelled() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = Manager::new(root.path().join("db"));
    let exe = root.path().join("LimbusCompany.exe");
    let mut probe = Probe::default();
    probe.exe = Some(exe.clone());
    probe.game = Some(Game {
        pid: u32::MAX,
        created: 42,
        exe: exe.clone(),
    });
    let mut env = Environment::default();
    env.native_path = Some(root.path().join("unused.dll"));
    env.readiness = Some(Ok(Readiness::Missing));
    manager.reconcile(&probe, env.clone()).await;
    assert_eq!(manager.session().phase, Phase::WaitingConsent);
    manager.consent.set(&manager.database, Some(&exe)).unwrap();
    for (state, phase) in [
        (Readiness::Missing, Phase::WaitingForLoader),
        (Readiness::Pending, Phase::WaitingForMode),
        (Readiness::Pending, Phase::WaitingForMode),
    ] {
        env.readiness = Some(Ok(state));
        manager.reconcile(&probe, env.clone()).await;
        assert_eq!(manager.session().phase, phase);
        assert!(manager.session().active.is_none());
        assert!(manager.client.is_none());
    }
    manager.revoke().await.unwrap();
    env.readiness = Some(Ok(Readiness::Ready));
    manager.reconcile(&probe, env.clone()).await;
    assert_eq!(manager.session().phase, Phase::WaitingConsent);
    assert!(manager.client.is_none());

    manager.consent.set(&manager.database, Some(&exe)).unwrap();
    env.readiness = Some(Err(Error::new("lethe_check", "test")));
    manager.reconcile(&probe, env.clone()).await;
    assert_eq!(manager.session().phase, Phase::Failed);
    assert!(manager.client.is_none());
    env.readiness = Some(Ok(Readiness::Pending));
    manager.reconcile(&probe, env.clone()).await;
    assert!(manager.session().error.is_none());
    manager.emergency().await;
    env.readiness = Some(Ok(Readiness::Ready));
    manager.reconcile(&probe, env).await;
    assert_eq!(manager.session().phase, Phase::Stopped);
    assert!(manager.session().stop_errors.is_empty());
    assert!(manager.client.is_none());
    assert!(!manager.enabled());
    assert!(!root.path().join("unused.dll").exists());
}

#[tokio::test]
async fn page_wire_keys_and_catalog_are_available_without_game() {
    let dir = tempfile::tempdir().unwrap();
    let desktop = Desktop::new(dir.path().to_owned(), false);
    let page = serde_json::to_value(desktop.0.page().await.unwrap()).unwrap();
    assert_eq!(page["realEnabled"], false);
    assert_eq!(page["session"]["phase"], "notRunning");
    assert_eq!(page["session"]["active"], json!(null));
    assert_eq!(page["saved"]["security"]["X01"]["mode"], "off");
    assert_eq!(page["hotkey"]["combination"], "Ctrl+Alt+Backspace");
    assert_eq!(
        page["enhancements"].as_array().unwrap().len(),
        DisplayId::ALL.len()
    );
    assert_eq!(page["mods"].as_array().unwrap().len(), ModId::ALL.len());
    assert!(page["security"]["domains"].is_array() && page["security"]["rows"].is_array());
    assert_eq!(
        desktop
            .0
            .execute(Operation::Pause(true))
            .await
            .err()
            .unwrap()
            .code,
        "not_ready"
    );
}

#[test]
fn attach_codes_never_masquerade_as_connected() {
    assert!(inject::AttachOutcome(0).check().is_ok());
    for code in 1..=14 {
        let e = inject::AttachOutcome(code).check().unwrap_err();
        assert_eq!(e.status, Some(code));
        if code == 6 {
            assert_eq!(e.code, "runtime_unavailable");
        }
    }
}

#[test]
fn preflight_hashes_a_file_and_distinguishes_disk_from_live_modules() {
    let root = tempfile::tempdir().unwrap();
    let game = root.path().join("game");
    fs::create_dir_all(game.join("BepInEx/plugins")).unwrap();
    fs::write(game.join("BepInEx/plugins/CommonLib.dll"), []).unwrap();
    fs::create_dir_all(game.join("BepInEx/core")).unwrap();
    fs::write(game.join(neo_portable_lethe::SHIM), []).unwrap();
    fs::write(game.join("GameAssembly.dll"), b"abc").unwrap();
    let config = crate::Config {
        game: game.display().to_string(),
        ..Default::default()
    };
    crate::storage::save(&root.path().join("config.json"), &config).unwrap();
    let mut probe = Probe::default();
    let env = probe.scan(
        root.path(),
        &root.path().join("database/game-enhancement"),
        true,
    );
    assert_eq!(
        env.game_assembly_sha256.as_deref(),
        Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    assert!(!env.game_valid);
    assert!(env.game_pid.is_none());
    let value = serde_json::to_value(&env).unwrap();
    let common = value["loaders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "CommonLib")
        .unwrap();
    assert_eq!(common["exists"], true);
    assert!(common["loaded"].is_null());
    let lethe = value["loaders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "PortableLethe")
        .unwrap();
    assert_eq!(lethe["exists"], true);
    assert!(lethe["loaded"].is_null());
    assert!(value.get("readiness").is_none());
    assert!(!root.path().join("database/game-enhancement").exists());
}

#[tokio::test]
async fn stop_invalidates_an_inflight_grant_and_queued_edits() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = Manager::new(root.path().to_owned());
    let started = manager.revocation;
    manager.env.game_dir = "current".into();
    manager.check_edit(Some(started), Some("current")).unwrap();
    assert!(manager.check_edit(Some(started), Some("other")).is_err());
    manager.emergency().await;
    assert_eq!(
        manager
            .check_edit(Some(started), Some("current"))
            .unwrap_err()
            .code,
        "edits_cancelled"
    );
    manager
        .check_edit(Some(manager.revocation), Some("current"))
        .unwrap();
    assert_eq!(
        manager.check_grant(started).unwrap_err().code,
        "grant_cancelled"
    );
    manager.check_grant(manager.revocation).unwrap();
}

#[tokio::test]
async fn stalled_stop_expires_without_claiming_a_restore() {
    let (host, _remote) = duplex(128);
    let (view, status) = watch::channel(Session::default());
    let stopped = timeout(
        Duration::from_secs(2),
        pipe::Peer::new(host).shutdown(false, &view),
    )
    .await
    .unwrap();
    assert_eq!(stopped.unwrap_err().code, "pipe_timeout");
    assert!(!status.borrow().restore_received);
}

#[tokio::test]
async fn frames_are_bounded_and_versioned() {
    for (bytes, code) in [
        (vec![b'x'; 65537], "pipe_protocol"),
        (
            b"{\"version\":99,\"message\":{\"type\":\"hello\"}}\n".to_vec(),
            "pipe_protocol",
        ),
        (b"incomplete".to_vec(), "pipe_closed"),
    ] {
        let (mut writer, reader) = duplex(70000);
        writer.write_all(&bytes).await.unwrap();
        drop(writer);
        assert_eq!(pipe::Peer::new(reader).read().await.unwrap_err().code, code);
    }
}

fn running() -> Snapshot {
    Snapshot {
        state: SessionState::Running,
        active: ActiveOptions::default(),
        feedback: Feedback::default(),
    }
}

async fn next(peer: &mut pipe::Peer<DuplexStream>) -> Message {
    loop {
        let frame = timeout(Duration::from_secs(2), peer.read())
            .await
            .unwrap()
            .unwrap();
        if matches!(frame, Message::Heartbeat { .. }) {
            peer.send(frame).await.unwrap();
        } else {
            return frame;
        }
    }
}

#[tokio::test]
async fn subscription_apply_pause_clear_and_disconnect() {
    let (host, remote) = duplex(4096);
    let mut server = pipe::Peer::new(remote);
    let (tx, rx) = mpsc::channel(1);
    let (view, status) = watch::channel(Session::default());
    let worker = tokio::spawn(async move { pipe::Peer::new(host).drive(&view, rx).await });
    assert_eq!(next(&mut server).await, Message::Hello);
    server
        .send(Message::Welcome {
            state: SessionState::Running,
        })
        .await
        .unwrap();
    assert_eq!(next(&mut server).await, Message::Subscribe);
    let mut snap = running();
    server.send(Message::Snapshot(snap.clone())).await.unwrap();
    let first = server.read().await.unwrap();
    assert!(matches!(first, Message::Heartbeat { sequence: 1 }));
    server.send(first).await.unwrap();

    let mut req: ApplyRequest = serde_json::from_value(json!({
        "generation":1,"draft":{"mods":{"M07":true},"security":{"X02-in":true}}
    }))
    .unwrap();
    let refused = session::execute(tx.clone(), Operation::Apply(req.clone()))
        .await
        .unwrap_err();
    assert_eq!(refused.fields[0].field, "confirmed");
    req.confirmed = true;
    let applied = tokio::spawn(session::execute(tx.clone(), Operation::Apply(req.clone())));
    assert_eq!(next(&mut server).await, Message::Apply(req.clone()));
    server.send(Message::Snapshot(snap.clone())).await.unwrap();
    server
        .send(Message::Applied { generation: 1 })
        .await
        .unwrap();
    assert_eq!(next(&mut server).await, Message::Subscribe);
    assert_eq!(status.borrow().active.unwrap().generation, 0);
    snap.active.apply(req).unwrap();
    server.send(Message::Snapshot(snap.clone())).await.unwrap();
    applied.await.unwrap().unwrap();
    assert_eq!(status.borrow().active.unwrap(), snap.active);

    for paused in [true, false] {
        let reply = tokio::spawn(session::execute(tx.clone(), Operation::Pause(paused)));
        assert_eq!(next(&mut server).await, Message::Pause { paused });
        snap.state = if paused {
            SessionState::Paused
        } else {
            SessionState::Running
        };
        server.send(Message::Snapshot(snap.clone())).await.unwrap();
        reply.await.unwrap().unwrap();
        assert_eq!(status.borrow().paused(), paused);
        if paused {
            assert_eq!(
                session::execute(tx.clone(), Operation::Clear)
                    .await
                    .unwrap_err()
                    .code,
                "not_ready"
            );
        }
    }
    let cleared = tokio::spawn(session::execute(tx.clone(), Operation::Clear));
    let Message::Apply(clear) = next(&mut server).await else {
        panic!("expected a security draft")
    };
    assert_eq!(clear.generation, 2);
    assert!(clear.confirmed && clear.actions.is_empty());
    snap.active.apply(clear).unwrap();
    assert!(snap.active.options.mods.protect_hp);
    assert_eq!(snap.active.options.security, Default::default());
    snap.feedback.security.counts = Some([2; 4]);
    snap.feedback
        .receipts
        .insert(FeatureId::Security(SecurityId::X02In), Default::default());
    snap.feedback
        .receipts
        .insert(FeatureId::Mod(ModId::M07), Default::default());
    server
        .send(Message::Applied { generation: 2 })
        .await
        .unwrap();
    assert_eq!(next(&mut server).await, Message::Subscribe);
    server.send(Message::Snapshot(snap)).await.unwrap();
    cleared.await.unwrap().unwrap();
    assert!(status.borrow().feedback.security.counts.is_none());
    assert_eq!(status.borrow().feedback.receipts.len(), 1);
    drop(server);
    assert_eq!(worker.await.unwrap().unwrap_err().code, "pipe_closed");
}

#[tokio::test]
async fn emergency_waits_for_terminal_receipt_and_reports_failed_restore() {
    for failed in [true, false] {
        let (host, remote) = duplex(4096);
        let mut server = pipe::Peer::new(remote);
        let (view, status) = watch::channel(Session::default());
        let worker = tokio::spawn(async move { pipe::Peer::new(host).shutdown(true, &view).await });
        assert_eq!(next(&mut server).await, Message::EmergencyStop);
        server.send(Message::Snapshot(running())).await.unwrap();
        let mut snap = running();
        snap.state = if failed {
            SessionState::Failed
        } else {
            SessionState::Stopped
        };
        snap.feedback.targets.allies = 4;
        server.send(Message::Snapshot(snap)).await.unwrap();
        assert_eq!(worker.await.unwrap().is_err(), failed);
        assert_eq!(status.borrow().feedback.targets.allies, 4);
        assert!(status.borrow().active.is_none());
    }
}
