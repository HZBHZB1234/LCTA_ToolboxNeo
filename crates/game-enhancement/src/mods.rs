//! Real gameplay modification options (M01–M25 and the self-implemented A/B
//! modification set). Every field is bounded here; the native host re-checks
//! the same ranges before touching game state. Disabled/absent means "leave
//! the game alone"; `Mods::default()` is the full restore state.
use serde::{Deserialize, Serialize};

pub const MAX_TIME_SCALE: u16 = 1000; // 10.0x expressed in 1/100 units
pub const MIN_TIME_SCALE: u16 = 50; // 0.5x
pub const MAX_BONUS: i16 = 1000;
pub const MAX_DAMAGE_PERCENT: u32 = 100_000;
pub const MAX_RPG_SPEED: u16 = 2000; // 20x
pub const MAX_AUTO_SUBMIT_MS: u16 = 5000;

pub const MAX_ACTION_NAME: usize = 48;

/// One-shot commands. Sent as `mods.action` on an Apply frame and executed
/// once per distinct `id`. The frontend clears the action on the next Apply.
/// `Action` is `Copy` (fixed-size ASCII name) so `Options` stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: u32,
    pub kind: ActionKind,
    pub target: i32,
    pub value: i32,
    pub turn: i32,
    pub mode: u8,
    name: [u8; MAX_ACTION_NAME],
}

impl Action {
    pub fn new(id: u32, kind: ActionKind) -> Self {
        Self {
            id,
            kind,
            target: 0,
            value: 0,
            turn: 0,
            mode: 0,
            name: [0; MAX_ACTION_NAME],
        }
    }
    pub fn name(&self) -> &str {
        let len = self
            .name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(MAX_ACTION_NAME);
        std::str::from_utf8(&self.name[..len]).unwrap_or("")
    }
    pub fn with_name(mut self, text: &str) -> Self {
        self.set_name(text);
        self
    }
    pub fn set_name(&mut self, text: &str) -> bool {
        let bytes = text.as_bytes();
        if bytes.len() > MAX_ACTION_NAME || !text.is_ascii() {
            return false;
        }
        self.name = [0; MAX_ACTION_NAME];
        self.name[..bytes.len()].copy_from_slice(bytes);
        true
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ActionRepr {
    id: u32,
    kind: ActionKind,
    #[serde(default)]
    target: i32,
    #[serde(default)]
    value: i32,
    #[serde(default)]
    turn: i32,
    #[serde(default)]
    mode: u8,
    #[serde(default)]
    name: String,
}

impl Serialize for Action {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ActionRepr {
            id: self.id,
            kind: self.kind,
            target: self.target,
            value: self.value,
            turn: self.turn,
            mode: self.mode,
            name: self.name().to_string(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Action {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = ActionRepr::deserialize(deserializer)?;
        let mut action = Action::new(repr.id, repr.kind);
        action.target = repr.target;
        action.value = repr.value;
        action.turn = repr.turn;
        action.mode = repr.mode;
        if !action.set_name(&repr.name) {
            return Err(serde::de::Error::custom("invalid action name"));
        }
        Ok(action)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActionKind {
    /// M13: arm the next damaging hit on an enemy to leave `value` HP.
    EnemyHp,
    /// M08: restore current friendly units to full HP.
    HealAll,
    /// M10 / B03: set SP of selected (0), all allies (-1) or one instance id.
    SetSp,
    /// M17: set Dante ability remaining count.
    SetDante,
    /// A10: set HP to a percentage (1–100) of max HP.
    UnitHp,
    /// A17: restore HP and SP (target 0 selected, -1 allies, -2 all units).
    FullRestore,
    /// A18: add shield points.
    AddShield,
    /// A19: adjust unit speed.
    AddSpeed,
    /// A20: recover stagger sections.
    CureStagger,
    /// A21: trigger the death flow on the target unit.
    KillTarget,
    /// A07: trigger the death flow on every live enemy.
    ClearEnemies,
    /// A24: add a buff by enum name with stack / turn / active round.
    AddBuff,
    /// A25: remove one buff by enum name.
    RemoveBuff,
    /// A25: clear every buff of the target.
    ClearBuffs,
    /// A31: submit the current command through StageController.
    Submit,
    /// M19: restore every RPG runtime character to full HP.
    RpgRestore,
    /// M20: set current + max HP of every RPG runtime character.
    RpgSetHp,
    /// M23: top up owned RPG item stacks to their max stack.
    RpgFill,
    /// A27: set the local count of one item id.
    SetItem,
    /// A28: set the local lunacy display count.
    SetLunacy,
}

impl ActionKind {
    pub fn name(self) -> &'static str {
        match self {
            ActionKind::EnemyHp => "enemy_hp",
            ActionKind::HealAll => "heal_all",
            ActionKind::SetSp => "set_sp",
            ActionKind::SetDante => "set_dante",
            ActionKind::UnitHp => "unit_hp",
            ActionKind::FullRestore => "full_restore",
            ActionKind::AddShield => "add_shield",
            ActionKind::AddSpeed => "add_speed",
            ActionKind::CureStagger => "cure_stagger",
            ActionKind::KillTarget => "kill_target",
            ActionKind::ClearEnemies => "clear_enemies",
            ActionKind::AddBuff => "add_buff",
            ActionKind::RemoveBuff => "remove_buff",
            ActionKind::ClearBuffs => "clear_buffs",
            ActionKind::Submit => "submit",
            ActionKind::RpgRestore => "rpg_restore",
            ActionKind::RpgSetHp => "rpg_set_hp",
            ActionKind::RpgFill => "rpg_fill",
            ActionKind::SetItem => "set_item",
            ActionKind::SetLunacy => "set_lunacy",
        }
    }
}

impl Action {
    pub fn valid(&self) -> bool {
        if self.id == 0 || !(-2..=999_999_999).contains(&self.target) {
            return false;
        }
        if !self.name.is_ascii() {
            return false;
        }
        let target_ok = |allow_all_enemy: bool| {
            self.target >= 0
                || self.target == -1
                || (allow_all_enemy && self.target == -2)
        };
        match self.kind {
            ActionKind::EnemyHp => (0..=999_999).contains(&self.value),
            ActionKind::HealAll | ActionKind::RpgRestore | ActionKind::RpgFill
            | ActionKind::Submit | ActionKind::ClearEnemies => true,
            ActionKind::SetSp => {
                target_ok(true) && (-45..=45).contains(&self.value) && self.target != -2
            }
            ActionKind::SetDante => (0..=99).contains(&self.value),
            ActionKind::UnitHp => {
                target_ok(false) && (1..=100).contains(&self.value)
            }
            ActionKind::FullRestore => target_ok(true),
            ActionKind::AddShield => target_ok(false) && (1..=9999).contains(&self.value),
            ActionKind::AddSpeed => target_ok(false) && (-10..=10).contains(&self.value),
            ActionKind::CureStagger | ActionKind::KillTarget => target_ok(true),
            ActionKind::AddBuff => {
                target_ok(false)
                    && !self.name().is_empty()
                    && (0..=999).contains(&self.value)
                    && (0..=999).contains(&self.turn)
                    && self.mode <= 99
            }
            ActionKind::RemoveBuff => target_ok(true) && !self.name().is_empty(),
            ActionKind::ClearBuffs => target_ok(true),
            ActionKind::RpgSetHp => (1..=99_999_999).contains(&self.value),
            ActionKind::SetItem => {
                (1..=999_999).contains(&self.target) && (0..=9_999_999).contains(&self.value)
            }
            ActionKind::SetLunacy => (0..=9_999_999).contains(&self.value),
        }
    }
    /// Primary feature id used for the receipt row.
    pub fn receipt_id(&self) -> &'static str {
        match self.kind {
            ActionKind::EnemyHp => "M13",
            ActionKind::HealAll => "M08",
            ActionKind::SetSp => "M10",
            ActionKind::SetDante => "M17",
            ActionKind::UnitHp => "A10",
            ActionKind::FullRestore => "A17",
            ActionKind::AddShield => "A18",
            ActionKind::AddSpeed => "A19",
            ActionKind::CureStagger => "A20",
            ActionKind::KillTarget => "A21",
            ActionKind::ClearEnemies => "A07",
            ActionKind::AddBuff => "A24",
            ActionKind::RemoveBuff | ActionKind::ClearBuffs => "A25",
            ActionKind::Submit => "A31",
            ActionKind::RpgRestore => "M19",
            ActionKind::RpgSetHp => "M20",
            ActionKind::RpgFill => "M23",
            ActionKind::SetItem => "A27",
            ActionKind::SetLunacy => "A28",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Mods {
    /// M01 story auto skip.
    pub story_skip: bool,
    /// M02 / A08 global time scale in 1/100 units; 0 or 100 disables.
    pub time_scale: u16,
    /// M03 delta applied to the two expected-damage/parry calculations.
    pub paralyze_fix: Option<i16>,
    /// M04 / A03 outgoing damage percent (100 = unchanged).
    pub damage_dealt: Option<u32>,
    /// M05 / A04 incoming damage percent (100 = unchanged).
    pub damage_taken: Option<u32>,
    /// M06 / B01: 0 automatic, 1 HP settlement layer, 2 armor layer.
    pub damage_layer: u8,
    /// M07 / A05 friendly HP protection (ChangeHp + Die).
    pub ally_protect: bool,
    /// M09 / B02 SP consumption protection.
    pub sp_protect: bool,
    /// A12 keep SP at maximum.
    pub sanity_lock: bool,
    /// M11 / B04 clash adder bonus.
    pub clash_bonus: Option<i16>,
    /// M12 / B05 coin scale adder bonus.
    pub coin_bonus: Option<i16>,
    /// M14 / A06 lethal on the next supported damage after the hit.
    pub kill_on_hit: bool,
    /// M15 / B06 enemies die on entry.
    pub spawn_kill: bool,
    /// M16 / B07 Dante ability count is kept available.
    pub dante_keep: bool,
    /// M18 auto battle using the win-rate selector chain.
    pub auto_battle: bool,
    /// M25 / B13 all UI skins reported as owned.
    pub unlock_skins: bool,
    /// A11 coin orientation: 0 off, 1 heads, 2 tails.
    pub coin_fix: u8,
    /// M21 RPG additional attack power returned by the attack resolver.
    pub rpg_attack_add: Option<i32>,
    /// M22 / B10 RPG resolved attack power override.
    pub rpg_attack_set: Option<i32>,
    /// M24 / B12 RPG exploration speed in percent (100 = normal).
    pub rpg_speed: Option<u16>,
    /// A29 auto submit delay in ms; `Some` enables it.
    pub auto_submit: Option<u16>,
    /// A30 point available player slots at the first live enemy.
    pub auto_target: bool,
    /// One-shot command; see `Action`.
    pub action: Option<Action>,
}

impl Mods {
    pub fn valid(&self) -> bool {
        (self.time_scale == 0 || (MIN_TIME_SCALE..=MAX_TIME_SCALE).contains(&self.time_scale))
            && self
                .paralyze_fix
                .is_none_or(|v| (-20..=20).contains(&v))
            && self
                .damage_dealt
                .is_none_or(|v| (1..=MAX_DAMAGE_PERCENT).contains(&v))
            && self
                .damage_taken
                .is_none_or(|v| v <= MAX_DAMAGE_PERCENT)
            && self.damage_layer <= 2
            && self
                .clash_bonus
                .is_none_or(|v| (-MAX_BONUS..=MAX_BONUS).contains(&v))
            && self
                .coin_bonus
                .is_none_or(|v| (-MAX_BONUS..=MAX_BONUS).contains(&v))
            && self.coin_fix <= 2
            && self
                .rpg_attack_add
                .is_none_or(|v| (0..=999_999).contains(&v))
            && self
                .rpg_attack_set
                .is_none_or(|v| (1..=99_999_999).contains(&v))
            && self
                .rpg_speed
                .is_none_or(|v| (10..=MAX_RPG_SPEED).contains(&v))
            && self
                .auto_submit
                .is_none_or(|v| v <= MAX_AUTO_SUBMIT_MS)
            && self.action.as_ref().is_none_or(Action::valid)
    }
    /// True when any continuous option is enabled.
    pub fn active(&self) -> bool {
        self.story_skip
            || (self.time_scale != 0 && self.time_scale != 100)
            || self.paralyze_fix.is_some()
            || self.damage_dealt.is_some()
            || self.damage_taken.is_some()
            || self.damage_layer != 0
            || self.ally_protect
            || self.sp_protect
            || self.sanity_lock
            || self.clash_bonus.is_some()
            || self.coin_bonus.is_some()
            || self.kill_on_hit
            || self.spawn_kill
            || self.dante_keep
            || self.auto_battle
            || self.unlock_skins
            || self.coin_fix != 0
            || self.rpg_attack_add.is_some()
            || self.rpg_attack_set.is_some()
            || self.rpg_speed.is_some()
            || self.auto_submit.is_some()
            || self.auto_target
    }
    /// Feature ids that have a live control (for receipt reporting/UI).
    pub fn enabled_ids(&self) -> Vec<&'static str> {
        let mut ids = Vec::new();
        let mut push = |on: bool, id: &'static str| {
            if on {
                ids.push(id)
            }
        };
        push(self.story_skip, "M01");
        push(self.time_scale != 0 && self.time_scale != 100, "M02");
        push(self.paralyze_fix.is_some(), "M03");
        push(self.damage_dealt.is_some(), "M04");
        push(self.damage_taken.is_some(), "M05");
        push(self.damage_layer != 0, "M06");
        push(self.ally_protect, "M07");
        push(self.sp_protect, "M09");
        push(self.sanity_lock, "A12");
        push(self.clash_bonus.is_some(), "M11");
        push(self.coin_bonus.is_some(), "M12");
        push(self.kill_on_hit, "M14");
        push(self.spawn_kill, "M15");
        push(self.dante_keep, "M16");
        push(self.auto_battle, "M18");
        push(self.unlock_skins, "M25");
        push(self.coin_fix != 0, "A11");
        push(self.rpg_attack_add.is_some(), "M21");
        push(self.rpg_attack_set.is_some(), "M22");
        push(self.rpg_speed.is_some(), "M24");
        push(self.auto_submit.is_some() || self.auto_target, "A29");
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_fully_disabled_and_valid() {
        let m = Mods::default();
        assert!(m.valid());
        assert!(!m.active());
        assert!(m.enabled_ids().is_empty());
        assert!(serde_json::from_str::<Mods>("{}").unwrap() == m);
        // Unknown fields are rejected.
        assert!(serde_json::from_str::<Mods>(r#"{"extra":1}"#).is_err());
    }

    #[test]
    fn bounds_are_enforced() {
        let mut m = Mods {
            time_scale: 1000,
            paralyze_fix: Some(-20),
            damage_dealt: Some(100_000),
            damage_taken: Some(0),
            clash_bonus: Some(1000),
            coin_bonus: Some(-1000),
            rpg_attack_add: Some(999_999),
            rpg_attack_set: Some(99_999_999),
            rpg_speed: Some(2000),
            auto_submit: Some(5000),
            coin_fix: 2,
            damage_layer: 2,
            ..Default::default()
        };
        assert!(m.valid());
        assert!(m.active());
        for bad in [
            Mods { time_scale: 49, ..m },
            Mods { time_scale: 1001, ..m },
            Mods { paralyze_fix: Some(21), ..m },
            Mods { damage_dealt: Some(0), ..m },
            Mods { damage_dealt: Some(100_001), ..m },
            Mods { damage_taken: Some(100_001), ..m },
            Mods { damage_layer: 3, ..m },
            Mods { clash_bonus: Some(1001), ..m },
            Mods { coin_bonus: Some(-1001), ..m },
            Mods { coin_fix: 3, ..m },
            Mods { rpg_attack_add: Some(-1), ..m },
            Mods { rpg_attack_set: Some(0), ..m },
            Mods { rpg_speed: Some(9), ..m },
            Mods { rpg_speed: Some(2001), ..m },
            Mods { auto_submit: Some(5001), ..m },
        ] {
            assert!(!bad.valid(), "{bad:?}");
        }
        m.time_scale = 100;
        assert!(!m.active() || m.damage_dealt.is_some());
        assert_eq!(Mods { time_scale: 100, ..Default::default() }.enabled_ids(), Vec::<&str>::new());
    }

    #[test]
    fn action_validation_and_receipts() {
        let ok = |kind, target, value, name: &str| {
            let mut action = Action::new(1, kind);
            action.target = target;
            action.value = value;
            action.turn = 1;
            // Invalid names (non-ascii / too long) stay empty and fail validation.
            let _ = action.set_name(name);
            action
        };
        assert!(ok(ActionKind::EnemyHp, 0, 0, "").valid());
        assert!(!ok(ActionKind::EnemyHp, 0, -1, "").valid());
        assert!(ok(ActionKind::SetSp, -1, 45, "").valid());
        assert!(!ok(ActionKind::SetSp, 0, 46, "").valid());
        assert!(!ok(ActionKind::SetSp, -2, 0, "").valid());
        assert!(ok(ActionKind::UnitHp, 0, 100, "").valid());
        assert!(!ok(ActionKind::UnitHp, 0, 0, "").valid());
        assert!(ok(ActionKind::FullRestore, -2, 0, "").valid());
        assert!(ok(ActionKind::AddBuff, 0, 999, "Agility").valid());
        assert!(!ok(ActionKind::AddBuff, 0, 1, "").valid());
        assert!(!ok(ActionKind::AddBuff, 0, 1, "非ascii").valid());
        assert!(!ok(ActionKind::SetItem, 0, 1, "").valid());
        assert!(ok(ActionKind::SetItem, 7, 999, "").valid());
        assert!(ok(ActionKind::SetLunacy, 0, 9_999_999, "").valid());
        assert_eq!(ok(ActionKind::ClearBuffs, 0, 0, "").receipt_id(), "A25");
        assert_eq!(ok(ActionKind::Submit, 0, 0, "").receipt_id(), "A31");
        let mut a = ok(ActionKind::ClearBuffs, 0, 0, "");
        a.id = 0;
        assert!(!a.valid());
        // Action round-trips through Mods JSON.
        let mut m = Mods::default();
        m.action = Some(ok(ActionKind::HealAll, 0, 0, ""));
        let json = serde_json::to_string(&m).unwrap();
        let back: Mods = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
        assert!(back.valid());
    }
}
