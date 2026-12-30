use neo_game_enhancement::*;
use serde_json::{from_str, from_value, json, to_value, Value};

fn feedback() -> Feedback {
    Feedback {
        receipts: [
            (FeatureId::Display(DisplayId::M01), Receipt::default()),
            (
                FeatureId::Mod(ModId::A21),
                Receipt {
                    error: Some("target_missing".into()),
                    message: Some("第一行\r\n第二行".into()),
                    hits: 42,
                    value: Some(json!({"indices":[1, 2]})),
                },
            ),
            (
                FeatureId::Security(SecurityId::X02Rpg),
                Receipt {
                    hits: u64::MAX,
                    ..Receipt::default()
                },
            ),
        ]
        .into(),
        targets: TargetInfo {
            selected: Some(UnitTarget::Enemy(1)),
            allies: 5,
            enemies: 2,
        },
        security: SecurityReadback {
            counts: Some([1, 2, 3, 4]),
            window_ms: Some(15),
            jitter_ms: Some(3),
        },
    }
}

#[test]
fn feedback_uses_feature_ids_as_receipt_keys() {
    let value = to_value(feedback()).unwrap();
    assert_eq!(
        value["receipts"]["M01"],
        json!({"error":null,"hits":0,"value":null,"message":null})
    );
    assert_eq!(value["receipts"]["A21"]["value"]["indices"], json!([1, 2]));
    assert_eq!(value["receipts"]["X02-rpg"]["hits"], u64::MAX);
    assert_eq!(value["targets"]["selected"], json!({"enemy":1}));
    assert_eq!(from_value::<Feedback>(value).unwrap(), feedback());
    for id in DisplayId::ALL
        .iter()
        .copied()
        .map(FeatureId::Display)
        .chain(ModId::ALL.iter().copied().map(FeatureId::Mod))
        .chain(SecurityId::ALL.iter().copied().map(FeatureId::Security))
    {
        assert_eq!(from_value::<FeatureId>(to_value(id).unwrap()).unwrap(), id);
    }
    assert!(from_value::<FeatureId>(json!("unknown")).is_err());
}

#[test]
fn every_message_round_trips_in_a_single_versioned_line() {
    let snapshot = Snapshot {
        state: SessionState::Running,
        active: ActiveOptions::default(),
        feedback: feedback(),
    };
    let apply = from_value(json!({
        "generation":7, "confirmed":true,
        "draft":{"display":{"E04":null},"mods":{"A11":1},"security":{"X02-battle":true}},
        "actions":[{"id":"M10","target":"team","value":30}]
    }))
    .unwrap();
    for msg in [
        Message::Hello,
        Message::Welcome {
            state: SessionState::Starting,
        },
        Message::Subscribe,
        Message::Heartbeat { sequence: 9 },
        Message::Snapshot(snapshot),
        Message::Apply(apply),
        Message::Applied { generation: 7 },
        Message::Rejected {
            generation: 8,
            errors: vec![FieldError {
                field: "mods.M06".into(),
                message: "暂不支持护甲层".into(),
            }],
        },
        Message::Pause { paused: true },
        Message::Pause { paused: false },
        Message::Stop,
        Message::EmergencyStop,
    ] {
        let line = msg.to_line().unwrap();
        let body = line.strip_suffix('\n').unwrap();
        assert!(!body.contains(['\n', '\r']));
        let frame = from_str::<Value>(body).unwrap();
        assert_eq!(frame["version"], 1);
        assert!(frame["message"]["type"].is_string());
        assert_eq!(Message::from_line(&line).unwrap(), msg);
        assert_eq!(Message::from_line(body).unwrap(), msg);
        assert_eq!(Message::from_line(&format!("{body}\r\n")).unwrap(), msg);
    }
}

#[test]
fn invalid_and_multiline_frames_are_rejected() {
    let hello = Message::Hello.to_line().unwrap();
    assert_eq!(
        from_str::<Value>(&hello).unwrap(),
        json!({"version":1,"message":{"type":"hello"}})
    );
    for line in [
        r#"{"version":2,"message":{"type":"stop"}}"#,
        r#"{"message":{"type":"stop"}}"#,
        r#"{"version":1,"message":{"type":"unknown"}}"#,
        r#"{"version":1,"message":{"type":"apply","payload":{"confirmed":true}}}"#,
        "",
        &format!("{hello}{hello}"),
        &format!("{hello}\n"),
        &hello.replace(',', ",\n"),
    ] {
        assert!(Message::from_line(line).is_err(), "{line}");
    }
}
