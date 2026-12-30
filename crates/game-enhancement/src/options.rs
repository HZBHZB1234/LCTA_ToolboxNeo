use crate::Action;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    /// Wire path, e.g. "mods.M02.value" or "actions[0].turns".
    pub field: String,
    pub message: String,
}

impl FieldError {
    pub(crate) fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}

pub(crate) fn check_range(
    errors: &mut Vec<FieldError>,
    field: impl Into<String>,
    value: i32,
    min: i32,
    max: i32,
) {
    if !(min..=max).contains(&value) {
        errors.push(FieldError::new(
            field,
            format!("请输入 {min} 至 {max} 之间的整数"),
        ));
    }
}

// A missing key leaves the feature untouched. A present key must decode as T,
// so only an optional setting (E04) accepts an explicit null.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(de: D) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

// Keep the saved setting, its wire ID and its sparse draft in lockstep.
macro_rules! option_group {
    ($group:ident, $draft:ident { $($id:literal => $key:ident: $ty:ty = $default:expr),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $group {
            $(#[serde(rename = $id)] pub $key: $ty,)+
        }

        impl Default for $group {
            fn default() -> Self {
                Self { $($key: $default,)+ }
            }
        }

        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $draft {
            $(
                #[serde(rename = $id, default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
                pub $key: Option<$ty>,
            )+
        }

        impl $group {
            fn merged(&self, draft: &$draft) -> Self {
                Self { $($key: draft.$key.unwrap_or(self.$key),)+ }
            }
        }

        impl From<$group> for $draft {
            fn from(group: $group) -> Self {
                Self { $($key: Some(group.$key),)+ }
            }
        }
    };
}

/// Initial E04 value when the user enables zoom scaling.
pub const SKILL_ZOOM_ON_PERCENT: i32 = 60;

/// E07 flags are true for hidden groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HiddenGroups {
    pub hud: bool,
    pub status: bool,
    pub clash: bool,
    pub total_damage: bool,
    pub presentation_frame: bool,
}

option_group!(DisplayOptions, DisplayDraft {
    "E01" => precise_win_rate: bool = false,
    "E02" => shake_percent: i32 = 100,
    "E03" => lock_skill_zoom: bool = false,
    "E04" => skill_zoom_percent: Option<i32> = None,
    "E07" => hidden: HiddenGroups = HiddenGroups::default(),
    "E08" => unlock_auto_fps: bool = false,
    "M01" => auto_skip_story: bool = false,
});

/// Disabling a numeric mod preserves the value to use when re-enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumberOption {
    pub enabled: bool,
    pub value: i32,
}

impl NumberOption {
    pub const fn disabled(value: i32) -> Self {
        Self {
            enabled: false,
            value,
        }
    }
}

macro_rules! numeric_select {
    ($name:ident { $($variant:ident = $number:literal),+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(try_from = "u8", into = "u8")]
        #[repr(u8)]
        pub enum $name { $($variant = $number,)+ }

        impl From<$name> for u8 {
            fn from(value: $name) -> Self { value as u8 }
        }

        impl TryFrom<u8> for $name {
            type Error = &'static str;

            fn try_from(value: u8) -> Result<Self, Self::Error> {
                match value {
                    $($number => Ok(Self::$variant),)+
                    _ => Err("无效的选项值"),
                }
            }
        }
    };
}

numeric_select!(DamageLayer { Auto = 0, Health = 1, Armor = 2 });
numeric_select!(CoinFace { Off = 0, Heads = 1, Tails = 2 });

option_group!(ModsOptions, ModsDraft {
    "M02" => speed: NumberOption = NumberOption::disabled(100),
    "M04" => damage_dealt: NumberOption = NumberOption::disabled(200),
    "M05" => damage_taken: NumberOption = NumberOption::disabled(50),
    "M06" => damage_layer: DamageLayer = DamageLayer::Auto,
    "M07" => protect_hp: bool = false,
    "M09" => protect_sp: bool = false,
    "M11" => clash_bonus: NumberOption = NumberOption::disabled(0),
    "M12" => coin_bonus: NumberOption = NumberOption::disabled(0),
    "M14" => lethal_damage: bool = false,
    "M15" => kill_on_spawn: bool = false,
    "M16" => preserve_saplings: bool = false,
    "M18" => auto_battle: bool = false,
    "M21" => rpg_attack_bonus: NumberOption = NumberOption::disabled(10),
    "M22" => rpg_attack_override: NumberOption = NumberOption::disabled(50),
    "M24" => rpg_move_speed: NumberOption = NumberOption::disabled(200),
    "M25" => unlock_skins: bool = false,
    "A11" => coin_face: CoinFace = CoinFace::Off,
    "A12" => max_sanity: bool = false,
    "A29" => auto_submit: NumberOption = NumberOption::disabled(300),
    "A30" => auto_target: bool = false,
});

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub enum X01Mode {
    #[default]
    Off,
    Auto,
    Manual {
        counts: [u32; 4],
        window_ms: u32,
        jitter_ms: u32,
    },
}

option_group!(SecurityOptions, SecurityDraft {
    "X01" => x01: X01Mode = X01Mode::Off,
    "X02-in" => x02_in: bool = false,
    "X02-battle" => x02_battle: bool = false,
    "X02-settle" => x02_settle: bool = false,
    "X02-stage" => x02_stage: bool = false,
    "X02-rpg" => x02_rpg: bool = false,
    "X02-other" => x02_other: bool = false,
});

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub display: DisplayOptions,
    pub mods: ModsOptions,
    pub security: SecurityOptions,
}

/// Each supplied feature replaces its entire value. Omitted IDs are unchanged.
/// For E04, use `Some(None)` (JSON null) to disable scaling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OptionsDraft {
    pub display: DisplayDraft,
    pub mods: ModsDraft,
    pub security: SecurityDraft,
}

impl From<Options> for OptionsDraft {
    fn from(options: Options) -> Self {
        Self {
            display: options.display.into(),
            mods: options.mods.into(),
            security: options.security.into(),
        }
    }
}

/// Check all stored values, including those of currently disabled controls.
pub fn validate(options: &Options) -> Vec<FieldError> {
    let mut errors = Vec::new();
    let display = &options.display;
    check_range(&mut errors, "display.E02", display.shake_percent, 0, 100);
    if let Some(value) = display.skill_zoom_percent {
        check_range(&mut errors, "display.E04", value, 0, 150);
    }

    let mods = &options.mods;
    for (field, setting, min, max) in [
        ("mods.M02.value", mods.speed, 50, 2000),
        ("mods.M04.value", mods.damage_dealt, 1, 100_000),
        ("mods.M05.value", mods.damage_taken, 0, 100_000),
        ("mods.M11.value", mods.clash_bonus, -1000, 1000),
        ("mods.M12.value", mods.coin_bonus, -1000, 1000),
        ("mods.M21.value", mods.rpg_attack_bonus, 0, 999_999),
        ("mods.M22.value", mods.rpg_attack_override, 1, 99_999_999),
        ("mods.M24.value", mods.rpg_move_speed, 10, 2000),
        ("mods.A29.value", mods.auto_submit, 0, 5000),
    ] {
        check_range(&mut errors, field, setting.value, min, max);
    }
    if mods.damage_layer == DamageLayer::Armor {
        errors.push(FieldError::new(
            "mods.M06",
            "暂不支持护甲层，请选择自动或生命结算",
        ));
    }
    errors
}

impl Options {
    fn merged(&self, draft: &OptionsDraft) -> Self {
        Self {
            display: self.display.merged(&draft.display),
            mods: self.mods.merged(&draft.mods),
            security: self.security.merged(&draft.security),
        }
    }

    /// Validate a proposed save without changing the active generation.
    pub fn merge_draft(&self, draft: &OptionsDraft) -> Result<Self, Vec<FieldError>> {
        let next = self.merged(draft);
        let errors = validate(&next);
        if errors.is_empty() {
            Ok(next)
        } else {
            Err(errors)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyRequest {
    pub generation: u64,
    /// Required for changes to mods or security and for any one-shot action.
    /// This consent is never carried over to another generation.
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub draft: OptionsDraft,
    #[serde(default)]
    pub actions: Vec<Action>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveOptions {
    pub generation: u64,
    pub options: Options,
}

impl ActiveOptions {
    /// Commit atomically. Only the caller of a successful apply receives actions.
    /// Generations start at one and strictly increase, including action-only batches.
    pub fn apply(&mut self, request: ApplyRequest) -> Result<Vec<Action>, Vec<FieldError>> {
        let next = self.options.merged(&request.draft);
        let mut errors = validate(&next);
        for (index, action) in request.actions.iter().enumerate() {
            action.validate_at(index, &mut errors);
        }
        if request.generation <= self.generation {
            errors.push(FieldError::new(
                "generation",
                "应用版本已过期，请刷新后重试",
            ));
        }
        if !request.confirmed
            && (next.mods != self.options.mods
                || next.security != self.options.security
                || !request.actions.is_empty())
        {
            errors.push(FieldError::new("confirmed", "请确认本次修改、安全项或动作"));
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        self.options = next;
        self.generation = request.generation;
        Ok(request.actions)
    }
}
