use neo_game_enhancement::*;
use serde_json::{from_value, json, to_value, Value};

fn request(value: Value) -> ApplyRequest {
    from_value(value).unwrap()
}

#[test]
fn defaults_are_inactive_and_only_contain_contract_ids() {
    let options = Options::default();
    assert!(validate(&options).is_empty());
    assert_eq!(
        to_value(options.display).unwrap(),
        json!({
            "E01":false, "E02":100, "E03":false, "E04":null,
            "E07":{"hud":false,"status":false,"clash":false,"total_damage":false,"presentation_frame":false},
            "E08":false, "M01":false
        })
    );
    assert_eq!(SKILL_ZOOM_ON_PERCENT, 60);
    assert_eq!(
        to_value(options.security).unwrap(),
        json!({
            "X01":{"mode":"off"}, "X02-in":false, "X02-battle":false,
            "X02-settle":false, "X02-stage":false, "X02-rpg":false, "X02-other":false
        })
    );
    assert_eq!(options.mods.speed, NumberOption::disabled(100));
    assert_eq!(options.mods.coin_face, CoinFace::Off);
    assert_eq!(options.mods.damage_layer, DamageLayer::Auto);
    let data = to_value(options).unwrap();
    assert_eq!(data["mods"].as_object().unwrap().len(), 20);
    assert_eq!(from_value::<Options>(data.clone()).unwrap(), options);
    assert_eq!(to_value(OptionsDraft::from(options)).unwrap(), data);
    assert!(data.get("confirmed").is_none());
    assert!(data.get("actions").is_none());
}

#[test]
fn display_ranges_are_inclusive_and_zero_is_not_disabled() {
    for (id, max) in [("E02", 100), ("E04", 150)] {
        for value in [-1, 0, max, max + 1] {
            let draft = from_value(json!({"display":{(id):value}})).unwrap();
            let result = Options::default().merge_draft(&draft);
            if (0..=max).contains(&value) {
                assert_eq!(to_value(result.unwrap().display).unwrap()[id], value);
            } else {
                assert_eq!(result.unwrap_err()[0].field, format!("display.{id}"));
            }
        }
    }
}

#[test]
fn sparse_save_preserves_absent_features_and_null_turns_zoom_off() {
    let mut active = ActiveOptions::default();
    let draft = from_value(json!({
        "display":{"E01":true,"E04":60}, "mods":{"M07":true},
        "security":{"X01":{"mode":"manual","counts":[1,2,3,4],"window_ms":100,"jitter_ms":5}}
    }))
    .unwrap();
    let saved = active.options.merge_draft(&draft).unwrap();
    assert_eq!(active, ActiveOptions::default());
    assert_eq!(
        saved.display.skill_zoom_percent,
        Some(SKILL_ZOOM_ON_PERCENT)
    );
    let change = from_value(json!({"display":{"E02":0}, "security":{"X02-other":true}})).unwrap();
    let updated = saved.merge_draft(&change).unwrap();
    assert_eq!(updated.display.skill_zoom_percent, Some(60));
    assert!(
        updated.display.precise_win_rate && updated.mods.protect_hp && updated.security.x02_other
    );
    assert_eq!(updated.security.x01, saved.security.x01);

    active
        .apply(ApplyRequest {
            generation: 1,
            confirmed: true,
            draft: updated.into(),
            actions: vec![],
        })
        .unwrap();
    let reset = request(json!({"generation":2,"draft":{"display":{"E04":null}}}));
    assert_eq!(to_value(reset.draft.display).unwrap(), json!({"E04":null}));
    active.apply(reset).unwrap();
    assert_eq!(active.options.display.skill_zoom_percent, None);
    assert_eq!(active.options.mods, updated.mods);
    assert_eq!(active.options.security, updated.security);
}

#[test]
fn changes_and_actions_share_per_apply_confirmation_and_reject_replays() {
    let mut active = ActiveOptions::default();
    for change in [
        json!({"draft":{"mods":{"A11":2}}}),
        json!({"draft":{"security":{"X01":{"mode":"auto"}}}}),
        json!({"draft":{"security":{"X02-in":true}}}),
        json!({"actions":[{"id":"A31"}]}),
    ] {
        let mut change = change;
        change["generation"] = json!(active.generation + 1);
        let before = active;
        let errors = active.apply(request(change.clone())).unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].field, "confirmed");
        assert_eq!(active, before);

        change["confirmed"] = json!(true);
        let apply = request(change);
        assert_eq!(active.apply(apply.clone()).unwrap(), apply.actions);
        let after = active;
        assert_eq!(active.apply(apply).unwrap_err()[0].field, "generation");
        assert_eq!(active, after);
    }
    assert_eq!(active.options.mods.coin_face, CoinFace::Tails);
    assert_eq!(active.options.security.x01, X01Mode::Auto);
    assert!(active.options.security.x02_in);
    assert_eq!(
        active.apply(request(json!({"generation":1}))).unwrap_err()[0].field,
        "generation"
    );
    assert!(active
        .apply(request(json!({"generation":5})))
        .unwrap()
        .is_empty());
}

#[test]
fn failed_batch_reports_every_field_and_commits_nothing() {
    let mut active = ActiveOptions::default();
    let invalid = request(json!({
        "generation":1,
        "draft":{
            "display":{"E01":true,"E02":101,"E04":-1},
            "mods":{"M02":{"enabled":false,"value":49},"M06":2},
            "security":{"X02-stage":true}
        },
        "actions":[{"id":"M08"},{"id":"A24","target":{"ally":1},"name":"  ","stacks":1000,"turns":-1,"rounds":100}]
    }));
    let errors = active.apply(invalid).unwrap_err();
    assert_eq!(active, ActiveOptions::default());
    assert_eq!(errors.len(), 9);
    for field in [
        "display.E02",
        "display.E04",
        "mods.M02.value",
        "mods.M06",
        "actions[1].name",
        "actions[1].stacks",
        "actions[1].turns",
        "actions[1].rounds",
        "confirmed",
    ] {
        assert!(
            errors
                .iter()
                .any(|e| e.field == field && !e.message.is_empty()),
            "{field}"
        );
    }
    assert!(errors
        .iter()
        .any(|e| e.field == "mods.M06" && e.message.contains("护甲层")));
}

#[test]
fn invalid_enum_values_and_malformed_drafts_are_rejected() {
    for value in [
        json!({"mods":{"M06":3}}),
        json!({"mods":{"A11":-1}}),
        json!({"mods":{"A11":"heads"}}),
        json!({"mods":{"M08":true}}),
        json!({"display":{"E01":null}}),
        json!({"display":{"E04":1.5}}),
        json!({"security":{"X01":{"mode":"invalid"}}}),
        json!({"security":{"X01":{"mode":"manual","counts":[0,0,0],"window_ms":1,"jitter_ms":0}}}),
        json!({"security":{"X01":{"mode":"manual"}}}),
        json!({"security":{"confirmed":true}}),
        json!({"security":{"X02-unknown":true}}),
    ] {
        assert!(
            from_value::<OptionsDraft>(value.clone()).is_err(),
            "{value}"
        );
    }
}

#[test]
fn action_shapes_enforce_target_scope_and_explicit_clear() {
    for value in [
        json!({"id":"M10","value":0,"target":{"enemy":0}}),
        json!({"id":"A17","target":{"enemy":1}}),
        json!({"id":"A18","value":20,"target":"team"}),
        json!({"id":"A19","value":0,"target":{"enemy":0}}),
        json!({"id":"A20","target":{"ally":-1}}),
        json!({"id":"A21","target":"team"}),
        json!({"id":"A24","name":"test","stacks":1,"turns":1,"rounds":0}),
        json!({"id":"A25","target":{"ally":0}}),
        json!({"id":"A31","value":0}),
    ] {
        assert!(from_value::<Action>(value.clone()).is_err(), "{value}");
    }
    let apply = request(json!({"generation":1,"confirmed":true,"actions":[
        {"id":"A25","name":"","target":{"enemy":2}},
        {"id":"A17","target":"team"},
        {"id":"M10","target":{"ally":0},"value":-45}
    ]}));
    let actions = ActiveOptions::default().apply(apply).unwrap();
    assert_eq!(
        actions[0],
        Action::A25 {
            target: UnitTarget::Enemy(2),
            name: String::new()
        }
    );
    assert_eq!(
        actions[1],
        Action::A17 {
            target: AllyOrTeam::Team
        }
    );
    assert_eq!(actions[2].receipt_id(), ModId::M10);
}
