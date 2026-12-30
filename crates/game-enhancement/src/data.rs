use crate::{ModId, SecurityId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDescriptor {
    /// Wire key for a persistent setting or the tag of a one-shot action.
    pub id: ModId,
    /// Descriptive name for the UI. Use `id` in option drafts.
    pub key: String,
    pub title: String,
    pub group: String,
    pub risk: String,
    #[serde(flatten)]
    pub control: ModControl,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum ModControl {
    Switch {
        default: bool,
    },
    Number {
        min: i32,
        max: i32,
        default: i32,
        #[serde(skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        presets: Vec<i32>,
    },
    Select {
        default: u8,
        choices: Vec<Choice>,
    },
    Action {
        target: Option<TargetKind>,
        params: Vec<Parameter>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: u8,
    pub title: String,
    pub supported: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Ally,
    AllyOrTeam,
    Any,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    pub key: String,
    pub title: String,
    #[serde(flatten)]
    pub input: ParameterInput,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum ParameterInput {
    Number { min: i32, max: i32, default: i32 },
    Text { allow_empty: bool, default: String },
}

pub fn load_mods() -> serde_json::Result<Vec<ModDescriptor>> {
    let mods: Vec<ModDescriptor> = serde_json::from_str(include_str!("../data/mods.json"))?;
    validate_mods(&mods).map_err(serde::de::Error::custom)?;
    Ok(mods)
}

pub fn validate_mods(mods: &[ModDescriptor]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    let mut keys = BTreeSet::new();
    for item in mods {
        let id = item.id;
        if !ids.insert(id) || !keys.insert(&item.key) {
            return Err(format!("{id:?} 的 ID 或键名重复"));
        }
        if [&item.key, &item.title, &item.group, &item.risk]
            .iter()
            .any(|s| s.trim().is_empty())
        {
            return Err(format!("{id:?} 缺少描述信息"));
        }
        if !valid_control(id, &item.control) {
            return Err(format!("{id:?} 的控件、范围或参数无效"));
        }
    }
    for id in ModId::ALL {
        if !ids.contains(id) {
            return Err(format!("缺少修改项 {id:?}"));
        }
    }
    Ok(())
}

fn valid_control(id: ModId, control: &ModControl) -> bool {
    use ModId::*;
    match (id, control) {
        (M07 | M09 | M14 | M15 | M16 | M18 | M25 | A12 | A30, ModControl::Switch { default }) => {
            !default
        }
        (
            M02 | M04 | M05 | M11 | M12 | M21 | M22 | M24 | A29,
            ModControl::Number {
                min,
                max,
                default,
                presets,
                ..
            },
        ) => {
            let range = *min..=*max;
            range.contains(default)
                && presets.iter().all(|n| range.contains(n))
                && presets.iter().collect::<BTreeSet<_>>().len() == presets.len()
        }
        (M06 | A11, ModControl::Select { default, choices }) => {
            *default == 0
                && choices.len() == 3
                && (0..=2).all(|value| {
                    choices.iter().any(|choice| {
                        choice.value == value
                            && !choice.title.trim().is_empty()
                            && choice.supported != (id == M06 && value == 2)
                    })
                })
        }
        (_, ModControl::Action { target, params }) => {
            let (expected_target, keys): (_, &[&str]) = match id {
                M08 | M19 | M23 | A07 | A31 => (None, &[]),
                M10 => (Some(TargetKind::AllyOrTeam), &["value"]),
                M13 | M17 | M20 => (None, &["value"]),
                A17 => (Some(TargetKind::AllyOrTeam), &[]),
                A18 | A19 => (Some(TargetKind::Ally), &["value"]),
                A20 => (Some(TargetKind::Ally), &[]),
                A21 => (Some(TargetKind::Any), &[]),
                A24 => (
                    Some(TargetKind::Ally),
                    &["name", "stacks", "turns", "rounds"],
                ),
                A25 => (Some(TargetKind::Any), &["name"]),
                _ => return false,
            };
            *target == expected_target
                && params.len() == keys.len()
                && keys.iter().all(|key| params.iter().any(|p| p.key == *key))
                && params.iter().all(|p| valid_parameter(id, p))
        }
        _ => false,
    }
}

fn valid_parameter(id: ModId, param: &Parameter) -> bool {
    if param.title.trim().is_empty() {
        return false;
    }
    match param.input {
        ParameterInput::Text { allow_empty, .. } => {
            param.key == "name" && allow_empty == (id == ModId::A25)
        }
        ParameterInput::Number { min, max, default } => {
            param.key != "name" && (min..=max).contains(&default)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityData {
    pub domains: Vec<SecurityDomain>,
    pub rows: Vec<CoverageRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityDomain {
    pub id: SecurityId,
    pub title: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverageRow {
    pub mod_id: ModId,
    pub mod_title: String,
    pub fields: Vec<String>,
    pub sanitize: String,
    pub status: CoverageStatus,
    pub evidence: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoverageStatus {
    Covered,
    Partial,
    Uncovered,
    Na,
}

pub fn load_security() -> serde_json::Result<SecurityData> {
    serde_json::from_str(include_str!("../data/security.json"))
}
