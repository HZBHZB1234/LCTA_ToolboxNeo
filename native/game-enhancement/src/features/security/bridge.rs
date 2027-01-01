//! Schema-driven JSON bridge between managed packet objects and the shared
//! pure sanitizers (`neo_game_enhancement::sanitize`).
//!
//! The runtime only exposes field handles by class + name and cannot build
//! lists, so the bridge:
//! * reads the listed fields (including nested format objects and lists of
//!   format objects) into `serde_json::Value` using C# field names, which are
//!   the wire names expected by the shared sanitizers;
//! * runs the shared pure sanitizer on that JSON;
//! * writes back only the fields whose JSON value changed, descending into
//!   nested objects and list/array elements in place.
//!
//! Values are never synthesized into new managed objects; only scalars inside
//! existing rows are rewritten. Primitive list/array elements cannot be
//! written through `Runtime` (there is no element write API); if a sanitizer
//! would need to change one, the bridge reports it in
//! [`Applied::unsupported_lists`] and the caller records an explicit receipt
//! error instead of silently dropping the change.

use crate::runtime::{
    Class, Collection, Error, Field, Object, Receiver, Result, Runtime, ShapeField, ShapeKind,
    Slot, Value,
};
use serde_json::{Map, Number, Value as Json};
use std::collections::BTreeMap;
use std::sync::Arc;

// Canonical class keys (namespace + member name). The runtime resolves exact
// names and build-independent structural shapes; child classes are resolved
// from the actual declared field type of their parent, never from a baked-in
// obfuscated-name mapping.
pub(crate) const ANALYTICS: &str = "Server.MirrorDungeonInputAnalytics";
pub(crate) const SUB_ACCOUNT_LOG: &str = "Server.ReqPacket_SubAccountLog";
pub(crate) const EXIT_MIRROR: &str = "Server.ReqPacket_ExitMirrorDungeonMapNode";
pub(crate) const UPDATE_MIRROR_NODE: &str = "Server.ReqPacket_UpdateMirrorDungeonMapNode";
pub(crate) const UPDATE_MIRROR_UNITS: &str = "Server.ReqPacket_UpdateMirrorDungeonUnits";
pub(crate) const EXIT_STAGE: &str = "Server.ReqPacket_ExitStageBattle";
pub(crate) const EXIT_STORY: &str = "Server.ReqPacket_ExitStoryDungeonMapNode";
pub(crate) const EXIT_RAILWAY: &str = "Server.ReqPacket_ExitRailwayDungeonNode";
pub(crate) const RPG_PACKET: &str = "Server.ReqPacket_Chapter10RPGUpdateSaveData";
pub(crate) const RPG_COMMAND: &str = "Server.HttpChapter10RPGUpdateSaveDataCommand";
pub(crate) const SPEED_HACK: &str = "Security.SpeedHackHandler";

// Class resolution is structural and build-independent. No obfuscated names
// or per-build fallbacks are embedded here; roots are resolved by the shape of
// their schema and children by the actual field type in the running metadata.

const fn f(name: &'static str, kind: Kind) -> FieldSpec {
    FieldSpec { name, kind }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    I32,
    Bool,
    F32,
    String,
    /// An IL2CPP value type (enum) stored as 1/2/4/8 little-endian bytes.
    Enum,
    Object(&'static str),
    List(&'static str),
    Array(&'static str),
    /// `List<int>`; readable, element writes are unsupported by the runtime.
    ListInt,
    /// `int[]`; readable, element writes are unsupported by the runtime.
    ArrayInt,
}

pub(crate) struct FieldSpec {
    pub name: &'static str,
    pub kind: Kind,
}

pub(crate) struct TypeSpec {
    pub key: &'static str,
    pub base: Option<&'static str>,
    pub fields: &'static [FieldSpec],
}

const ANALYTICS_FIELDS: &[FieldSpec] = &[
    f("duration", Kind::F32),
    f("mouseReal", Kind::I32),
    f("mouseSynthetic", Kind::I32),
    f("mouseSyntheticRatio", Kind::F32),
    f("keyReal", Kind::I32),
    f("keySynthetic", Kind::I32),
    f("keySyntheticRatio", Kind::F32),
    f("platform", Kind::String),
];

const BATTLE_PASS_FIELDS: &[FieldSpec] = &[
    f("enemyKillCount", Kind::I32),
    f("abnormalityKillCount", Kind::I32),
    f("isUsedDailyChar", Kind::Bool),
    f("isUsedSeasonEgo", Kind::Bool),
    f("isUsedSeasonAnnouncer", Kind::Bool),
];

const STAT_FIELDS: &[FieldSpec] = &[
    f("id", Kind::I32),
    f("gd", Kind::I32),
    f("rd", Kind::I32),
];

const NODE_FIELDS: &[FieldSpec] = &[
    f("f", Kind::I32),
    f("s", Kind::I32),
    f("nid", Kind::I32),
];

const CHOICE_FIELDS: &[FieldSpec] = &[
    f("sl", Kind::ListInt),
    f("cs", Kind::I32),
    f("ri", Kind::I32),
    f("nei", Kind::I32),
];

const EGO_GIFT_FIELDS: &[FieldSpec] = &[
    f("id", Kind::I32),
    f("pids", Kind::ListInt),
    f("un", Kind::I32),
    f("ul", Kind::I32),
    f("sn", Kind::I32),
];

const PART_RESIST_FIELDS: &[FieldSpec] = &[
    f("id", Kind::I32),
    f("atrr", Kind::ListInt),
    f("atkr", Kind::ListInt),
];

const ABNORMALITY_FIELDS: &[FieldSpec] = &[
    f("id", Kind::I32),
    f("k", Kind::I32),
    f("s", Kind::ListInt),
    f("p", Kind::ListInt),
    f("ps", Kind::List("Server.PartResistFormat")),
];

const EGO_STOCK_FIELDS: &[FieldSpec] = &[f("t", Kind::String), f("n", Kind::I32)];

const DANTE_LOG_FIELDS: &[FieldSpec] = &[f("abilityId", Kind::I32), f("count", Kind::I32)];

const MISSION_FIELDS: &[FieldSpec] = &[
    f("id", Kind::I32),
    f("type", Kind::Enum),
    f("value", Kind::I32),
];

const DUNGEON_EGO_FIELDS: &[FieldSpec] = &[
    f("id", Kind::I32),
    f("g", Kind::I32),
    f("idx", Kind::I32),
];

const DUNGEON_UNIT_FIELDS: &[FieldSpec] = &[
    f("pid", Kind::I32),
    f("ch", Kind::I32),
    f("cm", Kind::I32),
    f("mhos", Kind::I32),
    f("g", Kind::I32),
    f("l", Kind::I32),
    f("es", Kind::List("Server.DungeonEgoFormat")),
    f("isp", Kind::I32),
    f("sid", Kind::I32),
];

const MIRROR_UNIT_FIELDS: &[FieldSpec] = &[
    f("pid", Kind::I32),
    f("ch", Kind::I32),
    f("cm", Kind::I32),
    f("mhos", Kind::I32),
    f("g", Kind::I32),
    f("l", Kind::I32),
    f("es", Kind::List("Server.DungeonEgoFormat")),
    f("isp", Kind::I32),
    f("sid", Kind::I32),
    f("upidx", Kind::ListInt),
    f("mlos", Kind::I32),
    f("pord", Kind::I32),
];

const STORY_UNIT_FIELDS: &[FieldSpec] = &[
    f("pid", Kind::I32),
    f("ch", Kind::I32),
    f("cm", Kind::I32),
    f("mhos", Kind::I32),
    f("g", Kind::I32),
    f("l", Kind::I32),
    f("es", Kind::List("Server.DungeonEgoFormat")),
    f("isp", Kind::I32),
    f("sid", Kind::I32),
    f("sp", Kind::I32),
    f("gi", Kind::I32),
    f("order", Kind::I32),
];

const RAILWAY_SIN_FIELDS: &[FieldSpec] = &[
    f("sp", Kind::ArrayInt),
    f("cs", Kind::ArrayInt),
    f("rs", Kind::I32),
];

const RAILWAY_UNIT_FIELDS: &[FieldSpec] = &[
    f("pid", Kind::I32),
    f("hp", Kind::I32),
    f("mp", Kind::I32),
    f("isp", Kind::I32),
    f("sin", Kind::Object("Server.RailwayUnitSinFormat")),
    f("egos", Kind::Array("Server.DungeonEgoFormat")),
    f("sp", Kind::I32),
    f("lv", Kind::I32),
    f("g", Kind::I32),
    f("gi", Kind::I32),
    f("sid", Kind::I32),
    f("pord", Kind::I32),
];

const STAGE_EGO_FIELDS: &[FieldSpec] = &[f("id", Kind::I32), f("gacksung", Kind::I32)];

const STAGE_UNIT_FIELDS: &[FieldSpec] = &[
    f("id", Kind::I32),
    f("level", Kind::I32),
    f("gacksung", Kind::I32),
    f("order", Kind::I32),
    f("isrental", Kind::I32),
    f("egos", Kind::List("Server.UserStageStatisticEgoFormat")),
    f("isdead", Kind::I32),
    f("skinId", Kind::I32),
];

const RPG_ITEM_FIELDS: &[FieldSpec] = &[f("count", Kind::I32), f("enabled", Kind::I32)];
const RPG_PLAYER_FIELDS: &[FieldSpec] = &[f("mp", Kind::I32)];
const RPG_EGO_STOCK_FIELDS: &[FieldSpec] = &[
    f("attributeType", Kind::I32),
    f("count", Kind::I32),
];
const RPG_FIELD_DROP_FIELDS: &[FieldSpec] = &[f("count", Kind::I32)];
const RPG_NPC_KILL_FIELDS: &[FieldSpec] = &[f("killed", Kind::I32)];

const SPEED_HACK_FIELDS: &[FieldSpec] = &[f("isReported", Kind::Bool), f("scene", Kind::String)];

const EXIT_MIRROR_FIELDS: &[FieldSpec] = &[
    f("currentnode", Kind::Object("Server.DungeonMapNodeFormat")),
    f(
        "dungeonunitlist",
        Kind::List("Server.MirrorDungeonSaveUnitInfoFormat"),
    ),
    f("noderesult", Kind::I32),
    f(
        "choiceEventData",
        Kind::Object("Server.DungeonChoiceEventSaveDataFormat"),
    ),
    f(
        "battlePassParameters",
        Kind::Object("Server.BattlePassParameterFormat"),
    ),
    f(
        "abnormalityLogs",
        Kind::List("Server.AbnormalityUnlockInformationFormat"),
    ),
    f(
        "egoSkillStockList",
        Kind::List("Server.DungeonEgoSkillStockFormat"),
    ),
    f(
        "updatedEgoGifts",
        Kind::List("Server.DungeonMapEgoGiftFormat"),
    ),
    f(
        "statistics",
        Kind::List("Server.DungeonStatisticsDataFormat"),
    ),
    f("usedDanteAbilityCount", Kind::I32),
    f(
        "danteAbilityUsageLogs",
        Kind::List("Server.DanteAbilityUsedLogFormat"),
    ),
    f("clearTurn", Kind::I32),
    f(
        "missionConditionContexts",
        Kind::List("Server.MissionConditionContextFormat"),
    ),
    f("inputAnalytics", Kind::Object(ANALYTICS)),
];

const UPDATE_MIRROR_NODE_FIELDS: &[FieldSpec] = &[
    f("currentnode", Kind::Object("Server.DungeonMapNodeFormat")),
    f(
        "choiceEventData",
        Kind::Object("Server.DungeonChoiceEventSaveDataFormat"),
    ),
    f(
        "dungeonUnitList",
        Kind::List("Server.MirrorDungeonSaveUnitInfoFormat"),
    ),
    f(
        "updatedEgoGifts",
        Kind::List("Server.DungeonMapEgoGiftFormat"),
    ),
];

const UPDATE_MIRROR_UNITS_FIELDS: &[FieldSpec] = &[f(
    "dungeonunitlist",
    Kind::List("Server.MirrorDungeonSaveUnitInfoFormat"),
)];

const EXIT_STAGE_FIELDS: &[FieldSpec] = &[
    f("turn", Kind::I32),
    f(
        "battlePassParameters",
        Kind::Object("Server.BattlePassParameterFormat"),
    ),
    f(
        "abnormalityLogs",
        Kind::List("Server.AbnormalityUnlockInformationFormat"),
    ),
    f(
        "missionConditionContexts",
        Kind::List("Server.MissionConditionContextFormat"),
    ),
    f(
        "damageStatistics",
        Kind::List("Server.StageDamageStatisticFormat"),
    ),
    f(
        "unitInfo",
        Kind::List("Server.UserStageStatisticPersonalityFormat"),
    ),
    f("usedDanteAbilityCount", Kind::I32),
    f(
        "danteAbilityUsageLogs",
        Kind::List("Server.DanteAbilityUsedLogFormat"),
    ),
];

const EXIT_STORY_FIELDS: &[FieldSpec] = &[
    f("noderesult", Kind::I32),
    f(
        "choiceEventData",
        Kind::Object("Server.DungeonChoiceEventSaveDataFormat"),
    ),
    f(
        "dungeonunitlist",
        Kind::List("Server.StoryDungeonSaveUnitInfoFormat"),
    ),
    f(
        "battlePassParameters",
        Kind::Object("Server.BattlePassParameterFormat"),
    ),
    f(
        "abnormalityLogs",
        Kind::List("Server.AbnormalityUnlockInformationFormat"),
    ),
    f(
        "egoSkillStockList",
        Kind::List("Server.DungeonEgoSkillStockFormat"),
    ),
    f(
        "updatedEgoGifts",
        Kind::List("Server.DungeonMapEgoGiftFormat"),
    ),
    f(
        "statistics",
        Kind::List("Server.DungeonStatisticsDataFormat"),
    ),
    f(
        "danteAbilityUsageLogs",
        Kind::List("Server.DanteAbilityUsedLogFormat"),
    ),
    f("clearTurn", Kind::I32),
];

const EXIT_RAILWAY_FIELDS: &[FieldSpec] = &[
    f(
        "unitStatusList",
        Kind::List("Server.RailwayUnitStatusFormat"),
    ),
    f(
        "egoSkillStockList",
        Kind::List("Server.RailwayEGOStockFormat"),
    ),
    f(
        "battlePassParameters",
        Kind::Object("Server.BattlePassParameterFormat"),
    ),
    f(
        "abnormalityLogs",
        Kind::List("Server.AbnormalityUnlockInformationFormat"),
    ),
    f(
        "statistics",
        Kind::List("Server.RailwayStatisticsDataFormat"),
    ),
    f(
        "danteAbilityUsageLogs",
        Kind::List("Server.DanteAbilityUsedLogFormat"),
    ),
    f("clearTurn", Kind::I32),
];

const RPG_PACKET_FIELDS: &[FieldSpec] = &[
    f("items", Kind::List("Server.RpgItemRow")),
    f("player", Kind::List("Server.RpgPlayerRow")),
    f("egoStocks", Kind::List("Server.RpgEgoStockRow")),
    f("fieldDrops", Kind::List("Server.RpgFieldDropRow")),
    f("npcKills", Kind::List("Server.RpgNpcKillRow")),
];

const SPECS: &[TypeSpec] = &[
    TypeSpec {
        key: ANALYTICS,
        base: None,
        fields: ANALYTICS_FIELDS,
    },
    TypeSpec {
        key: SUB_ACCOUNT_LOG,
        base: None,
        fields: &[],
    },
    TypeSpec {
        key: "Server.BattlePassParameterFormat",
        base: None,
        fields: BATTLE_PASS_FIELDS,
    },
    TypeSpec {
        key: "Server.DungeonStatisticsDataFormat",
        base: None,
        fields: STAT_FIELDS,
    },
    TypeSpec {
        key: "Server.StageDamageStatisticFormat",
        base: None,
        fields: STAT_FIELDS,
    },
    TypeSpec {
        key: "Server.RailwayStatisticsDataFormat",
        base: None,
        fields: STAT_FIELDS,
    },
    TypeSpec {
        key: "Server.DungeonMapNodeFormat",
        base: None,
        fields: NODE_FIELDS,
    },
    TypeSpec {
        key: "Server.DungeonChoiceEventSaveDataFormat",
        base: None,
        fields: CHOICE_FIELDS,
    },
    TypeSpec {
        key: "Server.DungeonMapEgoGiftFormat",
        base: None,
        fields: EGO_GIFT_FIELDS,
    },
    TypeSpec {
        key: "Server.PartResistFormat",
        base: None,
        fields: PART_RESIST_FIELDS,
    },
    TypeSpec {
        key: "Server.AbnormalityUnlockInformationFormat",
        base: None,
        fields: ABNORMALITY_FIELDS,
    },
    TypeSpec {
        key: "Server.DungeonEgoSkillStockFormat",
        base: None,
        fields: EGO_STOCK_FIELDS,
    },
    TypeSpec {
        key: "Server.RailwayEGOStockFormat",
        base: None,
        fields: EGO_STOCK_FIELDS,
    },
    TypeSpec {
        key: "Server.DanteAbilityUsedLogFormat",
        base: None,
        fields: DANTE_LOG_FIELDS,
    },
    TypeSpec {
        key: "Server.MissionConditionContextFormat",
        base: None,
        fields: MISSION_FIELDS,
    },
    TypeSpec {
        key: "Server.DungeonEgoFormat",
        base: None,
        fields: DUNGEON_EGO_FIELDS,
    },
    TypeSpec {
        key: "Server.DungeonSaveUnitInfoFormat",
        base: None,
        fields: DUNGEON_UNIT_FIELDS,
    },
    TypeSpec {
        key: "Server.MirrorDungeonSaveUnitInfoFormat",
        base: Some("Server.DungeonSaveUnitInfoFormat"),
        fields: MIRROR_UNIT_FIELDS,
    },
    TypeSpec {
        key: "Server.StoryDungeonSaveUnitInfoFormat",
        base: Some("Server.DungeonSaveUnitInfoFormat"),
        fields: STORY_UNIT_FIELDS,
    },
    TypeSpec {
        key: "Server.RailwayUnitSinFormat",
        base: None,
        fields: RAILWAY_SIN_FIELDS,
    },
    TypeSpec {
        key: "Server.RailwayUnitStatusFormat",
        base: None,
        fields: RAILWAY_UNIT_FIELDS,
    },
    TypeSpec {
        key: "Server.UserStageStatisticEgoFormat",
        base: None,
        fields: STAGE_EGO_FIELDS,
    },
    TypeSpec {
        key: "Server.UserStageStatisticPersonalityFormat",
        base: None,
        fields: STAGE_UNIT_FIELDS,
    },
    TypeSpec {
        key: "Server.RpgItemRow",
        base: None,
        fields: RPG_ITEM_FIELDS,
    },
    TypeSpec {
        key: "Server.RpgPlayerRow",
        base: None,
        fields: RPG_PLAYER_FIELDS,
    },
    TypeSpec {
        key: "Server.RpgEgoStockRow",
        base: None,
        fields: RPG_EGO_STOCK_FIELDS,
    },
    TypeSpec {
        key: "Server.RpgFieldDropRow",
        base: None,
        fields: RPG_FIELD_DROP_FIELDS,
    },
    TypeSpec {
        key: "Server.RpgNpcKillRow",
        base: None,
        fields: RPG_NPC_KILL_FIELDS,
    },
    TypeSpec {
        key: SPEED_HACK,
        base: None,
        fields: SPEED_HACK_FIELDS,
    },
    TypeSpec {
        key: EXIT_MIRROR,
        base: None,
        fields: EXIT_MIRROR_FIELDS,
    },
    TypeSpec {
        key: UPDATE_MIRROR_NODE,
        base: None,
        fields: UPDATE_MIRROR_NODE_FIELDS,
    },
    TypeSpec {
        key: UPDATE_MIRROR_UNITS,
        base: None,
        fields: UPDATE_MIRROR_UNITS_FIELDS,
    },
    TypeSpec {
        key: EXIT_STAGE,
        base: None,
        fields: EXIT_STAGE_FIELDS,
    },
    TypeSpec {
        key: EXIT_STORY,
        base: None,
        fields: EXIT_STORY_FIELDS,
    },
    TypeSpec {
        key: EXIT_RAILWAY,
        base: None,
        fields: EXIT_RAILWAY_FIELDS,
    },
    TypeSpec {
        key: RPG_PACKET,
        base: None,
        fields: RPG_PACKET_FIELDS,
    },
];

fn spec(key: &'static str) -> Option<&'static TypeSpec> {
    SPECS.iter().find(|spec| spec.key == key)
}

/// Validated handles for one sanitizer graph. Built during `configure`, so a
/// missing class or field is reported as a configuration error instead of
/// failing later inside a game-thread callback.
pub(crate) struct Bridge {
    rt: Arc<dyn Runtime>,
    classes: BTreeMap<&'static str, Class>,
    fields: BTreeMap<(&'static str, &'static str), Field>,
}

pub(crate) struct Applied {
    pub changed: u64,
    pub unsupported_lists: Vec<&'static str>,
}

fn shape_kind(kind: Kind) -> ShapeKind {
    match kind {
        Kind::I32 => ShapeKind::I32,
        Kind::Bool => ShapeKind::Bool,
        Kind::F32 => ShapeKind::F32,
        Kind::String => ShapeKind::String,
        Kind::Enum => ShapeKind::ValueType,
        Kind::Object(_) | Kind::List(_) | Kind::Array(_) | Kind::ListInt | Kind::ArrayInt => {
            ShapeKind::Object
        }
    }
}

const SUB_ACCOUNT_SHAPE: &[ShapeField<'static>] = &[
    ShapeField {
        name: "uuid",
        kind: ShapeKind::String,
    },
    ShapeField {
        name: "log",
        kind: ShapeKind::String,
    },
    ShapeField {
        name: "platform",
        kind: ShapeKind::I32,
    },
    ShapeField {
        name: "url",
        kind: ShapeKind::String,
    },
];

impl Bridge {
    fn resolve_standalone(&self, key: &'static str) -> Result<Class> {
        let (namespace, name) = key.rsplit_once('.').unwrap_or(("", key));
        let exact_error = match self.rt.class(namespace, name) {
            Ok(class) => return Ok(class),
            Err(error) => error,
        };
        let type_spec = spec(key).ok_or(Error::ClassNotFound)?;
        let fields: Vec<ShapeField<'_>> = if type_spec.fields.is_empty() && key == SUB_ACCOUNT_LOG {
            SUB_ACCOUNT_SHAPE.to_vec()
        } else {
            type_spec
                .fields
                .iter()
                .map(|field| ShapeField {
                    name: field.name,
                    kind: shape_kind(field.kind),
                })
                .collect()
        };
        if fields.is_empty() {
            return Err(exact_error);
        }
        match self.rt.locate_class(namespace, name, &fields, &[]) {
            Err(Error::Unsupported) => Err(exact_error),
            other => other,
        }
    }

    pub(crate) fn build(rt: Arc<dyn Runtime>, roots: &[&'static str]) -> Result<Self> {
        let mut bridge = Self {
            rt: rt.clone(),
            classes: BTreeMap::new(),
            fields: BTreeMap::new(),
        };
        let mut queue: Vec<(&'static str, Option<Class>)> =
            roots.iter().map(|&key| (key, None)).collect();
        while let Some((key, hint)) = queue.pop() {
            if let Some(&known) = bridge.classes.get(key) {
                if hint.is_some_and(|class| class != known) {
                    return Err(Error::ClassAmbiguous);
                }
                continue;
            }
            let type_spec = spec(key).ok_or(Error::ClassNotFound)?;
            let class = match hint {
                Some(class) => class,
                None => bridge.resolve_standalone(key)?,
            };
            bridge.classes.insert(key, class);
            for field in type_spec.fields {
                let child = match field.kind {
                    Kind::Object(child) | Kind::List(child) | Kind::Array(child) => Some(child),
                    Kind::ListInt | Kind::ArrayInt => None,
                    _ => None,
                };
                if let Some(child) = child {
                    // The declared field type is the authoritative relation.
                    // Fall back to standalone structural lookup only if the
                    // running runtime cannot expose that type.
                    let child_class = rt.field_target_class(class, field.name).ok();
                    queue.push((child, child_class));
                }
            }
            if let Some(base) = type_spec.base {
                let base_class = rt.base_class(class).ok().flatten();
                queue.push((base, base_class));
            }
        }
        let keys: Vec<&'static str> = bridge.classes.keys().copied().collect();
        for key in keys {
            let Some(type_spec) = spec(key) else {
                continue;
            };
            for field in type_spec.fields {
                let handle = bridge.resolve_field(key, field.name)?;
                bridge.fields.insert((key, field.name), handle);
            }
        }
        Ok(bridge)
    }

    pub(crate) fn class(&self, key: &'static str) -> Result<Class> {
        if let Some(&class) = self.classes.get(key) {
            return Ok(class);
        }
        if key == RPG_COMMAND {
            if let Some(&packet) = self.classes.get(RPG_PACKET) {
                if let Ok(class) = self.rt.locate_class_with_ctor_param(packet) {
                    return Ok(class);
                }
            }
        }
        let (namespace, name) = key.rsplit_once('.').unwrap_or(("", key));
        self.rt.class(namespace, name)
    }

    fn resolve_field(&self, key: &'static str, name: &'static str) -> Result<Field> {
        let mut current = Some(key);
        while let Some(candidate) = current {
            let class = *self.classes.get(candidate).ok_or(Error::ClassNotFound)?;
            match self.rt.field(class, name) {
                Ok(field) => return Ok(field),
                Err(Error::FieldNotFound) => {
                    current = spec(candidate).and_then(|spec| spec.base);
                }
                Err(error) => return Err(error),
            }
        }
        Err(Error::FieldNotFound)
    }

    fn field(&self, key: &'static str, name: &'static str) -> Result<Field> {
        self.fields
            .get(&(key, name))
            .copied()
            .ok_or(Error::FieldNotFound)
    }

    /// Read a managed object into a JSON object using the schema field names.
    pub(crate) fn read_object(&self, key: &'static str, object: Object) -> Result<Json> {
        let type_spec = spec(key).ok_or(Error::ClassNotFound)?;
        let mut map = Map::new();
        for field_spec in type_spec.fields {
            let field = self.field(key, field_spec.name)?;
            let value = self.rt.read(Slot {
                field,
                on: Receiver::Instance(object),
            })?;
            let json = self.to_json(field_spec.kind, &value)?;
            map.insert(field_spec.name.to_owned(), json);
        }
        Ok(Json::Object(map))
    }

    fn to_json(&self, kind: Kind, value: &Value) -> Result<Json> {
        match kind {
            Kind::I32 => match value {
                Value::I32(v) => Ok(Json::from(*v)),
                _ => Err(Error::FieldType),
            },
            Kind::Bool => match value {
                Value::Bool(v) => Ok(Json::Bool(*v)),
                _ => Err(Error::FieldType),
            },
            Kind::F32 => match value {
                Value::F32(v) => Ok(Number::from_f64(f64::from(*v))
                    .map(Json::Number)
                    .unwrap_or(Json::Null)),
                _ => Err(Error::FieldType),
            },
            Kind::String => match value {
                Value::String(Some(text)) => Ok(Json::String(text.clone())),
                Value::String(None) => Ok(Json::Null),
                _ => Err(Error::FieldType),
            },
            Kind::Enum => match value {
                Value::ValueType(_, bytes) => decode_int(bytes).map(Json::from),
                Value::I32(v) => Ok(Json::from(*v)),
                Value::I64(v) => Ok(Json::from(*v)),
                _ => Err(Error::FieldType),
            },
            Kind::Object(child) => match value {
                Value::Object(Some(object)) => self.read_object(child, *object),
                Value::Object(None) => Ok(Json::Null),
                _ => Err(Error::FieldType),
            },
            Kind::List(child) => self.sequence_json(value, child, true),
            Kind::Array(child) => self.sequence_json(value, child, false),
            Kind::ListInt => self.int_sequence_json(value, true),
            Kind::ArrayInt => self.int_sequence_json(value, false),
        }
    }

    fn sequence_json(&self, value: &Value, child: &'static str, list: bool) -> Result<Json> {
        let Value::Object(Some(object)) = value else {
            return match value {
                Value::Object(None) => Ok(Json::Null),
                _ => Err(Error::FieldType),
            };
        };
        let collection = if list {
            Collection::List(*object)
        } else {
            Collection::Array(*object)
        };
        let len = self.rt.len(collection)?;
        let mut items = Vec::with_capacity(len);
        for index in 0..len {
            let element = self.rt.element(collection, index)?;
            match element {
                Value::Object(Some(element)) => items.push(self.read_object(child, element)?),
                Value::Object(None) => items.push(Json::Null),
                _ => return Err(Error::FieldType),
            }
        }
        Ok(Json::Array(items))
    }

    fn int_sequence_json(&self, value: &Value, list: bool) -> Result<Json> {
        let Value::Object(Some(object)) = value else {
            return match value {
                Value::Object(None) => Ok(Json::Null),
                _ => Err(Error::FieldType),
            };
        };
        let collection = if list {
            Collection::List(*object)
        } else {
            Collection::Array(*object)
        };
        let len = self.rt.len(collection)?;
        let mut items = Vec::with_capacity(len);
        for index in 0..len {
            let element = self.rt.element(collection, index)?;
            match element {
                Value::I32(v) => items.push(Json::from(v)),
                Value::I64(v) => items.push(Json::from(v)),
                Value::Bool(v) => items.push(Json::from(i32::from(v))),
                _ => return Err(Error::FieldType),
            }
        }
        Ok(Json::Array(items))
    }

    /// Write back every schema field whose sanitized JSON differs from the
    /// freshly read original. Nested objects and object lists/arrays are
    /// descended in place; primitive list element changes are recorded in
    /// `applied.unsupported_lists`.
    pub(crate) fn apply_object(
        &self,
        key: &'static str,
        object: Object,
        original: &Json,
        clean: &Json,
        applied: &mut Applied,
    ) -> Result<()> {
        let (Some(original_map), Some(clean_map)) = (original.as_object(), clean.as_object()) else {
            return Ok(());
        };
        let type_spec = spec(key).ok_or(Error::ClassNotFound)?;
        for field_spec in type_spec.fields {
            let Some(old) = original_map.get(field_spec.name) else {
                continue;
            };
            let Some(new) = clean_map.get(field_spec.name) else {
                continue;
            };
            if old == new {
                continue;
            }
            let field = self.field(key, field_spec.name)?;
            let slot = Slot {
                field,
                on: Receiver::Instance(object),
            };
            match field_spec.kind {
                Kind::I32 => {
                    let value = json_i64(new).ok_or(Error::FieldType)?;
                    let value = i32::try_from(value).map_err(|_| Error::FieldType)?;
                    self.rt.write(slot, &Value::I32(value))?;
                    applied.changed += 1;
                }
                Kind::Bool => {
                    let value = new.as_bool().ok_or(Error::FieldType)?;
                    self.rt.write(slot, &Value::Bool(value))?;
                    applied.changed += 1;
                }
                Kind::F32 => {
                    let value = new.as_f64().ok_or(Error::FieldType)?;
                    self.rt.write(slot, &Value::F32(value as f32))?;
                    applied.changed += 1;
                }
                Kind::String => {
                    let value = match new {
                        Json::String(text) => Value::String(Some(text.clone())),
                        Json::Null => Value::String(None),
                        _ => return Err(Error::FieldType),
                    };
                    self.rt.write(slot, &value)?;
                    applied.changed += 1;
                }
                Kind::Enum => {
                    let current = self.rt.read(slot)?;
                    let Value::ValueType(_, bytes) = current else {
                        return Err(Error::FieldType);
                    };
                    let encoded = encode_int(json_i64(new).ok_or(Error::FieldType)?, bytes.len())?;
                    self.rt.write(slot, &Value::Bytes(encoded))?;
                    applied.changed += 1;
                }
                Kind::Object(child) => {
                    if !old.is_object() || !new.is_object() {
                        continue;
                    }
                    let current = self.rt.read(slot)?;
                    if let Value::Object(Some(child_object)) = current {
                        self.apply_object(child, child_object, old, new, applied)?;
                    }
                }
                Kind::List(child) | Kind::Array(child) => {
                    let (Some(old_items), Some(new_items)) =
                        (old.as_array(), new.as_array())
                    else {
                        continue;
                    };
                    let current = self.rt.read(slot)?;
                    let Value::Object(Some(list_object)) = current else {
                        continue;
                    };
                    let collection = match field_spec.kind {
                        Kind::List(_) => Collection::List(list_object),
                        _ => Collection::Array(list_object),
                    };
                    let len = self.rt.len(collection)?;
                    let count = len.min(old_items.len()).min(new_items.len());
                    for index in 0..count {
                        if old_items[index] == new_items[index] {
                            continue;
                        }
                        let element = self.rt.element(collection, index)?;
                        if let Value::Object(Some(element_object)) = element {
                            self.apply_object(
                                child,
                                element_object,
                                &old_items[index],
                                &new_items[index],
                                applied,
                            )?;
                        } else {
                            applied.unsupported_lists.push(field_spec.name);
                        }
                    }
                }
                Kind::ListInt | Kind::ArrayInt => {
                    applied.unsupported_lists.push(field_spec.name);
                }
            }
        }
        Ok(())
    }
}

fn json_i64(value: &Json) -> Option<i64> {
    let number = value.as_number()?;
    number
        .as_i64()
        .or_else(|| number.as_u64().map(|value| value as i64))
        .or_else(|| number.as_f64().map(|value| value as i64))
}

fn decode_int(bytes: &[u8]) -> Result<i64> {
    let mut raw = [0u8; 8];
    match bytes.len() {
        1 | 2 | 4 | 8 => raw[..bytes.len()].copy_from_slice(bytes),
        _ => return Err(Error::AbiUnsupported),
    }
    let value = i64::from_le_bytes(raw);
    let shift = 64 - bytes.len() * 8;
    Ok((value << shift) >> shift)
}

fn encode_int(value: i64, len: usize) -> Result<Vec<u8>> {
    if !(1..=8).contains(&len) {
        return Err(Error::AbiUnsupported);
    }
    let bytes = value.to_le_bytes();
    if len < 8 {
        let bits = len * 8;
        let mask = (1i64 << bits) - 1;
        if value < -(1i64 << (bits - 1)) || value > mask {
            return Err(Error::FieldType);
        }
    }
    Ok(bytes[..len].to_vec())
}

