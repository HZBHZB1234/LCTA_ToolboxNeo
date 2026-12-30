use crate::{FeatureId, UnitTarget};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub error: Option<String>,
    pub hits: u64,
    pub value: Option<Value>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetInfo {
    pub selected: Option<UnitTarget>,
    pub allies: u32,
    pub enemies: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityReadback {
    pub counts: Option<[u32; 4]>,
    pub window_ms: Option<u32>,
    pub jitter_ms: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feedback {
    pub receipts: BTreeMap<FeatureId, Receipt>,
    pub targets: TargetInfo,
    pub security: SecurityReadback,
}
