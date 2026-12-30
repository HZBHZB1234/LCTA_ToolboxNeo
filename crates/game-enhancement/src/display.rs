//! Session-only presentation controls. The offline C ABI has no extension bits.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Features {
    pub lock_zoom: bool,
    /// None means disabled, 100 is the identity.
    pub zoom_percent: Option<u8>,
    pub combine: bool,
    pub shop: bool,
    pub hud: u8,
    pub auto_fps: bool,
    pub units: bool,
    pub markers: u8,
    pub minimap: bool,
    pub battle: bool,
    pub cards: bool,
    pub buffs: bool,
    pub keywords: bool,
    pub keyword_filter: [u8; 32],
    pub inventory: bool,
    pub exploration: bool,
}
impl Features {
    pub fn valid(self) -> bool {
        self.keyword_filter
            .iter()
            .all(|c| *c == 0 || c.is_ascii_alphanumeric() || *c == b'_')
            && !(self.lock_zoom && self.zoom_percent.is_some())
            && self.zoom_percent.unwrap_or(100) <= 150
            && self.hud <= 31
            && self.markers <= 31
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receipt {
    pub hits: u32,
    pub error: Option<String>,
    /// Optional bounded result value (affected units, read-back value…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<i32>,
}

/// Read-back summary for real modification features. Never contains game
/// business payloads, only bounded counters and the last status code.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModStatus {
    /// Current `Time.timeScale` read-back ×100 (0 when unknown).
    #[serde(default)]
    pub time_scale: i32,
    /// Instance id of the unit shown in the information panel, 0 when none.
    #[serde(default)]
    pub selected_unit: i32,
    #[serde(default)]
    pub allies: i32,
    #[serde(default)]
    pub enemies: i32,
    /// Last action result code, e.g. `heal_all:2`.
    #[serde(default)]
    pub note: String,
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Panel {
    pub gift: Option<Gift>,
    pub unit: Option<Unit>,
    pub turn: Option<i32>,
    pub buffs: Vec<Buff>,
    pub keywords: Vec<String>,
    pub inventory: Vec<(i32, i32)>,
    pub exploration: Option<String>,
    pub map: Vec<Point>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
    pub kind: u8,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gift {
    pub shop: bool,
    pub name: String,
    pub tier: i32,
    pub level: i32,
    pub description: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub id: i32,
    pub faction: i32,
    pub hp: i32,
    pub max_hp: i32,
    pub sp: i32,
    pub max_sp: i32,
    pub shield: Option<i32>,
    pub speed: Option<i32>,
    pub age_ms: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buff {
    pub name: String,
    pub stack: i32,
    pub turn: i32,
}

/// Read-back summary for the security modules. Only bounded counters and
/// mode flags; never game payloads, raw input or request bodies.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SecurityStatus {
    /// Active input-statistics mode (0 off, 1 auto, 2 manual) and whether the
    /// native getters were installed successfully.
    #[serde(default)]
    pub input_mode: u8,
    #[serde(default)]
    pub input_ready: bool,
    /// Last coherent snapshot exposed by the manual engine (bounded counts).
    #[serde(default)]
    pub mouse_real: i64,
    #[serde(default)]
    pub mouse_synth: i64,
    #[serde(default)]
    pub key_real: i64,
    #[serde(default)]
    pub key_synth: i64,
    #[serde(default)]
    pub jitter: u8,
    /// Outbound domain switches currently bound (mirrors Options).
    #[serde(default)]
    pub outbound_input: bool,
    #[serde(default)]
    pub outbound_battle: bool,
    #[serde(default)]
    pub outbound_settlement: bool,
    #[serde(default)]
    pub outbound_stage: bool,
    #[serde(default)]
    pub outbound_rpg: bool,
    #[serde(default)]
    pub outbound_other: bool,
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feedback {
    pub receipts: BTreeMap<String, Receipt>,
    pub panel: Panel,
    #[serde(default)]
    pub mods: ModStatus,
    #[serde(default)]
    pub security: SecurityStatus,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_and_exclusive_zoom() {
        let mut f = Features::default();
        assert!(f.valid());
        f.zoom_percent = Some(151);
        assert!(!f.valid());
        f.zoom_percent = Some(100);
        f.lock_zoom = true;
        assert!(!f.valid());
        f.zoom_percent = None;
        f.hud = 32;
        assert!(!f.valid());
        f.hud = 31;
        f.markers = 32;
        assert!(!f.valid());
    }
}
