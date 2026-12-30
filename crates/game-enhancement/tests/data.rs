use neo_game_enhancement::*;
use serde_json::{from_value, json, to_value, Value};
use std::collections::BTreeSet;

fn setting(id: &str, value: Value) -> Result<Options, Vec<FieldError>> {
    let draft = from_value(json!({"mods":{(id):value}})).unwrap();
    Options::default().merge_draft(&draft)
}

fn action_result(value: Value) -> Result<Vec<Action>, Vec<FieldError>> {
    let request = from_value(json!({"generation":1,"confirmed":true,"actions":[value]})).unwrap();
    ActiveOptions::default().apply(request)
}

#[test]
fn every_mod_has_one_ui_entry_and_matches_its_wire_model() {
    let mods = load_mods().unwrap();
    let expected: BTreeSet<_> = "M02 M04 M05 M06 M07 M08 M09 M10 M11 M12 M13 M14 M15 M16 M17 M18 M19 M20 M21 M22 M23 M24 M25 A07 A11 A12 A17 A18 A19 A20 A21 A24 A25 A29 A30 A31"
        .split_whitespace().map(str::to_owned).collect();
    assert_eq!(mods.len(), 36);
    assert_eq!(
        mods.iter()
            .map(|item| format!("{:?}", item.id))
            .collect::<BTreeSet<_>>(),
        expected
    );

    let defaults = to_value(ModsOptions::default()).unwrap();
    let mut action_count = 0;
    for item in mods {
        let id = format!("{:?}", item.id);
        assert_eq!(to_value(item.id).unwrap(), id);
        match item.control {
            ModControl::Switch { default } => {
                assert!(!default);
                assert_eq!(defaults[&id], false);
                let changed = setting(&id, json!(true)).unwrap();
                assert_eq!(to_value(changed.mods).unwrap()[&id], true);
            }
            ModControl::Number {
                min,
                max,
                default,
                presets,
                ..
            } => {
                assert_eq!(defaults[&id], json!({"enabled":false,"value":default}));
                if item.id == ModId::M02 {
                    assert_eq!(presets, [100, 200, 300, 500, 1000, 2000]);
                }
                for value in [min - 1, min, default, max, max + 1] {
                    let result = setting(&id, json!({"enabled":true,"value":value}));
                    assert_eq!(
                        result.is_ok(),
                        (min..=max).contains(&value),
                        "{id}: {value}"
                    );
                }
            }
            ModControl::Select { default, choices } => {
                assert_eq!(defaults[&id], default);
                for choice in choices {
                    let result = setting(&id, json!(choice.value));
                    assert_eq!(result.is_ok(), choice.supported, "{id}: {}", choice.value);
                }
            }
            ModControl::Action { target, params } => {
                action_count += 1;
                assert!(defaults.get(&id).is_none());
                let mut payload = json!({"id": item.id});
                if let Some(target) = target {
                    payload["target"] = match target {
                        TargetKind::Ally => json!({"ally":0}),
                        TargetKind::AllyOrTeam => json!("team"),
                        TargetKind::Any => json!({"enemy":1}),
                    };
                }
                for param in &params {
                    payload[&param.key] = match &param.input {
                        ParameterInput::Number { default, .. } => json!(default),
                        ParameterInput::Text {
                            allow_empty: true,
                            default,
                        } => json!(default),
                        ParameterInput::Text {
                            allow_empty: false, ..
                        } => json!("测试"),
                    };
                }
                let actions = action_result(payload.clone()).unwrap();
                assert_eq!(actions[0].receipt_id(), item.id);
                assert_eq!(to_value(&actions[0]).unwrap(), payload);
                for param in params {
                    if let ParameterInput::Number { min, max, .. } = param.input {
                        for value in [min - 1, min, max, max + 1] {
                            let mut changed = payload.clone();
                            changed[&param.key] = json!(value);
                            assert_eq!(
                                action_result(changed).is_ok(),
                                (min..=max).contains(&value),
                                "{id}.{}: {value}",
                                param.key
                            );
                        }
                    }
                }
            }
        }
    }
    assert_eq!(action_count, 16);
}

#[test]
fn incomplete_duplicate_and_invalid_descriptors_are_rejected() {
    let mods = load_mods().unwrap();
    assert!(validate_mods(&mods[1..]).is_err());
    let mut duplicate = mods.clone();
    duplicate.push(mods[0].clone());
    assert!(validate_mods(&duplicate).is_err());

    for (id, field, invalid) in [
        ("M02", "min", json!(2001)),
        ("M02", "default", json!(0)),
        ("M02", "presets", json!([2001])),
        ("M06", "choices", json!([])),
        ("A24", "params", json!([])),
        ("A17", "target", json!("any")),
        ("A31", "key", json!("speed")),
        ("M07", "title", json!(" ")),
        ("M07", "default", json!(true)),
    ] {
        let mut rows = to_value(&mods).unwrap();
        let row = rows
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| r["id"] == id)
            .unwrap();
        row[field] = invalid;
        let changed: Vec<ModDescriptor> = from_value(rows).unwrap();
        assert!(validate_mods(&changed).is_err(), "{id}.{field}");
    }
}

#[test]
fn security_schema_accepts_only_contract_ids_and_statuses() {
    let embedded = load_security().unwrap();
    assert_eq!(
        to_value(&embedded).unwrap(),
        serde_json::from_str::<Value>(include_str!("../data/security.json")).unwrap()
    );
    let empty: SecurityData = from_value(json!({"domains":[],"rows":[]})).unwrap();
    assert!(empty.domains.is_empty() && empty.rows.is_empty());
    let mut data = json!({
        "domains":[{"id":"X02-in","title":"标题","description":"说明"}],
        "rows":[{"mod_id":"M02","mod_title":"全局变速","fields":[],"sanitize":"","status":"na","evidence":""}]
    });
    for status in ["covered", "partial", "uncovered", "na"] {
        data["rows"][0]["status"] = json!(status);
        let parsed: SecurityData = from_value(data.clone()).unwrap();
        assert_eq!(to_value(parsed).unwrap(), data);
    }
    data["rows"][0]["status"] = json!("unknown");
    assert!(from_value::<SecurityData>(data.clone()).is_err());
    data["rows"][0]["status"] = json!("na");
    data["rows"][0]["mod_id"] = json!("M01");
    assert!(from_value::<SecurityData>(data.clone()).is_err());
    data["rows"][0]["mod_id"] = json!("M02");
    data["domains"][0]["id"] = json!("X02-unknown");
    assert!(from_value::<SecurityData>(data).is_err());
}
