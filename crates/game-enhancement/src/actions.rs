use crate::options::check_range;
use crate::{FieldError, ModId};
use serde::{Deserialize, Serialize};

/// Zero-based index in the ally list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllyTarget {
    pub ally: u32,
}

/// "team" always refers to the allied team.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AllyOrTeam {
    Ally(u32),
    Team,
}

/// A single unit, indexed within its own side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnitTarget {
    Ally(u32),
    Enemy(u32),
}

/// One-shot commands. Empty struct variants reject stray parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "id", deny_unknown_fields)]
pub enum Action {
    M08 {},
    M10 {
        target: AllyOrTeam,
        value: i32,
    },
    M13 {
        value: i32,
    },
    M17 {
        value: i32,
    },
    M19 {},
    M20 {
        value: i32,
    },
    M23 {},
    A07 {},
    A17 {
        target: AllyOrTeam,
    },
    A18 {
        target: AllyTarget,
        value: i32,
    },
    A19 {
        target: AllyTarget,
        value: i32,
    },
    A20 {
        target: AllyTarget,
    },
    A21 {
        target: UnitTarget,
    },
    A24 {
        target: AllyTarget,
        name: String,
        stacks: i32,
        turns: i32,
        rounds: i32,
    },
    /// An explicit empty name clears all statuses on the selected unit.
    A25 {
        target: UnitTarget,
        name: String,
    },
    A31 {},
}

impl Action {
    pub fn receipt_id(&self) -> ModId {
        match self {
            Self::M08 {} => ModId::M08,
            Self::M10 { .. } => ModId::M10,
            Self::M13 { .. } => ModId::M13,
            Self::M17 { .. } => ModId::M17,
            Self::M19 {} => ModId::M19,
            Self::M20 { .. } => ModId::M20,
            Self::M23 {} => ModId::M23,
            Self::A07 {} => ModId::A07,
            Self::A17 { .. } => ModId::A17,
            Self::A18 { .. } => ModId::A18,
            Self::A19 { .. } => ModId::A19,
            Self::A20 { .. } => ModId::A20,
            Self::A21 { .. } => ModId::A21,
            Self::A24 { .. } => ModId::A24,
            Self::A25 { .. } => ModId::A25,
            Self::A31 {} => ModId::A31,
        }
    }

    pub(crate) fn validate_at(&self, index: usize, errors: &mut Vec<FieldError>) {
        let path = |key: &str| format!("actions[{index}].{key}");
        match self {
            Self::M10 { value, .. } => check_range(errors, path("value"), *value, -45, 45),
            Self::M13 { value } => check_range(errors, path("value"), *value, 0, 999_999),
            Self::M17 { value } => check_range(errors, path("value"), *value, 0, 99),
            Self::M20 { value } => check_range(errors, path("value"), *value, 1, 99_999_999),
            Self::A18 { value, .. } => check_range(errors, path("value"), *value, 1, 9999),
            Self::A19 { value, .. } => check_range(errors, path("value"), *value, -10, 10),
            Self::A24 {
                name,
                stacks,
                turns,
                rounds,
                ..
            } => {
                if name.trim().is_empty() {
                    errors.push(FieldError::new(path("name"), "请输入状态名称"));
                }
                check_range(errors, path("stacks"), *stacks, 0, 999);
                check_range(errors, path("turns"), *turns, 0, 999);
                check_range(errors, path("rounds"), *rounds, 0, 99);
            }
            Self::M08 {}
            | Self::M19 {}
            | Self::M23 {}
            | Self::A07 {}
            | Self::A17 { .. }
            | Self::A20 { .. }
            | Self::A21 { .. }
            | Self::A25 { .. }
            | Self::A31 {} => {}
        }
    }
}
