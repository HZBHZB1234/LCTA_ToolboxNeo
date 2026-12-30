//! Security options (input-source statistics correction and outbound
//! normalisation) and the pure policies shared by the native host and tests.
//! Every switch defaults to off; enabling any option needs explicit
//! confirmation in `Change::allowed`.
use serde::{Deserialize, Serialize};

pub const MAX_COUNT: i64 = 1_000_000_000;
pub const MAX_JITTER: u8 = 50;
pub const INPUT_OFF: u8 = 0;
pub const INPUT_AUTO: u8 = 1;
pub const INPUT_MANUAL: u8 = 2;
/// One statistics window for the manual snapshot, in milliseconds.
pub const WINDOW_MS: u64 = 1000;

/// X01 input-source statistics correction. `auto` keeps the real counters of
/// the game untouched and reports zero synthetic input; `manual` replaces the
/// four counters with a coherent, monotonic, user-bounded snapshot (the ratio
/// is always derived from those counters).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct InputStats {
    /// 0 off, 1 auto, 2 manual.
    pub mode: u8,
    pub mouse_real: i64,
    pub mouse_synth: i64,
    pub key_real: i64,
    pub key_synth: i64,
    pub jitter: u8,
}

impl Default for InputStats {
    fn default() -> Self {
        Self {
            mode: INPUT_OFF,
            mouse_real: 0,
            mouse_synth: 0,
            key_real: 0,
            key_synth: 0,
            jitter: 0,
        }
    }
}

impl InputStats {
    pub fn valid(&self) -> bool {
        self.mode <= INPUT_MANUAL
            && self.jitter <= MAX_JITTER
            && [
                self.mouse_real,
                self.mouse_synth,
                self.key_real,
                self.key_synth,
            ]
            .iter()
            .all(|v| (0..=MAX_COUNT).contains(v))
    }
    pub fn active(&self) -> bool {
        self.mode != INPUT_OFF
    }
    pub fn mode_name(&self) -> &'static str {
        match self.mode {
            INPUT_OFF => "off",
            INPUT_AUTO => "auto",
            INPUT_MANUAL => "manual",
            _ => "invalid",
        }
    }
}

/// X02 outbound normalisation, one switch per domain. All default to off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Outbound {
    /// MirrorDungeonInputAnalytics numeric fields (physical-only window).
    pub input: bool,
    /// BattleLogger battle log: sanitise/fabricate the JSON content and keep
    /// uploading it (`ReqPacket_SubAccountLog..ctor` argument rewrite).
    pub battle_report: bool,
    /// ReqPacket_ExitMirrorDungeonMapNode / mirror unit sync: sanitise and
    /// reconcile every affected settlement field.
    pub settlement: bool,
    /// Stage / story-dungeon / railway node settlement packets.
    pub stage: bool,
    /// RPG save wire rows (`ReqPacket_Chapter10RPGUpdateSaveDataCommand`).
    pub rpg: bool,
    /// Platform/integrity markers and the speed-hack report.
    pub other: bool,
}

impl Outbound {
    pub fn any(&self) -> bool {
        self.input
            || self.battle_report
            || self.settlement
            || self.stage
            || self.rpg
            || self.other
    }
    pub fn ids(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.input {
            out.push("X02-in");
        }
        if self.battle_report {
            out.push("X02-battle");
        }
        if self.settlement {
            out.push("X02-settle");
        }
        if self.stage {
            out.push("X02-stage");
        }
        if self.rpg {
            out.push("X02-rpg");
        }
        if self.other {
            out.push("X02-other");
        }
        out
    }
}

/// Session-only security options. Never persisted by the desktop host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Security {
    pub input: InputStats,
    pub outbound: Outbound,
    /// Real-session panel self-check: faults on enabled modifications trigger
    /// an automatic pause (handled by the desktop supervisor).
    pub panel_check: bool,
}

impl Security {
    pub fn valid(&self) -> bool {
        self.input.valid()
    }
    pub fn active(&self) -> bool {
        self.input.active() || self.outbound.any() || self.panel_check
    }
    /// Receipt ids that the native security module reports on.
    pub fn enabled_ids(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.input.active() {
            out.push("X01");
        }
        out.extend(self.outbound.ids());
        out
    }
}

/// Ratio definition used everywhere: `synthetic / (real + synthetic)` with a
/// zero denominator yielding 0. No independent clamp is applied to the
/// ratio: it is always derived from the reported counts.
pub fn synthetic_ratio(real: i64, synth: i64) -> f64 {
    let r = real.max(0);
    let s = synth.max(0);
    let total = i128::from(r) + i128::from(s);
    if total <= 0 {
        return 0.0;
    }
    (f64::from(s as i32) / total as f64).clamp(0.0, 1.0)
}

fn mix64(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58476D1CE4E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D049BB133111EB);
    x ^= x >> 31;
    x
}

/// Deterministic, monotonic and bounded manual-mode counter for window `w`
/// (0 = base). `jitter` is the maximum drift in percent of the base count;
/// the increment never decreases across windows and never exceeds the band.
pub fn manual_counter(base: i64, jitter: u8, seed: u64, counter: u8, window: u64) -> i64 {
    let base = base.clamp(0, MAX_COUNT);
    if jitter == 0 || base == 0 || window == 0 {
        return base;
    }
    let percent = i64::from(jitter.min(MAX_JITTER));
    let max_grow = ((base.saturating_mul(percent)) / 100).max(1);
    let step_cap = (max_grow / 4).max(1);
    let mut total = 0i64;
    for i in 1..=window.min(64) {
        let h = mix64(
            seed.wrapping_add(u64::from(counter).wrapping_mul(0x9E3779B97F4A7C15))
                ^ i.wrapping_mul(0x100000001B3),
        );
        total = total.saturating_add(1 + (h % (step_cap as u64)) as i64).min(max_grow);
        if total >= max_grow {
            break;
        }
    }
    base.saturating_add(total).min(base.saturating_add(max_grow)).min(MAX_COUNT)
}

/// The coherent manual snapshot for one window. All four counters are taken
/// from the same window so ratio getters cannot disagree with count getters.
pub fn manual_snapshot(base: &InputStats, seed: u64, window: u64) -> InputStats {
    let mut out = *base;
    out.mode = INPUT_MANUAL;
    out.mouse_real = manual_counter(base.mouse_real, base.jitter, seed, 0, window);
    out.mouse_synth = manual_counter(base.mouse_synth, base.jitter, seed, 1, window);
    out.key_real = manual_counter(base.key_real, base.jitter, seed, 2, window);
    out.key_synth = manual_counter(base.key_synth, base.jitter, seed, 3, window);
    out
}

/// Raw fields of `Server.MirrorDungeonInputAnalytics` (decompiled layout from
/// r4_final_1229: duration 0x10, mouse* 0x14-0x1c, key* 0x20-0x28, platform
/// 0x30). Kept independent of the game assembly so the policy is testable.
#[derive(Clone, Debug, PartialEq)]
pub struct AnalyticsFields {
    pub duration: f32,
    pub mouse_real: i32,
    pub mouse_synth: i32,
    pub mouse_ratio: f32,
    pub key_real: i32,
    pub key_synth: i32,
    pub key_ratio: f32,
    pub platform: String,
}

impl AnalyticsFields {
    pub fn zero() -> Self {
        Self {
            duration: 0.0,
            mouse_real: 0,
            mouse_synth: 0,
            mouse_ratio: 0.0,
            key_real: 0,
            key_synth: 0,
            key_ratio: 0.0,
            platform: String::new(),
        }
    }
}

/// Canonicalises one analytics object. `zero_synthetic` enforces the
/// physical-only window (synthetic counts and ratios become zero, real counts
/// stay as they were); `normalize_platform` strips the `-modded` suffix and
/// maps unknown values to `windows`/`proton` derived from the base part.
/// Ratios are always recomputed from the final counts.
pub fn sanitize_analytics(
    raw: &AnalyticsFields,
    zero_synthetic: bool,
    normalize_platform: bool,
) -> AnalyticsFields {
    let mut out = raw.clone();
    out.duration = if raw.duration.is_finite() {
        raw.duration.max(0.0)
    } else {
        0.0
    };
    out.mouse_real = raw.mouse_real.max(0);
    out.mouse_synth = if zero_synthetic {
        0
    } else {
        raw.mouse_synth.max(0)
    };
    out.key_real = raw.key_real.max(0);
    out.key_synth = if zero_synthetic {
        0
    } else {
        raw.key_synth.max(0)
    };
    out.mouse_ratio =
        synthetic_ratio(i64::from(out.mouse_real), i64::from(out.mouse_synth)) as f32;
    out.key_ratio = synthetic_ratio(i64::from(out.key_real), i64::from(out.key_synth)) as f32;
    if normalize_platform {
        let base = raw
            .platform
            .strip_suffix("-modded")
            .unwrap_or(raw.platform.as_str());
        out.platform = match base {
            "proton" => "proton".to_string(),
            _ => "windows".to_string(),
        };
    }
    out
}

/// Values produced by settlement meta fields are clamped into fixed bounds.
pub const MAX_CLEAR_TURN: i32 = 9999;
pub const MAX_DANTE_COUNT: i32 = 999;

pub fn sanitize_clear_turn(value: i32) -> i32 {
    value.clamp(0, MAX_CLEAR_TURN)
}

pub fn sanitize_dante_count(value: i32) -> i32 {
    value.clamp(0, MAX_DANTE_COUNT)
}

/// Token format accepted by the security audit log. Only short lowercase
/// identifier tokens are allowed; account names, tokens, raw keys and request
/// bodies can never be represented.
pub fn safe_audit_token(token: &str) -> Option<&'static str> {
    const ALLOWED: &[&str] = &[
        "apply",
        "pause",
        "stop",
        "hotkey_stop",
        "hotkey_registered",
        "hotkey_conflict",
        "hotkey_disabled",
        "hotkey_invalid",
        "hotkey_register_failed",
        "hotkey_thread_failed",
        "auto_pause",
        "input_auto",
        "input_manual",
        "input_off",
        "outbound_input",
        "outbound_battle",
        "outbound_settlement",
        "outbound_stage",
        "outbound_rpg",
        "outbound_other",
        "panel_check",
        "risk_blocked",
        "risk_caution",
        "security_changed",
        "security_restore_incomplete",
        "rejected",
    ];
    ALLOWED.iter().find(|t| **t == token).copied()
}

/// Security audit lines use the fixed token vocabulary above plus an ASCII
/// identifier; nothing else is written to disk. Returns `None` for anything
/// that is not an allow-listed token.
pub fn audit_token(token: &str) -> Option<&'static str> {
    if token.len() > 40
        || token.is_empty()
        || !token
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return None;
    }
    safe_audit_token(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_off_and_bounded() {
        let s = Security::default();
        assert!(!s.active());
        assert!(s.valid());
        assert!(s.enabled_ids().is_empty());
        assert!(serde_json::from_str::<Security>("{}").unwrap() == s);
        assert!(serde_json::from_str::<Security>(r#"{"extra":1}"#).is_err());
        let mut s = Security::default();
        s.input.mode = INPUT_MANUAL;
        s.input.mouse_real = MAX_COUNT;
        s.input.key_synth = 0;
        s.input.jitter = MAX_JITTER;
        assert!(s.valid() && s.active());
        s.input.mode = 3;
        assert!(!s.valid());
        s.input.mode = INPUT_MANUAL;
        s.input.mouse_real = MAX_COUNT + 1;
        assert!(!s.valid());
        s.input.mouse_real = 0;
        s.input.jitter = MAX_JITTER + 1;
        assert!(!s.valid());
        s.input.jitter = 0;
        s.outbound.battle_report = true;
        assert!(s.active());
        assert_eq!(s.enabled_ids(), vec!["X01", "X02-battle"]);
        s.outbound.stage = true;
        s.outbound.rpg = true;
        assert_eq!(
            s.enabled_ids(),
            vec!["X01", "X02-battle", "X02-stage", "X02-rpg"]
        );
        assert!(serde_json::from_str::<Outbound>(
            r#"{"input":false,"battleReport":false,"settlement":false,"stage":false,"rpg":false,"other":false}"#
        )
        .unwrap()
            == Outbound::default());
    }

    #[test]
    fn ratio_is_derived_from_counts_without_magic_clamp() {
        assert_eq!(synthetic_ratio(0, 0), 0.0);
        assert_eq!(synthetic_ratio(10, 0), 0.0);
        assert_eq!(synthetic_ratio(0, 10), 1.0);
        assert!((synthetic_ratio(1, 2) - 2.0 / 3.0).abs() < 1e-12);
        // 9/10 is 0.9 exactly; the old implementation rewrote this to 0.89.
        assert!((synthetic_ratio(1, 9) - 0.9).abs() < 1e-12);
        // Negative inputs are treated as zero rather than producing NaN.
        assert_eq!(synthetic_ratio(-5, 0), 0.0);
        assert_eq!(synthetic_ratio(-5, 5), 1.0);
    }

    #[test]
    fn manual_snapshot_is_monotonic_bounded_and_coherent() {
        let base = InputStats {
            mode: INPUT_MANUAL,
            mouse_real: 100,
            mouse_synth: 10,
            key_real: 20,
            key_synth: 0,
            jitter: 20,
        };
        let mut previous = manual_snapshot(&base, 0x1234_5678_9abc_def0, 0);
        assert_eq!(previous.mouse_real, 100);
        assert_eq!(previous.mouse_synth, 10);
        assert_eq!(previous.key_synth, 0);
        for w in 1..=70u64 {
            let now = manual_snapshot(&base, 0x1234_5678_9abc_def0, w);
            assert!(now.mouse_real >= previous.mouse_real, "window {w}");
            assert!(now.mouse_synth >= previous.mouse_synth, "window {w}");
            assert!(now.key_real >= previous.key_real, "window {w}");
            assert!(now.mouse_real <= 120);
            assert!(now.mouse_synth <= 12);
            assert!(now.key_real <= 24);
            assert_eq!(now.key_synth, 0);
            previous = now;
        }
        // The growth is not a constant offset (otherwise it is observable).
        let a = manual_snapshot(&base, 42, 1);
        let b = manual_snapshot(&base, 42, 2);
        assert_ne!(a.mouse_real - 100, b.mouse_real - 100);
        // jitter 0 keeps the base exactly.
        let plain = InputStats {
            jitter: 0,
            ..base
        };
        assert_eq!(manual_snapshot(&plain, 9, 40).mouse_real, 100);
    }

    #[test]
    fn analytics_normalisation_covers_fields() {
        let raw = AnalyticsFields {
            duration: f32::NAN,
            mouse_real: -4,
            mouse_synth: 7,
            mouse_ratio: 9.0,
            key_real: 3,
            key_synth: 2,
            key_ratio: -1.0,
            platform: "windows-modded".into(),
        };
        let clean = sanitize_analytics(&raw, true, true);
        assert_eq!(clean.duration, 0.0);
        assert_eq!((clean.mouse_real, clean.mouse_synth), (0, 0));
        assert_eq!(clean.mouse_ratio, 0.0);
        assert_eq!((clean.key_real, clean.key_synth), (3, 0));
        assert_eq!(clean.key_ratio, 0.0);
        assert_eq!(clean.platform, "windows");
        let keep = sanitize_analytics(
            &AnalyticsFields {
                duration: 12.5,
                mouse_real: 1,
                mouse_synth: 2,
                mouse_ratio: 0.0,
                key_real: 0,
                key_synth: 0,
                key_ratio: 0.0,
                platform: "proton-modded".into(),
            },
            false,
            true,
        );
        assert_eq!(keep.duration, 12.5);
        assert_eq!(keep.mouse_synth, 2);
        assert!((keep.mouse_ratio as f64 - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(keep.platform, "proton");
        assert_eq!(sanitize_clear_turn(-3), 0);
        assert_eq!(sanitize_clear_turn(100000), MAX_CLEAR_TURN);
        assert_eq!(sanitize_dante_count(-1), 0);
        assert_eq!(sanitize_dante_count(10000), MAX_DANTE_COUNT);
    }

    #[test]
    fn coverage_baseline_lists_every_modification_item() {
        let doc: serde_json::Value =
            serde_json::from_str(include_str!("../data/security.json")).unwrap();
        let coverage = doc["coverage"].as_array().expect("coverage array");
        let ids: std::collections::HashSet<&str> = coverage
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        for n in 1..=25 {
            assert!(ids.contains(format!("M{n:02}").as_str()));
        }
        for id in [
            "A03", "A04", "A05", "A06", "A07", "A08", "A10", "A11", "A12", "A14", "A17", "A18",
            "A19", "A20", "A21", "A24", "A25", "A27", "A28", "A29", "A30", "A31", "A32", "A33",
            "A34", "B01", "B02", "B03", "B04", "B05", "B06", "B07", "B08", "B09", "B10", "B11",
            "B12", "B13", "B17", "B18", "B19", "B21", "B24", "X01", "X02", "X03",
        ] {
            assert!(ids.contains(id), "missing {id}");
        }
        for row in coverage {
            assert!(matches!(
                row["status"].as_str(),
                Some("covered" | "partial" | "none" | "na")
            ));
            assert!(!row["item"].as_str().unwrap_or("").is_empty());
        }
        assert_eq!(doc["domains"].as_array().unwrap().len(), 6);
        // The domain keys must match the serde field names of `Outbound` and
        // the six switches must all exist.
        let keys: Vec<&str> = doc["domains"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|d| d["key"].as_str())
            .collect();
        assert_eq!(
            keys,
            vec!["input", "battleReport", "settlement", "stage", "rpg", "other"]
        );
        let ids: Vec<&str> = doc["domains"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|d| d["id"].as_str())
            .collect();
        assert_eq!(
            ids,
            vec![
                "X02-in",
                "X02-battle",
                "X02-settle",
                "X02-stage",
                "X02-rpg",
                "X02-other"
            ]
        );
        // The battle-report domain no longer suppresses uploads.
        let battle = doc["domains"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["key"] == "battleReport")
            .unwrap();
        assert!(!battle["detail"].as_str().unwrap().contains("跳过"));
        // Every modification row must mention at least one X02 domain or
        // explicitly say no field applies.
        for row in coverage {
            let item = row["item"].as_str().unwrap();
            assert!(
                item.contains("X02") || item == "none" || item == "无适用字段" || item.contains("X01"),
                "row {:?} item {item}",
                row["id"]
            );
        }
    }

    #[test]
    fn audit_tokens_never_carry_private_fields() {
        assert_eq!(audit_token("input_auto"), Some("input_auto"));
        assert_eq!(audit_token("hotkey_stop"), Some("hotkey_stop"));
        for bad in [
            "",
            "token=abc",
            "account:123",
            "raw_key",
            "body",
            "request_body",
            "line\nnew",
            "用户",
            "INPUT_AUTO",
        ] {
            assert_eq!(audit_token(bad), None, "{bad}");
        }
    }
}
