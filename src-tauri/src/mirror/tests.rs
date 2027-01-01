use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
};

fn fixture(client: &mut Client, steps: Vec<(&'static str, Value)>) -> thread::JoinHandle<()> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    client.api.mock(listener.local_addr().unwrap());
    thread::spawn(move || {
        for (request, body) in steps {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut read = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            read.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), format!("{request} HTTP/1.1"));
            let mut headers = String::new();
            let mut len = 0;
            loop {
                line.clear();
                if read.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                let l = line.to_ascii_lowercase();
                if let Some(v) = l.strip_prefix("content-length: ") {
                    len = v.trim().parse().unwrap();
                }
                headers.push_str(&l);
            }
            let mut payload = vec![0; len];
            read.read_exact(&mut payload).unwrap();
            if request == "GET /me" {
                assert!(headers.contains("authorization: bearer test-access"));
            }
            if request == "POST /auth/refresh" {
                assert_eq!(
                    serde_json::from_slice::<Value>(&payload).unwrap()["refresh_token"],
                    "old-refresh"
                );
            }
            if matches!(request, "POST /me/delete" | "POST /me/game-session/renew") {
                assert!(headers.contains("x-session-proof: test-proof"));
            }
            if request == "POST /auth/game/complete" {
                let body = serde_json::from_slice::<Value>(&payload).unwrap();
                assert_eq!(body["operation"], "private-handle");
                assert_eq!(body["refresh_token"], "test-refresh");
                assert!(matches!(
                    body["provider"].as_str(),
                    Some("google" | "apple")
                ));
                assert!(!headers.contains("authorization: bearer test-access"));
            }
            let status = if body.get("error").is_some() {
                "409 Conflict"
            } else {
                "200 OK"
            };
            let data = body.to_string();
            write!(stream,"HTTP/1.1 {status}\r\nX-Request-Id: test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();
        }
    })
}
fn caps() -> Value {
    json!({"api_contract_version":"2.6.0","min_client_version":"0.6.0","enabled_routes":["/me/game-session/invalidate"]})
}
fn pair(refresh: &str) -> Value {
    json!({"tokens":{"access_token":"test-access","refresh_token":refresh,"expires_in":3600}})
}
fn me() -> Value {
    json!({"me":{"account":{"account_name":"Example"},"game_account":{"has_binding":true,"masked_game_uid":"10***89","session_status":"ACTIVE"}}})
}

#[test]
fn restore_rotate_and_logout_do_not_expose_secrets() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = store::Store::sandbox(tmp.path().into());
    store.rotate("old-refresh")?;
    let path = tmp.path().join("secure/service.refresh_token.json");
    let entry = read(&path)?;
    assert_eq!(entry["Name"], "service.refresh_token");
    assert!(!entry.to_string().contains("old-refresh"));
    let mut c = Client::new(store)?;
    let server = fixture(
        &mut c,
        vec![
            ("GET /capabilities", caps()),
            ("POST /auth/refresh", pair("rotated")),
            ("GET /me", me()),
            ("POST /auth/logout", json!({})),
        ],
    );
    c.act(Request::Init)?;
    assert_eq!(c.phase(), "welcome");
    c.act(Request::Finish)?;
    assert_eq!(c.phase(), "session");
    assert_eq!(*c.store.refresh()?.unwrap(), "rotated");
    let public = c.state().to_string();
    assert!(public.contains("10***89"));
    assert!(!public.contains("rotated") && !public.contains("test-access"));
    c.act(Request::Logout)?;
    assert!(!path.exists());
    assert_eq!(c.phase(), "login");
    server.join().unwrap();
    Ok(())
}

#[test]
fn local_login_rejects_password_and_registration_without_game_verification() -> Result<()> {
    let removed = json!({"action":"password","account":"Example","password":"test-password"});
    assert!(serde_json::from_value::<Request>(removed).is_err());

    let tmp = tempfile::tempdir()?;
    let mut client = Client::new(store::Store::sandbox(tmp.path().into()))?;
    let error = client
        .act(Request::Register {
            account: "Example".into(),
            password: "test-password".into(),
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "请先验证游戏身份");
    assert_eq!(client.phase(), "login");
    Ok(())
}

#[test]
fn restored_session_delete_confirms_identity_and_requires_proof() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut c = Client::new(store::Store::sandbox(tmp.path().into()))?;
    let server = fixture(
        &mut c,
        vec![
            ("GET /capabilities", caps()),
            ("POST /auth/refresh", pair("r")),
            ("GET /me", me()),
            ("GET /me", me()),
            (
                "POST /auth/session-proofs",
                json!({"session_proof":{"proof":"test-proof"}}),
            ),
            ("POST /me/delete", json!({})),
        ],
    );
    c.store.rotate("old-refresh")?;
    c.act(Request::Init)?;
    assert!(c
        .act(Request::Delete {
            account: "Wrong".into(),
            confirm: true
        })
        .is_err());
    assert!(c
        .act(Request::Delete {
            account: "Example".into(),
            confirm: false
        })
        .is_err());
    c.act(Request::Delete {
        account: "Example".into(),
        confirm: true,
    })?;
    assert!(!c.signed());
    server.join().unwrap();
    Ok(())
}

#[test]
fn registration_and_pause_use_service_state() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut c = Client::new(store::Store::sandbox(tmp.path().into()))?;
    let mut paused = me();
    paused["me"]["game_account"]["automation_paused"] = json!(true);
    paused["me"]["game_account"]["session_status"] = json!("EXPIRED");
    paused["me"]["game_account"]["pause_reasons"] = json!(["CUSTODY"]);
    let server = fixture(
        &mut c,
        vec![
            ("GET /capabilities", caps()),
            ("POST /accounts/complete-binding", pair("refresh")),
            ("GET /me", me()),
            ("POST /me/game-session/invalidate", json!({})),
            ("GET /me", paused),
        ],
    );
    c.act(Request::Init)?;
    c.pending = Some((Zeroizing::new("mock-binding".into()), "1**2".into()));
    assert!(c
        .act(Request::Register {
            account: "bad space".into(),
            password: "abc".into()
        })
        .is_err());
    assert_eq!(c.phase(), "register");
    assert!(!c.state().to_string().contains("mock-binding"));
    c.act(Request::Register {
        account: "Example".into(),
        password: "12345678".into(),
    })?;
    assert!(c.pending.is_none());
    c.notify_game()?;
    assert!(c.game.recoverable());
    assert_eq!(c.custody["custody_owns_pause"], true);
    server.join().unwrap();
    Ok(())
}
#[test]
fn corrupt_entropy_is_preserved_and_incompatible_contract_is_blocked() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = store::Store::sandbox(tmp.path().into());
    store.rotate("synthetic")?;
    let file = tmp.path().join("secure/storage.entropy");
    fs::write(&file, b"broken")?;
    assert!(store.refresh().is_err());
    assert!(store.rotate("replacement").is_err());
    assert_eq!(fs::read(file)?, b"broken");
    let mut c = Client::new(store)?;
    let server = fixture(
        &mut c,
        vec![(
            "GET /capabilities",
            json!({"api_contract_version":"3.0","min_client_version":"0.1.0","enabled_routes":[]}),
        )],
    );
    assert!(c.act(Request::Init).is_err());
    assert!(!c.compatible);
    server.join().unwrap();
    Ok(())
}

#[test]
fn only_resume_owned_pauses_and_respect_backoff() {
    let mut g = Game {
        automation_paused: true,
        session_status: Some("ACTIVE".into()),
        pause_reasons: vec!["USER".into()],
        ..Game::default()
    };
    assert!(!g.can_resume(true));
    g.pause_reasons = vec!["CUSTODY".into()];
    assert!(g.can_resume(false));
    g.session_status = Some("REVOKED".into());
    assert!(!g.recoverable() && !g.can_resume(true));
    let state = json!({"last_attempt_at":store::iso(1000),"consecutive_failures":2,"last_failure":"SteamUnavailable"});
    assert_eq!(retry_at(&state), 1900);
}

#[test]
fn browser_registration_keeps_grants_out_of_webview_and_renews() -> Result<()> {
    for provider in ["google", "apple"] {
        let tmp = tempfile::tempdir()?;
        let mut client = Client::new(store::Store::sandbox(tmp.path().into()))?;
        let mut caps = caps();
        caps["game_auth_providers"] = json!(["steam", "google", "apple"]);
        let mut bound = me();
        let game = &mut bound["me"]["game_account"];
        game["auth_provider"] = json!(provider);
        game["can_auto_renew"] = json!(true);
        game["automation_paused"] = json!(true);
        game["pause_reasons"] = json!(["USER"]);
        let server = fixture(
            &mut client,
            vec![
                ("GET /capabilities", caps),
                (
                    "POST /auth/game/start",
                    json!({"operation":"private-handle","provider":provider,"expires_in":600,"interval":2}),
                ),
                (
                    "POST /auth/game/complete",
                    json!({"status":"register","binding_token":"private-registration","masked_game_uid":"10***89"}),
                ),
                ("POST /accounts/complete-binding", pair("private-service")),
                ("GET /me", bound.clone()),
                (
                    "POST /auth/session-proofs",
                    json!({"session_proof":{"proof":"test-proof"}}),
                ),
                ("POST /me/game-session/renew", json!({"status":"renewed"})),
                ("GET /me", bound),
            ],
        );
        client.act(Request::Init)?;
        client.start_browser(provider, false)?;
        let public = client.state().to_string();
        assert_eq!(client.state()["browser"]["provider"], provider);
        assert!(!public.contains("private-handle") && !public.contains("localhost"));
        assert!(client.act(Request::Steam).is_err());
        client
            .browser
            .as_ref()
            .unwrap()
            .submit_for_test("test-refresh");
        client.tick()?;
        assert_eq!(client.phase(), "register");
        assert!(!client.state().to_string().contains("private-registration"));
        client.act(Request::Register {
            account: "Example".into(),
            password: "test-password".into(),
        })?;
        assert_eq!(client.game.provider(), provider);
        client.game.session_status = Some("EXPIRED".into());
        client.act(Request::Reauth { interrupt: true })?;
        assert_eq!(client.game.status(), "ACTIVE");
        assert!(client.game.automation_paused);
        assert!(client.browser.is_none());
        assert!(!client.state().to_string().contains("private-service"));
        server.join().unwrap();
    }
    Ok(())
}

#[test]
fn renewal_revocation_requires_browser_without_losing_platform_login() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut client = Client::new(store::Store::sandbox(tmp.path().into()))?;
    let mut bound = me();
    let account = &mut bound["me"]["game_account"];
    account["session_status"] = json!("EXPIRED");
    account["auth_provider"] = json!("apple");
    account["can_auto_renew"] = json!(true);
    let mut revoked = bound.clone();
    revoked["me"]["game_account"]["can_auto_renew"] = json!(false);
    let mut capabilities = caps();
    capabilities["game_auth_providers"] = json!(["steam", "apple"]);
    let server = fixture(
        &mut client,
        vec![
            ("GET /capabilities", capabilities),
            ("POST /auth/refresh", pair("local")),
            ("GET /me", bound),
            (
                "POST /auth/session-proofs",
                json!({"session_proof":{"proof":"test-proof"}}),
            ),
            (
                "POST /me/game-session/renew",
                json!({"error":{"code":"SESSION_REQUIRED"}}),
            ),
            ("GET /me", revoked),
            (
                "POST /auth/game/start",
                json!({"operation":"operation","provider":"apple","expires_in":60,"interval":2}),
            ),
            ("POST /auth/game/cancel", json!({"status":"cancelled"})),
        ],
    );
    client.store.rotate("old-refresh")?;
    client.act(Request::Init)?;
    let error = client.act(Request::Reauth { interrupt: true }).unwrap_err();
    assert_eq!(api::code(&error), "SESSION_REQUIRED");
    assert!(client.signed() && !client.game.can_renew_now() && client.browser.is_none());
    client.act(Request::Reauth { interrupt: true })?;
    assert_eq!(client.state()["browser"]["provider"], "apple");
    client.act(Request::Cancel)?;
    assert!(client.signed() && client.browser.is_none());
    server.join().unwrap();
    Ok(())
}

#[test]
fn registration_retry_keeps_name_conflict_and_discards_disabled_channel() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut client = Client::new(store::Store::sandbox(tmp.path().into()))?;
    let server = fixture(
        &mut client,
        vec![
            ("GET /capabilities", caps()),
            (
                "POST /accounts/complete-binding",
                json!({"error":{"code":"VALIDATION_FAILED"}}),
            ),
            (
                "POST /accounts/complete-binding",
                json!({"error":{"code":"FEATURE_NOT_AVAILABLE"}}),
            ),
        ],
    );
    client.act(Request::Init)?;
    client.pending_provider = Some("google".into());
    client.pending = Some((Zeroizing::new("offline".into()), "10***89".into()));
    let submit = |name: &str| Request::Register {
        account: name.into(),
        password: "example-password".into(),
    };
    assert!(client.act(submit("Taken")).is_err());
    assert_eq!(client.phase(), "register");
    assert!(client.act(submit("Available")).is_err());
    assert_eq!(client.phase(), "login");
    assert!(client.pending_provider.is_none() && client.pending.is_none());
    server.join().unwrap();
    Ok(())
}

#[test]
fn renewal_only_applies_to_eligible_social_bindings() {
    let mut game = Game {
        has_binding: true,
        auth_provider: Some("google".into()),
        can_auto_renew: true,
        session_status: Some("EXPIRING".into()),
        ..Default::default()
    };
    assert!(game.can_renew_now());
    game.pause_reasons = vec!["ADMIN".into()];
    assert!(!game.can_renew_now());
    game.pause_reasons.clear();
    game.auth_provider = None;
    assert!(!game.can_renew_now());
    game.auth_provider = Some("apple".into());
    game.session_status = Some("REVOKED".into());
    assert!(!game.can_renew_now());
}
