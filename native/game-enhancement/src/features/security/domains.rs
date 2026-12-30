//! X02 six-domain hook callbacks. Every callback is panic-isolated, records
//! its errors in the owning domain's receipt latch, and never suppresses the
//! original game call (battle logs and speed-hack reports are sent normally
//! after sanitisation).

use super::bridge::{self, Applied, Bridge};
use super::Session;
use crate::hooks::{Call, Phase};
use crate::runtime::{Object, Runtime};
use neo_game_enhancement::{
    sanitize_battle_log, sanitize_exit_mirror_dungeon_map_node,
    sanitize_exit_railway_dungeon_node, sanitize_exit_stage_battle,
    sanitize_exit_story_dungeon_map_node, sanitize_input_analytics, sanitize_platform_field,
    sanitize_rpg_update_save_data, sanitize_update_mirror_dungeon_map_node,
    sanitize_update_mirror_dungeon_units, SecurityId,
};
use serde_json::Value as Json;
use std::num::NonZeroUsize;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Analytics,
    BattleLog,
    SettleMirror,
    SettleNode,
    SettleUnits,
    StageBattle,
    StageStory,
    StageRailway,
    RpgUpdate,
    SpeedReport,
}

impl Role {
    pub(crate) fn domain(self) -> SecurityId {
        match self {
            Role::Analytics => SecurityId::X02In,
            Role::BattleLog => SecurityId::X02Battle,
            Role::SettleMirror | Role::SettleNode | Role::SettleUnits => SecurityId::X02Settle,
            Role::StageBattle | Role::StageStory | Role::StageRailway => SecurityId::X02Stage,
            Role::RpgUpdate => SecurityId::X02Rpg,
            Role::SpeedReport => SecurityId::X02Other,
        }
    }

    fn error_domain(self, session: &Session) -> SecurityId {
        match self {
            Role::Analytics => {
                if session.flag(SecurityId::X02In) {
                    SecurityId::X02In
                } else {
                    SecurityId::X02Other
                }
            }
            other => other.domain(),
        }
    }

    fn root_key(self) -> Option<&'static str> {
        Some(match self {
            Role::Analytics => bridge::ANALYTICS,
            Role::BattleLog => bridge::SUB_ACCOUNT_LOG,
            Role::SettleMirror => bridge::EXIT_MIRROR,
            Role::SettleNode => bridge::UPDATE_MIRROR_NODE,
            Role::SettleUnits => bridge::UPDATE_MIRROR_UNITS,
            Role::StageBattle => bridge::EXIT_STAGE,
            Role::StageStory => bridge::EXIT_STORY,
            Role::StageRailway => bridge::EXIT_RAILWAY,
            Role::RpgUpdate => bridge::RPG_PACKET,
            Role::SpeedReport => bridge::SPEED_HACK,
        })
    }

    fn is_enabled(self, session: &Session) -> bool {
        match self {
            Role::Analytics => {
                session.flag(SecurityId::X02In) || session.flag(SecurityId::X02Other)
            }
            other => session.flag(other.domain()),
        }
    }
}

/// Build a panic-isolated hook callback for one role.
pub(crate) fn callback(
    role: Role,
    session: Arc<Session>,
    runtime: Arc<dyn Runtime>,
    bridge: Arc<Bridge>,
) -> impl Fn(&mut Call<'_>) + Send + Sync + 'static {
    move |call: &mut Call<'_>| {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            handle(role, &session, runtime.as_ref(), bridge.as_ref(), call)
        }));
        if result.is_err() {
            session.record_error(role.error_domain(&session), "internal_error");
        }
    }
}

fn object_from(pointer: u64) -> Option<Object> {
    usize::try_from(pointer)
        .ok()
        .and_then(NonZeroUsize::new)
        .map(Object)
}

fn handle(
    role: Role,
    session: &Arc<Session>,
    runtime: &dyn Runtime,
    bridge: &Bridge,
    call: &mut Call<'_>,
) {
    if !role.is_enabled(session) {
        return;
    }
    let phase = call.phase();
    // Battle log needs to rewrite the constructor argument before the original
    // constructor runs; speed-hack audit/normalisation also runs before the
    // report is built. Packet constructors are sanitised after they finish
    // initialising their fields.
    let expected_phase = match role {
        Role::BattleLog | Role::SpeedReport => Phase::Before,
        _ => Phase::After,
    };
    if phase != expected_phase {
        return;
    }
    let domain = role.error_domain(session);
    // Most hooks receive their target object as `this`; the RPG hook is the
    // upload command constructor whose first argument (slot 1) is the packet
    // to sanitise.
    let object_index = match role {
        Role::RpgUpdate => 1,
        _ => 0,
    };
    let Some(&this) = call.args().get(object_index) else {
        session.record_error(domain, "missing_this_arg");
        return;
    };
    let Some(object) = object_from(this) else {
        session.record_error(domain, "null_object");
        return;
    };

    match role {
        Role::BattleLog => handle_battle_log(session, runtime, call, domain),
        Role::Analytics => handle_analytics(session, bridge, object, domain),
        Role::SpeedReport => handle_speed_report(session, bridge, object, domain),
        other => handle_packet(other, session, bridge, object, domain),
    }
}

fn handle_battle_log(
    session: &Arc<Session>,
    runtime: &dyn Runtime,
    call: &mut Call<'_>,
    domain: SecurityId,
) {
    let Some(&pointer) = call.args().get(2) else {
        session.record_error(domain, "battle_log_args");
        return;
    };
    let Some(string_object) = object_from(pointer) else {
        session.record_error(domain, "battle_log_null");
        return;
    };
    let text = match runtime.read_string(string_object) {
        Ok(text) => text,
        Err(error) => {
            session.record_error(domain, error.code());
            return;
        }
    };
    match sanitize_battle_log(&text) {
        Ok((clean, report)) => {
            // Session-only freshness marker: latest sanitised report wins;
            // settlement packets use it while it is recent.
            let uuid = call
                .args()
                .get(1)
                .copied()
                .and_then(object_from)
                .and_then(|object| runtime.read_string(object).ok());
            session.store_report(report, uuid);
            if clean != text {
                match runtime.new_string(&clean) {
                    Ok(new_string) => {
                        if let Err(error) = call.set_arg(2, new_string.0.get() as u64) {
                            session.record_error(domain, error.code());
                        } else {
                            session.add_changed(domain, 1);
                        }
                    }
                    Err(error) => session.record_error(domain, error.code()),
                }
            }
            session.hit(domain);
        }
        Err(error) => {
            // Keep the original log and let the original upload proceed.
            session.record_error(domain, error.code());
        }
    }
}

fn handle_analytics(
    session: &Arc<Session>,
    bridge: &Bridge,
    object: Object,
    domain: SecurityId,
) {
    let input = session.flag(SecurityId::X02In);
    let other = session.flag(SecurityId::X02Other);
    if !input && !other {
        return;
    }
    let original = match bridge.read_object(bridge::ANALYTICS, object) {
        Ok(value) => value,
        Err(error) => {
            session.record_error(domain, error.code());
            return;
        }
    };
    let mut clean = original.clone();
    if input {
        sanitize_input_analytics(&mut clean);
    } else if other {
        // Platform-only normalisation when only X02-other is enabled; the
        // synthetic counters/ratios are left untouched in that case.
        if let Some(map) = clean.as_object_mut() {
            let mut platform = original.get("platform").cloned().unwrap_or(Json::Null);
            sanitize_platform_field(&mut platform);
            map.insert("platform".to_owned(), platform);
        }
    }
    let mut applied = Applied {
        changed: 0,
        unsupported_lists: Vec::new(),
    };
    if let Err(error) =
        bridge.apply_object(bridge::ANALYTICS, object, &original, &clean, &mut applied)
    {
        session.record_error(domain, error.code());
        return;
    }
    if !applied.unsupported_lists.is_empty() {
        session.record_error(domain, "list_element_write_unsupported");
    }
    if input {
        session.hit(SecurityId::X02In);
        session.add_changed(SecurityId::X02In, applied.changed);
    }
    if other {
        session.hit(SecurityId::X02Other);
        session.add_changed(SecurityId::X02Other, applied.changed);
    }
}

/// Normalise the `scene` value of a speed-hack report: trim, keep printable
/// ASCII, bound to 64 characters; an empty value becomes `Unknown`.
pub(crate) fn normalize_scene(scene: &str) -> String {
    let trimmed = scene.trim();
    let kept: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(64)
        .collect();
    if kept.is_empty() {
        "Unknown".to_owned()
    } else {
        kept
    }
}

fn handle_speed_report(
    session: &Arc<Session>,
    bridge: &Bridge,
    object: Object,
    domain: SecurityId,
) {
    // New rule: never short-circuit/skip the report. Normalise the report
    // inputs (scene) and let the original method build and send the packet.
    let original = match bridge.read_object(bridge::SPEED_HACK, object) {
        Ok(value) => value,
        Err(error) => {
            session.record_error(domain, error.code());
            session.hit_speed_report();
            return;
        }
    };
    let mut clean = original.clone();
    if let Some(map) = clean.as_object_mut() {
        let scene = original
            .get("scene")
            .and_then(Json::as_str)
            .unwrap_or_default();
        let normalized = normalize_scene(scene);
        if normalized != scene {
            map.insert("scene".to_owned(), Json::String(normalized));
        }
    }
    let mut applied = Applied {
        changed: 0,
        unsupported_lists: Vec::new(),
    };
    if let Err(error) = bridge.apply_object(bridge::SPEED_HACK, object, &original, &clean, &mut applied)
    {
        session.record_error(domain, error.code());
    } else if !applied.unsupported_lists.is_empty() {
        session.record_error(domain, "list_element_write_unsupported");
    }
    session.hit_speed_report();
    session.hit(domain);
    session.add_changed(domain, applied.changed);
}

fn handle_packet(
    role: Role,
    session: &Arc<Session>,
    bridge: &Bridge,
    object: Object,
    domain: SecurityId,
) {
    let Some(root) = role.root_key() else {
        return;
    };
    let original = match bridge.read_object(root, object) {
        Ok(value) => value,
        Err(error) => {
            session.record_error(domain, error.code());
            return;
        }
    };
    let mut clean = original.clone();
    match role {
        Role::SettleMirror => {
            let report = session.latest_report();
            sanitize_exit_mirror_dungeon_map_node(&mut clean, report.as_ref());
        }
        Role::SettleNode => {
            let report = session.latest_report();
            sanitize_update_mirror_dungeon_map_node(&mut clean, report.as_ref());
        }
        Role::SettleUnits => {
            let report = session.latest_report();
            sanitize_update_mirror_dungeon_units(&mut clean, report.as_ref());
        }
        Role::StageBattle => {
            let report = session.latest_report();
            sanitize_exit_stage_battle(&mut clean, report.as_ref());
        }
        Role::StageStory => {
            let report = session.latest_report();
            sanitize_exit_story_dungeon_map_node(&mut clean, report.as_ref());
        }
        Role::StageRailway => {
            let report = session.latest_report();
            sanitize_exit_railway_dungeon_node(&mut clean, report.as_ref());
        }
        Role::RpgUpdate => {
            sanitize_rpg_update_save_data(&mut clean);
        }
        _ => return,
    }
    let mut applied = Applied {
        changed: 0,
        unsupported_lists: Vec::new(),
    };
    if let Err(error) = bridge.apply_object(root, object, &original, &clean, &mut applied) {
        session.record_error(domain, error.code());
        return;
    }
    if !applied.unsupported_lists.is_empty() {
        session.record_error(domain, "list_element_write_unsupported");
    }
    session.hit(domain);
    session.add_changed(domain, applied.changed);
}

