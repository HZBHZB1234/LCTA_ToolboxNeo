//! Pure outbound sanitisation/fabrication policies shared by the native host
//! and offline tests.
//!
//! The numbers in this module are bounded against normal game data and the
//! SeedOfMirror reference server's construction logic (read-only reference):
//! * `battle_sim.py::to_payload` / `synth_battle_log_json` (battle log tree,
//!   `clearTurn` is always 0 in captured real-client packets, final sin stock
//!   is the non-zero end-of-battle stock);
//! * `engine/mirror/config.py` default battle ranges: `clear_turn_range`
//!   `[4, 9]`, `kills_range` `[1, 3]`, `damage_per_turn_range` `[80, 400]`,
//!   `ego_stock_cap` 120, `input_analytics.key_real` `[0, 10]`,
//!   `mouse_real` `[10, 100]`;
//! * `engine/mirror/mission_condition.py` (`80001` = max single-skill damage,
//!   real-corpus p10/p50/p90 = 128/373/2327; `80002/80003` are 0/1 counters and
//!   `58/55/56/60/61` are near-zero);
//! * game data types: SP range is -45..45, sin attribute codes are
//!   `ATTRIBUTE_TYPE_FORSERVER` (`CR, SC, AM, SH, AZ, IN, VI`; `NO` is
//!   skipped by `ReqPacket_ExitMirrorDungeonMapNode..ctor`), personality level
//!   and gacksung bounds from `PlayerUnitData`/`UnitStartData`.
//!
//! Every rule is a *normalisation/fabrication* rule: values inside the normal
//! band pass through unchanged, out-of-band values are clamped or rewritten to
//! a coherent value so the report remains processable by the server.
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Upper bound for a unit's HP (displayed HP values in the game stay well
/// below this; used to bound modified/injected values).
pub const MAX_HP: i64 = 99_999;
/// Sanity range for SP / sanity values (the game clamps sanity to -45..45).
pub const MIN_SP: i64 = -45;
pub const MAX_SP: i64 = 45;
/// Personality level / gacksung (uptie) upper bounds.
pub const MAX_LEVEL: i64 = 99;
pub const MAX_UPTIE: i64 = 9;
/// Maximum single hit damage. SeedOfMirror's real-corpus reference for
/// mission condition `80001` is p50=373 / p90=2327; 9999 keeps generous
/// head-room for EGO/boss hits while removing multiplied cheat values.
pub const MAX_HIT_DAMAGE: i64 = 9_999;
/// Maximum damage dealt/taken attributed to one personality over one battle.
pub const MAX_PLAYER_TOTAL_DAMAGE: i64 = 99_999;
/// Maximum damage accepted for one settlement statistics row.
pub const MAX_STAT_DAMAGE: i64 = 1_000_000;
/// Maximum sin resource stock (`engine/mirror/config.py` `ego_stock_cap` 120;
/// captured real-client samples reached CR=51 / IN=112).
pub const MAX_EGO_STOCK: i64 = 120;
/// Maximum enemy/abnormality kill count per settlement packet.
pub const MAX_KILLS: i64 = 99;
/// Structural bounds for walked lists (a modified game never produces more).
pub const MAX_ROUNDS: usize = 200;
pub const MAX_UNITS: usize = 32;
pub const MAX_BUFFS: usize = 64;
pub const MAX_SKILLS: usize = 256;
pub const MAX_DAMAGE_EVENTS: usize = 4096;
pub const MAX_GIFTS: usize = 64;
pub const MAX_EGO_STARTS: usize = 16;
/// Maximum turn counter accepted on stage/story results.
pub const MAX_TURN: i64 = 999;
/// Mission condition value bound (`80001` damage values stay far below this).
pub const MAX_MISSION_VALUE: i64 = 999_999;
/// `MISSION_CONDITION_TYPE.ATTACK_DMG_PER_ONE_SKILL` (SeedOfMirror
/// `mission_condition.py`; real corpus p90 = 2327).
pub const MISSION_ATTACK_DAMAGE: i32 = 80_001;
/// Maximum RPG item stack accepted on the RPG save wire rows.
pub const MAX_RPG_ITEM_COUNT: i64 = 9_999;
/// Upper bound for gift upgrade counters (`un` used count, `ul` level, `sn`).
pub const MAX_GIFT_COUNTER: i64 = 999;
/// Sin codes in `ATTRIBUTE_TYPE_FORSERVER` order (the order of `egs[7]` and
/// the `t` string of `DungeonEgoSkillStockFormat`).
pub const SIN_CODES: [&str; 7] = ["CR", "SC", "AM", "SH", "AZ", "IN", "VI"];
/// `DungeonMapEgoGiftFormat` and `MirrorDungeonSaveUnitInfoFormat` extra bound.
pub const MAX_MLOS: i64 = 99;

/// Bounded summary produced by `sanitize_battle_log` and consumed by the
/// settlement sanitiser so the battle log, `statistics` and
/// `missionConditionContexts` cross-check against each other (SeedOfMirror
/// keeps the same three views coherent from one model).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BattleReport {
    /// Number of turn logs kept.
    pub turns: i64,
    /// Largest fabricated player damage event (fills mission condition 80001).
    pub max_hit: i32,
    pub total_dealt: i64,
    pub total_taken: i64,
    /// `(personality_id, give_damage, received_damage)` bounded per player.
    pub stats: Vec<(i32, i32, i32)>,
    /// Final sin stock array (`egs[7]`) of the last turn log.
    pub final_egs: [i32; 7],
}

impl BattleReport {
    pub fn stat_for(&self, personality_id: i32) -> Option<(i32, i32)> {
        self.stats
            .iter()
            .find(|(id, _, _)| *id == personality_id)
            .map(|(_, gd, rd)| (*gd, *rd))
    }
}

fn clamp_num(value: &mut Value, lo: i64, hi: i64) {
    let n = value
        .as_i64()
        .or_else(|| value.as_f64().map(|f| {
            if f.is_finite() {
                f.trunc() as i64
            } else {
                lo
            }
        }))
        .unwrap_or(lo);
    *value = Value::from(n.clamp(lo, hi));
}

fn set_num(value: &mut Value, n: i64) {
    *value = Value::from(n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)));
}

fn clamp_field(obj: &mut serde_json::Map<String, Value>, key: &str, lo: i64, hi: i64) {
    if let Some(v) = obj.get_mut(key) {
        if v.is_number() {
            clamp_num(v, lo, hi);
        } else {
            *v = Value::from(lo.clamp(i64::from(i32::MIN), i64::from(i32::MAX)));
        }
    }
}

fn num_field(obj: &serde_json::Map<String, Value>, key: &str) -> Option<i64> {
    obj.get(key)?.as_i64()
}

/// Sanitises one serialized `BattleLogSet` JSON tree and returns the rewritten
/// JSON plus its bounded summary. Values outside the normal band are clamped;
/// damage totals above the per-personality bound are scaled down so `dam.val`
/// and the settlement statistics derived from them stay coherent.
pub fn sanitize_battle_log(json: &str) -> Result<(String, BattleReport), &'static str> {
    if json.len() > 4 * 1024 * 1024 {
        return Err("battle_log_size");
    }
    let mut root: Value = serde_json::from_str(json).map_err(|_| "battle_log_json")?;
    let obj = root.as_object_mut().ok_or("battle_log_json")?;
    // `v` is never assigned by SetBefore on the real client; default 0.
    if let Some(v) = obj.get_mut("v") {
        set_num(v, 0);
    }
    let mut player_pids: HashSet<i64> = HashSet::new();
    if let Some(Value::Object(before)) = obj.get_mut("before") {
        sanitize_before(before, &mut player_pids);
    }
    let Some(logs) = obj.get_mut("logs").and_then(Value::as_array_mut) else {
        return Err("battle_log_shape");
    };
    if logs.len() > MAX_ROUNDS {
        logs.truncate(MAX_ROUNDS);
    }

    let mut uid_pid: HashMap<i64, i64> = HashMap::new();
    let mut prev_wave = 1i64;
    let mut prev_round = 1i64;
    for log in logs.iter_mut() {
        let Some(turn) = log.as_object_mut() else {
            continue;
        };
        clamp_field(turn, "w", 1, u32::from(u16::MAX) as i64);
        clamp_field(turn, "r", 1, u32::from(u16::MAX) as i64);
        // Wave/round progress must be non-decreasing across the kept turns.
        let w = num_field(turn, "w").unwrap_or(1);
        let r = num_field(turn, "r").unwrap_or(1);
        let (nw, nr) = if w < prev_wave {
            (prev_wave, prev_round.max(1))
        } else if w == prev_wave {
            (w, r.max(prev_round))
        } else {
            (w, r.max(1))
        };
        if let Some(v) = turn.get_mut("w") {
            set_num(v, nw);
        }
        if let Some(v) = turn.get_mut("r") {
            set_num(v, nr);
        }
        prev_wave = nw;
        prev_round = nr;
        if let Some(ba) = turn.get_mut("ba").and_then(Value::as_array_mut) {
            if ba.len() > MAX_UNITS {
                ba.truncate(MAX_UNITS);
            }
            for unit in ba.iter_mut() {
                let Some(u) = unit.as_object_mut() else { continue };
                clamp_field(u, "uid", 0, i64::from(i32::MAX));
                clamp_field(u, "id", 0, i64::from(i32::MAX));
                clamp_field(u, "hp", 0, MAX_HP);
                clamp_field(u, "mp", MIN_SP, MAX_SP);
                if let (Some(uid), Some(id)) = (num_field(u, "uid"), num_field(u, "id")) {
                    if player_pids.contains(&id) {
                        uid_pid.insert(uid, id);
                    }
                }
                if let Some(bf) = u.get_mut("bf").and_then(Value::as_array_mut) {
                    if bf.len() > MAX_BUFFS {
                        bf.truncate(MAX_BUFFS);
                    }
                    for buff in bf.iter_mut() {
                        if let Some(b) = buff.as_object_mut() {
                            clamp_field(b, "id", 0, i64::from(i32::MAX));
                            clamp_field(b, "va", -9_999, 9_999);
                        }
                    }
                }
            }
        }
        if let Some(sk) = turn.get_mut("sk").and_then(Value::as_array_mut) {
            if sk.len() > MAX_SKILLS {
                sk.truncate(MAX_SKILLS);
            }
            for skill in sk.iter_mut() {
                if let Some(k) = skill.as_object_mut() {
                    clamp_field(k, "uid", 0, i64::from(i32::MAX));
                    clamp_field(k, "aid", -1, MAX_KILLS);
                    clamp_field(k, "sid", 0, i64::from(i32::MAX));
                    clamp_field(k, "ty", 0, MAX_KILLS);
                    clamp_field(k, "ta", 0, MAX_KILLS);
                    clamp_field(k, "i", 0, MAX_KILLS);
                    clamp_field(k, "aw", 0, MAX_KILLS);
                    clamp_field(k, "tc", 0, MAX_KILLS);
                }
            }
        }
        clamp_egs(turn.get_mut("egs"));
        if let Some(dam) = turn.get_mut("dam").and_then(Value::as_array_mut) {
            if dam.len() > MAX_DAMAGE_EVENTS {
                dam.truncate(MAX_DAMAGE_EVENTS);
            }
            for entry in dam.iter_mut() {
                let Some(d) = entry.as_object_mut() else { continue };
                clamp_field(d, "id1", 0, i64::from(i32::MAX));
                clamp_field(d, "id2", 0, i64::from(i32::MAX));
                clamp_field(d, "aid", -1, i64::from(i32::MAX));
                clamp_field(d, "val", 0, MAX_HIT_DAMAGE);
                clamp_field(d, "dst", -1, MAX_KILLS);
                clamp_field(d, "bfk", -1, i64::from(i32::MAX));
            }
        }
    }

    // Pass 2: scale down per-personality damage totals that exceed the normal
    // band (this is the fabricated correction for damage multipliers and
    // instant-kill skills). Only touched players are rescaled.
    let mut gd_total: HashMap<i64, i64> = HashMap::new();
    let mut rd_total: HashMap<i64, i64> = HashMap::new();
    if !uid_pid.is_empty() {
        for log in logs.iter() {
            let Some(dam) = log.get("dam").and_then(Value::as_array) else {
                continue;
            };
            for entry in dam {
                let (Some(id1), Some(id2), Some(val)) = (
                    entry.get("id1").and_then(Value::as_i64),
                    entry.get("id2").and_then(Value::as_i64),
                    entry.get("val").and_then(Value::as_i64),
                ) else {
                    continue;
                };
                let attacker = uid_pid.get(&id1).copied();
                let target = uid_pid.get(&id2).copied();
                match (attacker, target) {
                    (Some(pid), None) => *gd_total.entry(pid).or_default() += val,
                    (None, Some(pid)) => *rd_total.entry(pid).or_default() += val,
                    _ => {}
                }
            }
        }
    }
    let scale = |total: i64| -> Option<(i64, i64)> {
        (total > MAX_PLAYER_TOTAL_DAMAGE).then(|| (MAX_PLAYER_TOTAL_DAMAGE, total))
    };
    let gd_scale: HashMap<i64, (i64, i64)> = gd_total
        .iter()
        .filter_map(|(pid, total)| scale(*total).map(|s| (*pid, s)))
        .collect();
    let rd_scale: HashMap<i64, (i64, i64)> = rd_total
        .iter()
        .filter_map(|(pid, total)| scale(*total).map(|s| (*pid, s)))
        .collect();
    if !gd_scale.is_empty() || !rd_scale.is_empty() {
        for log in logs.iter_mut() {
            let Some(dam) = log.get_mut("dam").and_then(Value::as_array_mut) else {
                continue;
            };
            for entry in dam.iter_mut() {
                let Some(d) = entry.as_object_mut() else { continue };
                let (Some(id1), Some(id2)) =
                    (num_field(d, "id1"), num_field(d, "id2"))
                else {
                    continue;
                };
                let attacker = uid_pid.get(&id1).copied();
                let target = uid_pid.get(&id2).copied();
                let factor = match (attacker, target) {
                    (Some(pid), None) => gd_scale.get(&pid).copied(),
                    (None, Some(pid)) => rd_scale.get(&pid).copied(),
                    _ => None,
                };
                if let Some((cap, total)) = factor {
                    if let Some(v) = d.get("val").and_then(Value::as_i64) {
                        if v > 0 && total > 0 {
                            // Floor scaling guarantees the new per-personality
                            // total stays within the band (idempotent).
                            let scaled = v.saturating_mul(cap) / total;
                            clamp_num(d.get_mut("val").unwrap(), 0, scaled);
                        }
                    }
                }
            }
        }
    }

    // Pass 3: bounded summary for settlement reconciliation.
    let mut report = BattleReport {
        turns: logs.len() as i64,
        ..Default::default()
    };
    let mut per_pid: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
    for log in logs.iter() {
        let Some(dam) = log.get("dam").and_then(Value::as_array) else {
            continue;
        };
        for entry in dam {
            let (Some(id1), Some(id2), Some(val)) = (
                entry.get("id1").and_then(Value::as_i64),
                entry.get("id2").and_then(Value::as_i64),
                entry.get("val").and_then(Value::as_i64),
            ) else {
                continue;
            };
            let val = val.clamp(0, MAX_HIT_DAMAGE);
            let attacker = uid_pid.get(&id1).copied();
            let target = uid_pid.get(&id2).copied();
            match (attacker, target) {
                (Some(pid), None) => {
                    let row = per_pid.entry(pid).or_default();
                    row.0 += val;
                    report.max_hit = report.max_hit.max(val as i32);
                }
                (None, Some(pid)) => {
                    let row = per_pid.entry(pid).or_default();
                    row.1 += val;
                }
                _ => {}
            }
        }
    }
    if uid_pid.is_empty() {
        // Without a player mapping still bound the single-hit mission value.
        for log in logs.iter() {
            for entry in log
                .get("dam")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(val) = entry.get("val").and_then(Value::as_i64) {
                    report.max_hit = report.max_hit.max(val.clamp(0, MAX_HIT_DAMAGE) as i32);
                }
            }
        }
    }
    for (pid, (gd, rd)) in per_pid {
        let gd = gd.clamp(0, MAX_STAT_DAMAGE) as i32;
        let rd = rd.clamp(0, MAX_STAT_DAMAGE) as i32;
        report.total_dealt += i64::from(gd);
        report.total_taken += i64::from(rd);
        report.stats.push((pid as i32, gd, rd));
    }
    if let Some(last) = logs.last() {
        if let Some(egs) = last.get("egs").and_then(Value::as_array) {
            for (i, v) in egs.iter().take(7).enumerate() {
                report.final_egs[i] = v.as_i64().unwrap_or(0).clamp(0, MAX_EGO_STOCK) as i32;
            }
        }
    }
    let text = serde_json::to_string(&root).map_err(|_| "battle_log_encode")?;
    Ok((text, report))
}

fn clamp_egs(egs: Option<&mut Value>) {
    if let Some(Value::Array(values)) = egs {
        for v in values.iter_mut().take(7) {
            clamp_num(v, 0, MAX_EGO_STOCK);
        }
    }
}

fn sanitize_before(
    before: &mut serde_json::Map<String, Value>,
    player_pids: &mut HashSet<i64>,
) {
    clamp_field(before, "t", 0, 16);
    clamp_field(before, "sid", 0, i64::from(i32::MAX));
    clamp_field(before, "f", 0, MAX_TURN);
    clamp_egs(before.get_mut("egs"));
    if let Some(egi) = before.get_mut("egi").and_then(Value::as_array_mut) {
        if egi.len() > MAX_GIFTS {
            egi.truncate(MAX_GIFTS);
        }
        for gift in egi.iter_mut() {
            if let Some(g) = gift.as_object_mut() {
                clamp_field(g, "id", 0, i64::from(i32::MAX));
                clamp_field(g, "t", 0, i64::from(i32::MAX));
                clamp_field(g, "un", 0, MAX_GIFT_COUNTER);
                clamp_field(g, "ul", 0, MAX_GIFT_COUNTER);
            }
        }
    }
    if let Some(un) = before.get_mut("un").and_then(Value::as_array_mut) {
        if un.len() > MAX_UNITS {
            un.truncate(MAX_UNITS);
        }
        for unit in un.iter_mut() {
            let Some(u) = unit.as_object_mut() else { continue };
            clamp_field(u, "pid", 0, i64::from(i32::MAX));
            clamp_field(u, "l", 1, MAX_LEVEL);
            clamp_field(u, "sl", 0, MAX_UPTIE);
            clamp_field(u, "pn", -1, MAX_UNITS as i64);
            clamp_field(u, "hp", 1, MAX_HP);
            clamp_field(u, "mp", MIN_SP, MAX_SP);
            if let Some(pid) = num_field(u, "pid") {
                if pid > 0 {
                    player_pids.insert(pid);
                }
            }
            if let Some(egs) = u.get_mut("egs").and_then(Value::as_array_mut) {
                if egs.len() > MAX_EGO_STARTS {
                    egs.truncate(MAX_EGO_STARTS);
                }
                for e in egs.iter_mut() {
                    if let Some(obj) = e.as_object_mut() {
                        clamp_field(obj, "id", 0, i64::from(i32::MAX));
                        clamp_field(obj, "l", 1, MAX_LEVEL);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Settlement / stage result field policies
// ---------------------------------------------------------------------------

/// Bounds and (when a sanitised battle report is available) reconciles one
/// damage statistics row (`DungeonStatisticsDataFormat` / `StageDamageStatisticFormat`).
pub fn reconcile_damage_stat(
    id: i32,
    give: i32,
    received: i32,
    report: Option<&BattleReport>,
) -> (i32, i32) {
    let clamp = |v: i32| v.clamp(0, MAX_STAT_DAMAGE as i32);
    if let Some(r) = report {
        if let Some((gd, rd)) = r.stat_for(id) {
            return (clamp(gd), clamp(rd));
        }
    }
    let gd = clamp(give);
    // Normal reference range keeps received damage below dealt damage
    // (`battle_sim.py`: rd = 0..0.15 * gd); clamp the relation as well.
    let rd = clamp(received).min(gd);
    (gd, rd)
}

/// Clamps `battlePassParameters.enemyKillCount` / `abnormalityKillCount`.
/// `abnormalityKillCount` never exceeds `enemyKillCount` (official semantics:
/// equal on Abnormality stages, 0 on Normal stages).
pub fn reconcile_kills(enemy: i32, abnormality: i32) -> (i32, i32) {
    let enemy = enemy.clamp(0, MAX_KILLS as i32);
    let abnormality = abnormality.clamp(0, enemy);
    (enemy, abnormality)
}

/// Clamps `missionConditionContexts[].value`. Type `80001`
/// (`ATTACK_DMG_PER_ONE_SKILL`) is reconciled with the sanitised battle log.
pub fn reconcile_mission_value(
    kind: i32,
    value: i32,
    report: Option<&BattleReport>,
) -> i32 {
    if kind == MISSION_ATTACK_DAMAGE {
        if let Some(r) = report {
            return r.max_hit.clamp(0, MAX_HIT_DAMAGE as i32);
        }
    }
    value.clamp(0, MAX_MISSION_VALUE as i32)
}

/// Clamps one dungeon unit row (`ch` current HP, `cm` current SP, `mhos`
/// max HP). HP is bounded by the max HP when present.
pub fn reconcile_unit_vitals(mhos: i32, ch: i32, cm: i32) -> (i32, i32, i32) {
    let mhos = mhos.clamp(0, MAX_HP as i32);
    let upper = if mhos > 0 { i64::from(mhos) } else { MAX_HP };
    let ch = i64::from(ch).clamp(0, upper) as i32;
    let cm = i64::from(cm).clamp(MIN_SP, MAX_SP) as i32;
    (mhos, ch, cm)
}

/// Clamps one sin stock count.
pub fn reconcile_stock(n: i32) -> i32 {
    n.clamp(0, MAX_EGO_STOCK as i32)
}

/// Clamps one `DanteAbilityUsedLogFormat.count` entry.
pub fn reconcile_dante_usage(count: i32) -> i32 {
    count.clamp(0, MAX_KILLS as i32)
}

/// Total of the `danteAbilityUsageLogs` counts, bounded to the packet field
/// range used elsewhere (`MAX_DANTE_COUNT`).
pub fn dante_usage_total(counts: &[i32]) -> i32 {
    let sum: i64 = counts.iter().map(|c| i64::from((*c).max(0))).sum();
    sum.clamp(0, i64::from(crate::security::MAX_DANTE_COUNT)) as i32
}

/// Clamps one abnormality unlock log kill count.
pub fn reconcile_abnormality_kill(k: i32) -> i32 {
    k.clamp(0, MAX_KILLS as i32)
}

/// Clamps gift counters `un`/`ul`/`sn`.
pub fn reconcile_gift_counters(un: i32, ul: i32, sn: i32) -> (i32, i32, i32) {
    (
        i64::from(un).clamp(0, MAX_GIFT_COUNTER) as i32,
        i64::from(ul).clamp(0, MAX_UPTIE) as i32,
        i64::from(sn).clamp(0, MAX_GIFT_COUNTER) as i32,
    )
}

/// Clamps one RPG item/field-drop row count.
pub fn reconcile_rpg_count(count: i32) -> i32 {
    i64::from(count).clamp(0, MAX_RPG_ITEM_COUNT) as i32
}

/// Clamps one RPG player row mental value; the `int.MinValue` sentinel used by
/// `MakePlayerRow` for "unchanged" is preserved.
pub fn reconcile_rpg_player_mp(mp: i32) -> i32 {
    if mp == i32::MIN {
        return mp;
    }
    i64::from(mp).clamp(MIN_SP, MAX_SP) as i32
}

/// True when `t` is a known sin stock code (or the `NO` placeholder).
pub fn known_sin_code(code: &str) -> bool {
    code == "NO" || SIN_CODES.contains(&code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_log() -> String {
        serde_json::json!({
            "v": 7,
            "before": {
                "t": 3, "sid": 10101, "f": 1,
                "egi": [{"id": 1, "t": 0, "un": 1, "ul": 0}],
                "egs": [0, 0, 0, 0, 0, 0, 0],
                "un": [
                    {"pid": 10101, "l": 40, "sl": 4, "pn": 0, "hp": 200, "mp": 0, "egs": []},
                    {"pid": 10102, "l": 40, "sl": 4, "pn": 1, "hp": 180, "mp": 0, "egs": []}
                ]
            },
            "logs": [
                {
                    "w": 1, "r": 1,
                    "ba": [
                        {"uid": 11, "id": 10101, "hp": 200, "mp": 0, "bf": []},
                        {"uid": 12, "id": 10102, "hp": 180, "mp": 0, "bf": []},
                        {"uid": 1001, "id": 9001, "hp": 5000, "mp": 0, "bf": []}
                    ],
                    "sk": [],
                    "egs": [0, 1, 0, 0, 0, 0, 0],
                    "dam": [
                        {"id1": 11, "id2": 1001, "aid": 1, "val": 9000, "dst": 0, "bfk": -1},
                        {"id1": 12, "id2": 1001, "aid": 1, "val": 9000, "dst": 0, "bfk": -1},
                        {"id1": 1001, "id2": 11, "aid": 1, "val": 150, "dst": 1, "bfk": -1}
                    ]
                },
                {
                    "w": 1, "r": 2,
                    "ba": [
                        {"uid": 11, "id": 10101, "hp": 200, "mp": 99, "bf": [{"id": 5, "va": 999999}]},
                        {"uid": 12, "id": 10102, "hp": 180, "mp": -99, "bf": []}
                    ],
                    "sk": [],
                    "egs": [0, 0, 0, 0, 0, 0, 0],
                    "dam": [
                        {"id1": 11, "id2": 1001, "aid": 1, "val": 999999, "dst": 0, "bfk": -1}
                    ]
                }
            ]
        })
        .to_string()
    }

    #[test]
    fn battle_log_bounds_and_reconciles_with_report() {
        let (clean, report) = sanitize_battle_log(&sample_log()).unwrap();
        let root: Value = serde_json::from_str(&clean).unwrap();
        assert_eq!(root["v"], 0);
        // SP bounded to the game range, buff stacks bounded, HP bounded.
        assert_eq!(root["logs"][1]["ba"][0]["mp"], 45);
        assert_eq!(root["logs"][1]["ba"][1]["mp"], -45);
        assert_eq!(root["logs"][1]["ba"][0]["bf"][0]["va"], 9999);
        // Per-event damage clamped to MAX_HIT_DAMAGE.
        for log in root["logs"].as_array().unwrap() {
            for d in log["dam"].as_array().unwrap() {
                let val = d["val"].as_i64().unwrap();
                assert!((0..=MAX_HIT_DAMAGE).contains(&val), "{val}");
            }
        }
        // Turn logs kept and ordered.
        assert_eq!(report.turns, 2);
        // Per-personality totals are bounded and equal the log sums.
        let mut sum_gd = 0i64;
        for log in root["logs"].as_array().unwrap() {
            let uid_to_pid = |uid: i64| match uid {
                11 => Some(10101),
                12 => Some(10102),
                _ => None,
            };
            for d in log["dam"].as_array().unwrap() {
                let id1 = d["id1"].as_i64().unwrap();
                let id2 = d["id2"].as_i64().unwrap();
                let val = d["val"].as_i64().unwrap();
                if let (Some(_), None) = (uid_to_pid(id1), uid_to_pid(id2)) {
                    sum_gd += val;
                }
            }
        }
        assert_eq!(sum_gd, i64::from(report.total_dealt));
        assert!(report.total_dealt <= MAX_PLAYER_TOTAL_DAMAGE * 2);
        let (gd, rd) = report.stat_for(10101).unwrap();
        assert!(gd > 0 && gd <= MAX_PLAYER_TOTAL_DAMAGE as i32);
        assert!(rd > 0 && rd <= MAX_PLAYER_TOTAL_DAMAGE as i32);
        assert_eq!(report.max_hit, MAX_HIT_DAMAGE as i32);
        assert_eq!(report.final_egs, [0; 7]);
        assert_eq!(reconcile_damage_stat(10101, 1, 2, Some(&report)), (gd, rd));
        assert_eq!(
            reconcile_mission_value(MISSION_ATTACK_DAMAGE, 500000, Some(&report)),
            report.max_hit
        );
    }

    #[test]
    fn battle_log_fabricates_within_normal_bands_and_is_idempotent() {
        // A 50x damage multiplier battle: many over-band hits from one player.
        let mut value: Value = serde_json::from_str(&sample_log()).unwrap();
        let events: Vec<Value> = (0..20)
            .map(|_| {
                serde_json::json!({"id1": 11, "id2": 1001, "aid": 1, "val": 450_000, "dst": 0, "bfk": -1})
            })
            .collect();
        value["logs"][0]["dam"] = Value::Array(events);
        let raw = value.to_string();
        let (clean, report) = sanitize_battle_log(&raw).unwrap();
        assert!(report.total_dealt <= MAX_PLAYER_TOTAL_DAMAGE as i64);
        assert!(report.total_dealt > MAX_PLAYER_TOTAL_DAMAGE as i64 * 9 / 10);
        assert!(report.max_hit <= MAX_HIT_DAMAGE as i32);
        // Sanitising the already sanitised log changes nothing.
        let (again, report2) = sanitize_battle_log(&clean).unwrap();
        assert_eq!(clean, again);
        assert_eq!(report, report2);
        // Invalid JSON and malformed shapes are reported, never guessed.
        assert_eq!(sanitize_battle_log("not json").unwrap_err(), "battle_log_json");
        assert_eq!(sanitize_battle_log("[]").unwrap_err(), "battle_log_json");
        assert_eq!(
            sanitize_battle_log(r#"{"before":{},"logs":{}}"#).unwrap_err(),
            "battle_log_shape"
        );
    }

    #[test]
    fn settlement_policies_bound_every_field() {
        assert_eq!(reconcile_damage_stat(1, -5, 10, None), (0, 0));
        assert_eq!(
            reconcile_damage_stat(1, 20_000_000, 1, None),
            (MAX_STAT_DAMAGE as i32, 1)
        );
        assert_eq!(reconcile_kills(500, 500), (MAX_KILLS as i32, MAX_KILLS as i32));
        assert_eq!(reconcile_kills(3, 9), (3, 3));
        assert_eq!(reconcile_kills(-2, 5), (0, 0));
        assert_eq!(reconcile_mission_value(80001, 999_999_999, None), MAX_MISSION_VALUE as i32);
        assert_eq!(reconcile_mission_value(80002, 1, None), 1);
        assert_eq!(reconcile_unit_vitals(100, 500, 99), (100, 100, 45));
        assert_eq!(reconcile_unit_vitals(0, 500_000, -99), (0, MAX_HP as i32, -45));
        assert_eq!(reconcile_stock(99_999), MAX_EGO_STOCK as i32);
        assert_eq!(reconcile_stock(-3), 0);
        assert_eq!(reconcile_dante_usage(50_000), MAX_KILLS as i32);
        assert_eq!(
            dante_usage_total(&[3, 4, 1000]),
            crate::security::MAX_DANTE_COUNT
        );
        assert_eq!(reconcile_abnormality_kill(-1), 0);
        assert_eq!(reconcile_gift_counters(5000, 999, -1), (999, 9, 0));
        assert_eq!(reconcile_rpg_count(100_000), MAX_RPG_ITEM_COUNT as i32);
        assert_eq!(reconcile_rpg_player_mp(i32::MIN), i32::MIN);
        assert_eq!(reconcile_rpg_player_mp(999), MAX_SP as i32);
        assert!(known_sin_code("CR") && known_sin_code("NO") && !known_sin_code("XX"));
    }
}
