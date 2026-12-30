//! 出网净化/伪造（X02 六域）的纯逻辑规则，供原生安全模块与离线单元测试调用。
//!
//! 本模块只做纯内存的 JSON 值/字符串处理：不读写文件、不访问网络、不调用游戏，
//! 也不包含 `unsafe`。所有规则都遵循“正常范围内原值保持不变、超界才改写”，
//! 且每个净化函数都是幂等的（对同一输入连续调用两次，第二次不再产生变化）。
//! 业务口径来自重做计划 Part I §6 与 Part II 附录 D（X02 六域、字段值域、战报规则、
//! R 边界），数值上限同时参考了真机抓包与 SeedOfMirror 参考服务的构造逻辑。
//!
//! # 调用约定（原生侧如何接入）
//!
//! 1. **战报（X02-battle）**：`ReqPacket_SubAccountLog..ctor` 的 `args[2]` 是
//!    `BattleLogSet.ToString()` 产出的 JSON 字符串。直接调用
//!    [`sanitize_battle_log`]：
//!    - `Ok((clean_json, report))`：用 `clean_json` 通过 `il2cpp_string_new` 写回
//!      `args[2]`，并**照常执行**原构造器与后续上传命令（绝不短路跳过发送）；
//!      把 `report` 按战斗会话保存（例如按 `battleLogUuid`/stage 关联），供结算包
//!      （statistics 与 missionConditionContexts）同源使用。
//!    - `Err(err)`：`err.code()` 区分 `battle_log_json` / `battle_log_shape` /
//!      `battle_log_size` / `battle_log_encode`。此时**保留原日志字符串继续上传**，
//!      只记录错误码回执，不做任何篡改。
//! 2. **输入统计（X02-in）**：`MirrorDungeonInputAnalytics` 是一个 `[Serializable]`
//!    对象（字段名即 wire 名：`duration/mouseReal/mouseSynthetic/mouseSyntheticRatio/
//!    keyReal/keySynthetic/keySyntheticRatio/platform`）。原生侧把该对象的字段
//!    序列化成 JSON 对象（例如把各字段读出来后写入一个 JSON 对象字符串），传入
//!    [`sanitize_input_analytics`]（`&mut serde_json::Value`）或包成
//!    [`sanitize_domain_json`] 的 `InputAnalytics` 域；再把结果写回对象字段。
//!    也可在结算包内嵌的 `inputAnalytics` 上由统一 packet sanitizer 直接处理。
//! 3. **结算/关卡/剧情/铁道/RPG**：提供两层 API：
//!    - **字段级**（推荐用于只序列化单个字段的场景）：如
//!      [`sanitize_statistics`]、[`sanitize_dungeon_unit_list`]、
//!      [`sanitize_rpg_items`] 等，参数是该字段对应的 `serde_json::Value`
//!      （对象或数组本身，不是外层 packet）。原生侧把 C# 字段/列表用
//!      `JsonUtility.ToJson` 或等价方式序列化成 JSON 字符串 → 解析为
//!      `serde_json::Value` → 调对应字段函数 → 序列化回字符串 → 逐字段写回对象。
//!      未列入值域规则的字段一律原样保留（不会因反序列化丢失未知键）。
//!    - **包级**：如 [`sanitize_exit_mirror_dungeon_map_node`]、
//!      [`sanitize_exit_stage_battle`]、[`sanitize_exit_story_dungeon_map_node`]、
//!      [`sanitize_exit_railway_dungeon_node`]、[`sanitize_update_mirror_dungeon_map_node`]、
//!      [`sanitize_update_mirror_dungeon_units`]、[`sanitize_rpg_update_save_data`]，
//!      参数是整包字段的 JSON 对象（字段名使用 wire 名；`dungeonunitlist` 与
//!      `dungeonUnitList` 两种拼写都识别）。若原生侧能把整包对象序列化成 JSON
//!      字符串，可直接用 [`sanitize_domain_json`]（带域枚举）完成“解析→净化→编码”。
//! 4. **战报与结算同源**：把第 1 步得到的 `report` 以 `Some(&report)` 传给
//!    [`sanitize_statistics`]/[`sanitize_damage_statistics`]（按 `id` 对齐 `gd/rd`）与
//!    [`sanitize_mission_condition_contexts`]（`type == 80001` 取 `report.max_hit`）。
//!    没有战报（未启用 X02-battle、构造失败或日志被截断到无映射）时传 `None`，
//!    此时退化为文档中列出的有界规则（不伪造跨包关系）。
//! 5. **其它（X02-other）**：`platform` 字符串归一使用 [`normalize_platform`] /
//!    [`sanitize_platform_field`]；`SanitizeDomain::InputAnalytics` 与镜子结算包内嵌
//!    `inputAnalytics.platform` 也会自动归一。`Security.SpeedHackHandler` 的
//!    “统一为净化后照发”由原生侧在调用本模块后保持发送，不在本模块范围。
//!
//! # 关键假设与口径说明（真实构建仍需复核）
//!
//! * 战报 `BattleLogSet` 结构以附录 D 为准：`{v, before{t,sid,egi,egs,un,f},
//!   logs[{w,r,ba[{uid,id,hp,mp,bf[{id,va}]}], sk[{uid,aid,sid,ty,ta,i,aw,tc}],
//!   egs[7], dam[{id1,id2,aid,val,dst,bfk}]}]}`；`before` 允许缺失（缺失时无法建立
//!   玩家 uid→pid 映射，统计为空，`max_hit` 退化为全体 `dam.val` 最大值），
//!   `before` 存在但类型不符视为 `battle_log_shape`。
//! * 玩家身份以 `before.un[].pid` 为玩家人格 ID 集合，`ba[].id` 命中该集合的
//!   `ba[].uid` 建立“单位 uid → 玩家 pid”映射；`dam` 中“id1 是玩家、id2 不是”
//!   计为造成伤害（gd，并参与 `max_hit`），“id2 是玩家、id1 不是”计为承受伤害
//!   （rd）；双方都是玩家或都不是玩家的记录只逐条限幅，不计入统计（与旧口径一致）。
//!   每个玩家 uid/pid 累计伤害超过 99999 时按 `floor(val * 99999 / total)` 等比
//!   向下取整缩放（gd/rd 分别缩放；向下取整保证总量不超限且幂等）。
//! * `turns` 口径为“保留的回合日志条数”（`logs.len()`，截断后），与计划口径及上一轮
//!   实现一致；`max_hit` 为净化后单条玩家造成伤害的最大值。
//! * `clearTurn`：镜子结算恒写 0（真机核实）；关卡 `turn` 0..999，剧情/铁道
//!   `clearTurn` 0..9999。
//! * `statistics`/`damageStatistics`：有战报时 `id` 命中 `report.stats` 的行直接
//!   写入同源 `gd/rd`；未命中或没有战报时 `gd` 限 0..1_000_000、`rd` 限 0..gd。
//! * `missionConditionContexts`：兼容 1.118.x 的 `{id,type,value}` 与旧版
//!   `{type,target1,target2,target3,value}`；只改写 `value`（80001 同源 `max_hit`，
//!   其余 0..999_999），`id/type/target*` 原样保留。
//! * `dungeonunitlist` 的 `ch`：计划文字写作 `ch∈[0,mhos]`，但真机抓包中
//!   `mhos` 恒为 0 而 `ch` 是 0..10000（按 10000 归一化的当前 HP）。为保证正常值
//!   不被清零，本模块把 `mhos` 限 0..99999、`ch` 限 `0..max(10000, mhos)`；
//!   `mhos>0` 时仍受 `mhos` 上界约束。`cm` 限 -45..45，`l` 1..99，`g` 0..9；
//!   `isp` 限 0..1、`sid` 限 0..999_999、`mlos` 0..99、`pord` -1..99（真机观测
//!   `isp∈{0,1}`、`sid≤10812`、`mlos≤9`、`pord∈[-1,11]`，取宽松上界保持正常值）。
//! * 计划未给具体数字的字段（`abnormalityLogs` 的 `id/s/p/ps`、`currentnode` 的
//!   `f/s/nid`、`choiceEventData` 的 `sl/cs/ri/nei`、`unitInfo` 的 `order`、
//!   `unitStatusList` 的 `hp/isp/sp/lv/g/gi/sid/pord/sin`）采用“真机观测范围 +
//!   宽松上界”，只拦截明显异常值；具体数值见对应函数文档。
//! * `updatedEgoGifts` 的 `sn` 与 `un/ul` 同样限 0..999（旧口径一致）。
//! * `egoSkillStockList` 的 `t` 仅接受 `CR/SC/AM/SH/AZ/IN/VI`；`NO`、未知字符串、
//!   缺失或非字符串时将该行 `n` 置 0（不删除行，保持结构位置）。`n` 限 0..120。
//! * RPG 行只改计划列出的字段（`items.count/enabled`、`player.mp`（保留
//!   `int.MinValue = -2147483648`）、`egoStocks.count/attributeType`、
//!   `fieldDrops.count`、`npcKills.killed`），其余列（`seq/del/...`）原样保留。
//! * 字段缺失时：战报/输入统计按文档补齐（`v`、输入统计 8 字段）；结算包中未出现的
//!   字段不主动新增（`missionConditionContexts` 命中 80001 且有战报、以及 `statistics`
//!   命中战报 pid 时会写入对应值）。非数组/非对象容器、非数字标量等损坏输入按下方
//!   各函数说明安全退化且不 panic。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

/// 战报单个单位 HP 上界。
pub const MAX_HP: i64 = 99_999;
/// SP / 理智下界（游戏把理智限制在 -45..45）。
pub const MIN_SP: i64 = -45;
/// SP / 理智上界。
pub const MAX_SP: i64 = 45;
/// 人格等级上界。
pub const MAX_LEVEL: i64 = 99;
/// 人格同步阶段（gacksung）上界。
pub const MAX_UPTIE: i64 = 9;
/// 单次伤害上界。
pub const MAX_HIT_DAMAGE: i64 = 9_999;
/// 单个玩家累计造成/承受伤害上界。
pub const MAX_PLAYER_TOTAL_DAMAGE: i64 = 99_999;
/// 无战报时单条结算伤害统计上界。
pub const MAX_STAT_DAMAGE: i64 = 1_000_000;
/// 罪孽库存（EGO 资源）单值上界（SOM `ego_stock_cap = 120`）。
pub const MAX_EGO_STOCK: i64 = 120;
/// 击杀/使用次数等计数的通用上界。
pub const MAX_KILLS: i64 = 99;
/// 战报回合日志条数上界。
pub const MAX_ROUNDS: usize = 200;
/// 战报单回合 `ba` 单位条数上界。
pub const MAX_UNITS: usize = 32;
/// 战报单位 `bf` 状态条数上界。
pub const MAX_BUFFS: usize = 64;
/// 战报单回合 `sk` 技能条数上界。
pub const MAX_SKILLS: usize = 256;
/// 战报单回合 `dam` 伤害条数上界。
pub const MAX_DAMAGE_EVENTS: usize = 4_096;
/// 战报 `before.egi` 礼物条数上界。
pub const MAX_GIFTS: usize = 64;
/// 战报单位 `egs`（`EgoStartData`）条数上界。
pub const MAX_EGO_STARTS: usize = 16;
/// 战报 `(w,r)` 序号上界。
pub const MAX_BATTLE_SEQ: i64 = 9_999;
/// 关卡结算 `turn` 上界。
pub const MAX_TURN: i64 = 999;
/// 剧情/铁道结算 `clearTurn` 上界。
pub const MAX_CLEAR_TURN: i64 = 9_999;
/// 任务条件 `value` 上界。
pub const MAX_MISSION_VALUE: i64 = 999_999;
/// `MISSION_CONDITION_TYPE.ATTACK_DMG_PER_ONE_SKILL`，其 `value` 与战报 `max_hit` 同源。
pub const MISSION_ATTACK_DAMAGE: i32 = 80_001;
/// RPG 物品/掉落堆叠数上界。
pub const MAX_RPG_ITEM_COUNT: i64 = 9_999;
/// 礼物计数（`un/ul/sn`）上界。
pub const MAX_GIFT_COUNTER: i64 = 999;
/// `MirrorDungeonSaveUnitInfoFormat.mlos` 上界。
pub const MAX_MLOS: i64 = 99;
/// `sid`（皮肤/装备 id）上界（真机观测最高 10812）。
pub const MAX_SKIN_ID: i64 = 999_999;
/// 镜牢 `dungeonunitlist[].ch` 的归一化上界（真机观测为 0..10000）。
pub const MAX_UNIT_CH: i64 = 10_000;
/// 单个丹特能力使用次数上界。
pub const MAX_DANTE_PER_ABILITY: i64 = 99;
/// 丹特能力使用总次数上界（同时写入 `usedDanteAbilityCount`）。
pub const MAX_DANTE_TOTAL: i64 = 999;
/// 输入统计真实计数上界（与 X01 手动模式 0..1e9 一致）。
pub const MAX_INPUT_COUNT: i64 = 1_000_000_000;
/// 战报 JSON 字符串大小保护上界（4 MiB）。
pub const MAX_BATTLE_LOG_BYTES: usize = 4 * 1024 * 1024;
/// 罪孽（sin）代码，顺序同 `ATTRIBUTE_TYPE_FORSERVER` 的 CR..VI。
pub const SIN_CODES: [&str; 7] = ["CR", "SC", "AM", "SH", "AZ", "IN", "VI"];

/// 战报净化后的有界摘要，供结算包同源关联（`statistics`/`missionConditionContexts`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleReport {
    /// 保留的回合日志条数（`logs.len()`，截断后）。
    pub turns: i64,
    /// 净化后单条玩家造成伤害的最大值（供任务条件 80001）。
    pub max_hit: i32,
    /// 我方全部玩家造成伤害总和。
    pub total_dealt: i64,
    /// 我方全部玩家承受伤害总和。
    pub total_taken: i64,
    /// `(人格 id, 造成伤害, 承受伤害)`，按人格 id 升序。
    pub stats: Vec<(i32, i32, i32)>,
    /// 最后一条保留回合日志的 `egs[7]`（已限幅并按 7 项补齐）。
    pub final_egs: [i32; 7],
}

impl BattleReport {
    /// 按玩家人格 id 取 `(gd, rd)`；未映射的玩家返回 `None`。
    pub fn stat_for(&self, personality_id: i32) -> Option<(i32, i32)> {
        self.stats
            .iter()
            .find(|(id, _, _)| *id == personality_id)
            .map(|(_, gd, rd)| (*gd, *rd))
    }
}

/// 净化/解析错误；`code()` 返回稳定的回执码字符串。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SanitizeError {
    /// 战报 JSON 字符串超过 4 MiB 保护上限。
    BattleLogSize,
    /// 战报不是合法 JSON，或根节点不是对象（无法作为 `BattleLogSet`）。
    BattleLogJson,
    /// 战报是合法 JSON 对象，但 `before/logs/...` 的结构与约定不符。
    BattleLogShape,
    /// 战报重新编码失败（实际不会发生，保留错误分支）。
    BattleLogEncode,
    /// 域名 JSON 包装器解析失败。
    Json,
    /// 域名 JSON 包装器的根节点不是对象。
    Shape,
    /// 域名 JSON 包装器重新编码失败。
    Encode,
}

impl SanitizeError {
    /// 稳定错误码：`battle_log_json` / `battle_log_shape` / `battle_log_size` /
    /// `battle_log_encode` / `sanitize_json` / `sanitize_shape` / `sanitize_encode`。
    pub const fn code(self) -> &'static str {
        match self {
            Self::BattleLogSize => "battle_log_size",
            Self::BattleLogJson => "battle_log_json",
            Self::BattleLogShape => "battle_log_shape",
            Self::BattleLogEncode => "battle_log_encode",
            Self::Json => "sanitize_json",
            Self::Shape => "sanitize_shape",
            Self::Encode => "sanitize_encode",
        }
    }
}

impl fmt::Display for SanitizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for SanitizeError {}

// ---------------------------------------------------------------------------
// 通用 JSON 数值工具
// ---------------------------------------------------------------------------

/// 把 `value` 夹到 `[lo, hi]`；整数且在范围内时保持原 `Value` 不变（不改变表示法）。
/// 浮点先向零截断；布尔映射为 0/1；其它类型（字符串/null/数组/对象）按 `lo` 处理。
fn clamp_in_place(value: &mut Value, lo: i64, hi: i64) {
    debug_assert!(lo <= hi);
    if let Value::Number(number) = value {
        if let Some(current) = number.as_i64() {
            if current >= lo && current <= hi {
                return;
            }
            *value = Value::from(current.clamp(lo, hi));
            return;
        }
        if let Some(current) = number.as_u64() {
            let current = if current > i64::MAX as u64 {
                i64::MAX
            } else {
                current as i64
            };
            *value = Value::from(current.clamp(lo, hi));
            return;
        }
        if let Some(current) = number.as_f64() {
            let current = if current.is_finite() {
                current.trunc() as i64
            } else {
                lo
            };
            *value = Value::from(current.clamp(lo, hi));
            return;
        }
        *value = Value::from(lo);
        return;
    }
    if let Value::Bool(flag) = value {
        let current = i64::from(*flag);
        *value = Value::from(current.clamp(lo, hi));
        return;
    }
    *value = Value::from(lo);
}

/// 若对象存在 `key`，把其值限幅到 `[lo, hi]`；缺失时保持不变。
fn clamp_field(object: &mut Map<String, Value>, key: &str, lo: i64, hi: i64) {
    if let Some(value) = object.get_mut(key) {
        clamp_in_place(value, lo, hi);
    }
}

/// 数组元素的数值限幅；非数组时保持原状。
fn clamp_array_items(value: &mut Value, lo: i64, hi: i64) {
    if let Some(items) = value.as_array_mut() {
        for item in items {
            clamp_in_place(item, lo, hi);
        }
    }
}

fn field_i64(object: &Map<String, Value>, key: &str) -> Option<i64> {
    object.get(key).and_then(Value::as_i64)
}

// ---------------------------------------------------------------------------
// 战报（X02-battle）
// ---------------------------------------------------------------------------

fn validate_object_array(value: &Value) -> Result<(), SanitizeError> {
    let Some(items) = value.as_array() else {
        return Err(SanitizeError::BattleLogShape);
    };
    if items.iter().any(|item| !item.is_object()) {
        return Err(SanitizeError::BattleLogShape);
    }
    Ok(())
}

fn validate_battle_log_shape(root: &Map<String, Value>) -> Result<(), SanitizeError> {
    if let Some(before) = root.get("before") {
        let Some(before) = before.as_object() else {
            return Err(SanitizeError::BattleLogShape);
        };
        if let Some(egi) = before.get("egi") {
            validate_object_array(egi)?;
        }
        if let Some(egs) = before.get("egs") {
            if !egs.is_array() {
                return Err(SanitizeError::BattleLogShape);
            }
        }
        if let Some(un) = before.get("un") {
            validate_object_array(un)?;
            for unit in un.as_array().into_iter().flatten() {
                if let Some(egs) = unit.get("egs") {
                    validate_object_array(egs)?;
                }
            }
        }
    }
    let Some(logs) = root.get("logs") else {
        return Err(SanitizeError::BattleLogShape);
    };
    let Some(logs) = logs.as_array() else {
        return Err(SanitizeError::BattleLogShape);
    };
    for log in logs {
        let Some(log) = log.as_object() else {
            return Err(SanitizeError::BattleLogShape);
        };
        if let Some(ba) = log.get("ba") {
            validate_object_array(ba)?;
            for unit in ba.as_array().into_iter().flatten() {
                if let Some(bf) = unit.get("bf") {
                    validate_object_array(bf)?;
                }
            }
        }
        if let Some(sk) = log.get("sk") {
            validate_object_array(sk)?;
        }
        if let Some(dam) = log.get("dam") {
            validate_object_array(dam)?;
        }
        if let Some(egs) = log.get("egs") {
            if !egs.is_array() {
                return Err(SanitizeError::BattleLogShape);
            }
        }
    }
    Ok(())
}

fn sanitize_egs_array(value: &mut Value) {
    let Value::Array(items) = value else {
        return;
    };
    for item in items.iter_mut().take(7) {
        clamp_in_place(item, 0, MAX_EGO_STOCK);
    }
    if items.len() > 7 {
        items.truncate(7);
    }
    while items.len() < 7 {
        items.push(Value::from(0));
    }
}

fn sanitize_before(before: &mut Value, player_pids: &mut HashSet<i64>) {
    let Some(object) = before.as_object_mut() else {
        return;
    };
    clamp_field(object, "t", 0, 16);
    clamp_field(object, "sid", 0, i64::from(i32::MAX));
    clamp_field(object, "f", 0, MAX_TURN);
    if let Some(egs) = object.get_mut("egs") {
        sanitize_egs_array(egs);
    }
    if let Some(egi) = object.get_mut("egi").and_then(Value::as_array_mut) {
        if egi.len() > MAX_GIFTS {
            egi.truncate(MAX_GIFTS);
        }
        for gift in egi.iter_mut() {
            let Some(gift) = gift.as_object_mut() else {
                continue;
            };
            clamp_field(gift, "id", 0, i64::from(i32::MAX));
            clamp_field(gift, "t", 0, i64::from(i32::MAX));
            clamp_field(gift, "un", 0, MAX_GIFT_COUNTER);
            clamp_field(gift, "ul", 0, MAX_GIFT_COUNTER);
        }
    }
    if let Some(un) = object.get_mut("un").and_then(Value::as_array_mut) {
        if un.len() > MAX_UNITS {
            un.truncate(MAX_UNITS);
        }
        for unit in un.iter_mut() {
            let Some(unit) = unit.as_object_mut() else {
                continue;
            };
            clamp_field(unit, "pid", 0, i64::from(i32::MAX));
            clamp_field(unit, "l", 1, MAX_LEVEL);
            clamp_field(unit, "sl", 0, MAX_UPTIE);
            clamp_field(unit, "pn", -1, MAX_UNITS as i64);
            clamp_field(unit, "hp", 1, MAX_HP);
            clamp_field(unit, "mp", MIN_SP, MAX_SP);
            if let Some(pid) = field_i64(unit, "pid") {
                if pid > 0 {
                    player_pids.insert(pid);
                }
            }
            if let Some(egs) = unit.get_mut("egs").and_then(Value::as_array_mut) {
                if egs.len() > MAX_EGO_STARTS {
                    egs.truncate(MAX_EGO_STARTS);
                }
                for ego in egs.iter_mut() {
                    let Some(ego) = ego.as_object_mut() else {
                        continue;
                    };
                    clamp_field(ego, "id", 0, i64::from(i32::MAX));
                    clamp_field(ego, "l", 1, MAX_LEVEL);
                }
            }
        }
    }
}

enum DamageOwner {
    Dealt(i64),
    Taken(i64),
    Unattributed,
}

fn damage_owner(id1: i64, id2: i64, uid_pid: &HashMap<i64, i64>) -> DamageOwner {
    match (uid_pid.get(&id1).copied(), uid_pid.get(&id2).copied()) {
        (Some(pid), None) => DamageOwner::Dealt(pid),
        (None, Some(pid)) => DamageOwner::Taken(pid),
        _ => DamageOwner::Unattributed,
    }
}

/// 净化 `BattleLogSet` JSON 字符串并产出有界摘要。
///
/// 处理顺序：结构校验（`battle_log_shape`）→ `v = 0` → `before` 限幅与列表截断
/// → 回合日志字段限幅与列表截断 → 按玩家 uid/pid 累计伤害超 99999 时向下取整缩放
/// → 生成 [`BattleReport`] → 重新序列化为紧凑 JSON。
///
/// 错误约定：
/// * 超过 [`MAX_BATTLE_LOG_BYTES`] → `battle_log_size`；
/// * 不是合法 JSON，或根节点不是对象 → `battle_log_json`；
/// * 根对象但 `logs` 缺失/非数组、`before` 非对象、`ba/sk/dam/bf/egi/un` 非对象数组、
///   `egs` 非数组等结构不符 → `battle_log_shape`。
///
/// 调用方在 `Err` 时必须保留原日志字符串继续上传，只记录错误码。
pub fn sanitize_battle_log(json: &str) -> Result<(String, BattleReport), SanitizeError> {
    if json.len() > MAX_BATTLE_LOG_BYTES {
        return Err(SanitizeError::BattleLogSize);
    }
    let mut root: Value = serde_json::from_str(json).map_err(|_| SanitizeError::BattleLogJson)?;
    let Some(root_object) = root.as_object_mut() else {
        return Err(SanitizeError::BattleLogJson);
    };
    validate_battle_log_shape(root_object)?;

    root_object.insert("v".to_owned(), Value::from(0));

    let mut player_pids: HashSet<i64> = HashSet::new();
    if let Some(before) = root_object.get_mut("before") {
        sanitize_before(before, &mut player_pids);
    }

    let report = {
        let Some(logs) = root_object
            .get_mut("logs")
            .and_then(Value::as_array_mut)
        else {
            return Err(SanitizeError::BattleLogShape);
        };
        if logs.len() > MAX_ROUNDS {
            logs.truncate(MAX_ROUNDS);
        }

        // 第一遍：字段逐项限幅，同时建立玩家单位 uid → 人格 pid 映射。
        let mut uid_pid: HashMap<i64, i64> = HashMap::new();
        let mut prev_wave = 1_i64;
        let mut prev_round = 1_i64;
        for log in logs.iter_mut() {
            let Some(turn) = log.as_object_mut() else {
                continue;
            };
            clamp_field(turn, "w", 1, MAX_BATTLE_SEQ);
            clamp_field(turn, "r", 1, MAX_BATTLE_SEQ);
            let mut wave = turn.get("w").and_then(Value::as_i64).unwrap_or(1);
            let mut round = turn.get("r").and_then(Value::as_i64).unwrap_or(1);
            if wave < prev_wave {
                wave = prev_wave;
            }
            if wave == prev_wave && round < prev_round {
                round = prev_round;
            }
            if let Some(value) = turn.get_mut("w") {
                *value = Value::from(wave);
            }
            if let Some(value) = turn.get_mut("r") {
                *value = Value::from(round);
            }
            prev_wave = wave;
            prev_round = round;

            if let Some(ba) = turn.get_mut("ba").and_then(Value::as_array_mut) {
                if ba.len() > MAX_UNITS {
                    ba.truncate(MAX_UNITS);
                }
                for unit in ba.iter_mut() {
                    let Some(unit) = unit.as_object_mut() else {
                        continue;
                    };
                    clamp_field(unit, "uid", 0, i64::from(i32::MAX));
                    clamp_field(unit, "id", 0, i64::from(i32::MAX));
                    clamp_field(unit, "hp", 0, MAX_HP);
                    clamp_field(unit, "mp", MIN_SP, MAX_SP);
                    if let Some(bf) = unit.get_mut("bf").and_then(Value::as_array_mut) {
                        if bf.len() > MAX_BUFFS {
                            bf.truncate(MAX_BUFFS);
                        }
                        for buff in bf.iter_mut() {
                            let Some(buff) = buff.as_object_mut() else {
                                continue;
                            };
                            clamp_field(buff, "id", 0, i64::from(i32::MAX));
                            clamp_field(buff, "va", -9_999, 9_999);
                        }
                    }
                    if let (Some(uid), Some(id)) = (field_i64(unit, "uid"), field_i64(unit, "id")) {
                        if player_pids.contains(&id) {
                            uid_pid.insert(uid, id);
                        }
                    }
                }
            }

            if let Some(sk) = turn.get_mut("sk").and_then(Value::as_array_mut) {
                if sk.len() > MAX_SKILLS {
                    sk.truncate(MAX_SKILLS);
                }
                for skill in sk.iter_mut() {
                    let Some(skill) = skill.as_object_mut() else {
                        continue;
                    };
                    clamp_field(skill, "uid", 0, i64::from(i32::MAX));
                    clamp_field(skill, "aid", -1, MAX_KILLS);
                    clamp_field(skill, "sid", 0, i64::from(i32::MAX));
                    clamp_field(skill, "ty", 0, MAX_KILLS);
                    clamp_field(skill, "ta", 0, MAX_KILLS);
                    clamp_field(skill, "i", 0, MAX_KILLS);
                    clamp_field(skill, "aw", 0, MAX_KILLS);
                    clamp_field(skill, "tc", 0, MAX_KILLS);
                }
            }

            if let Some(egs) = turn.get_mut("egs") {
                sanitize_egs_array(egs);
            }

            if let Some(dam) = turn.get_mut("dam").and_then(Value::as_array_mut) {
                if dam.len() > MAX_DAMAGE_EVENTS {
                    dam.truncate(MAX_DAMAGE_EVENTS);
                }
                for entry in dam.iter_mut() {
                    let Some(entry) = entry.as_object_mut() else {
                        continue;
                    };
                    clamp_field(entry, "id1", 0, i64::from(i32::MAX));
                    clamp_field(entry, "id2", 0, i64::from(i32::MAX));
                    clamp_field(entry, "aid", -1, i64::from(i32::MAX));
                    clamp_field(entry, "val", 0, MAX_HIT_DAMAGE);
                    clamp_field(entry, "dst", -1, MAX_KILLS);
                    clamp_field(entry, "bfk", -1, i64::from(i32::MAX));
                }
            }
        }

        // 第二遍：按玩家累计伤害缩放（单条已限 0..9999，累计超 99999 时等比向下取整）。
        let mut dealt_totals: BTreeMap<i64, i64> = BTreeMap::new();
        let mut taken_totals: BTreeMap<i64, i64> = BTreeMap::new();
        if !uid_pid.is_empty() {
            for log in logs.iter() {
                let Some(dam) = log.get("dam").and_then(Value::as_array) else {
                    continue;
                };
                for entry in dam {
                    let (Some(id1), Some(id2), Some(value)) = (
                        entry.get("id1").and_then(Value::as_i64),
                        entry.get("id2").and_then(Value::as_i64),
                        entry.get("val").and_then(Value::as_i64),
                    ) else {
                        continue;
                    };
                    match damage_owner(id1, id2, &uid_pid) {
                        DamageOwner::Dealt(pid) => {
                            *dealt_totals.entry(pid).or_insert(0) += value;
                        }
                        DamageOwner::Taken(pid) => {
                            *taken_totals.entry(pid).or_insert(0) += value;
                        }
                        DamageOwner::Unattributed => {}
                    }
                }
            }
        }
        let mut dealt_scale: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
        for (pid, total) in &dealt_totals {
            if *total > MAX_PLAYER_TOTAL_DAMAGE {
                dealt_scale.insert(*pid, (MAX_PLAYER_TOTAL_DAMAGE, *total));
            }
        }
        let mut taken_scale: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
        for (pid, total) in &taken_totals {
            if *total > MAX_PLAYER_TOTAL_DAMAGE {
                taken_scale.insert(*pid, (MAX_PLAYER_TOTAL_DAMAGE, *total));
            }
        }
        if !dealt_scale.is_empty() || !taken_scale.is_empty() {
            for log in logs.iter_mut() {
                let Some(dam) = log.get_mut("dam").and_then(Value::as_array_mut) else {
                    continue;
                };
                for entry in dam.iter_mut() {
                    let Some(entry) = entry.as_object_mut() else {
                        continue;
                    };
                    let (Some(id1), Some(id2), Some(value)) = (
                        entry.get("id1").and_then(Value::as_i64),
                        entry.get("id2").and_then(Value::as_i64),
                        entry.get("val").and_then(Value::as_i64),
                    ) else {
                        continue;
                    };
                    let scale = match damage_owner(id1, id2, &uid_pid) {
                        DamageOwner::Dealt(pid) => dealt_scale.get(&pid).copied(),
                        DamageOwner::Taken(pid) => taken_scale.get(&pid).copied(),
                        DamageOwner::Unattributed => None,
                    };
                    if let Some((cap, total)) = scale {
                        if value > 0 && total > 0 {
                            let scaled = ((value as i128 * cap as i128) / total as i128) as i64;
                            if let Some(slot) = entry.get_mut("val") {
                                *slot = Value::from(scaled.clamp(0, MAX_HIT_DAMAGE));
                            }
                        }
                    }
                }
            }
        }

        // 第三遍：从净化后的日志生成报告摘要。
        let mut report = BattleReport {
            turns: logs.len() as i64,
            ..BattleReport::default()
        };
        let mut per_pid: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
        let mut max_hit_any = 0_i64;
        for log in logs.iter() {
            let Some(dam) = log.get("dam").and_then(Value::as_array) else {
                continue;
            };
            for entry in dam {
                let (Some(id1), Some(id2), Some(value)) = (
                    entry.get("id1").and_then(Value::as_i64),
                    entry.get("id2").and_then(Value::as_i64),
                    entry.get("val").and_then(Value::as_i64),
                ) else {
                    continue;
                };
                let value = value.clamp(0, MAX_HIT_DAMAGE);
                max_hit_any = max_hit_any.max(value);
                match damage_owner(id1, id2, &uid_pid) {
                    DamageOwner::Dealt(pid) => {
                        let row = per_pid.entry(pid).or_insert((0, 0));
                        row.0 += value;
                        report.max_hit = report.max_hit.max(value as i32);
                    }
                    DamageOwner::Taken(pid) => {
                        let row = per_pid.entry(pid).or_insert((0, 0));
                        row.1 += value;
                    }
                    DamageOwner::Unattributed => {}
                }
            }
        }
        if uid_pid.is_empty() {
            // 没有玩家映射时仍把单次伤害任务值限制在已净化的最大值内。
            report.max_hit = max_hit_any as i32;
        }
        for (pid, (give, received)) in per_pid {
            let give = give.clamp(0, MAX_STAT_DAMAGE);
            let received = received.clamp(0, MAX_STAT_DAMAGE);
            report.total_dealt += give;
            report.total_taken += received;
            report.stats.push((pid as i32, give as i32, received as i32));
        }
        if let Some(last) = logs.last() {
            if let Some(egs) = last.get("egs").and_then(Value::as_array) {
                for (index, value) in egs.iter().take(7).enumerate() {
                    report.final_egs[index] =
                        value.as_i64().unwrap_or(0).clamp(0, MAX_EGO_STOCK) as i32;
                }
            }
        }
        report
    };

    let text = serde_json::to_string(&root).map_err(|_| SanitizeError::BattleLogEncode)?;
    Ok((text, report))
}

// ---------------------------------------------------------------------------
// 输入统计（X02-in）与 platform 归一（X02-other）
// ---------------------------------------------------------------------------

/// platform 字符串归一：去掉任意层 `-modded` 后缀后，`proton` → `proton`，
/// 其余（含 `windows`、空串、未知值）→ `windows`。大小写不敏感、忽略首尾空白。
pub fn normalize_platform(platform: &str) -> &'static str {
    let mut base = platform.trim();
    while base.len() >= 7 && base[base.len() - 7..].eq_ignore_ascii_case("-modded") {
        base = &base[..base.len() - 7];
    }
    if base.eq_ignore_ascii_case("proton") {
        "proton"
    } else {
        "windows"
    }
}

/// 把字符串字段 `platform` 归一为 `windows`/`proton`；非字符串（或缺失值）写回 `windows`。
pub fn sanitize_platform_field(value: &mut Value) {
    let normalized = value
        .as_str()
        .map(normalize_platform)
        .unwrap_or("windows");
    *value = Value::String(normalized.to_owned());
}

/// 合成比例：`synthetic / (real + synthetic)`；分母为 0 时返回 0.0（不产生 NaN）。
/// 计数应先经非负限幅；本函数按传入值直接计算，供 X01/X02 共用口径测试。
pub fn synthetic_ratio(real: i64, synthetic: i64) -> f64 {
    let denominator = real as i128 + synthetic as i128;
    if denominator == 0 {
        0.0
    } else {
        synthetic as f64 / denominator as f64
    }
}

fn ensure_input_count(object: &mut Map<String, Value>, key: &str) {
    match object.get_mut(key) {
        Some(value) => clamp_in_place(value, 0, MAX_INPUT_COUNT),
        None => {
            object.insert(key.to_owned(), Value::from(0));
        }
    }
}

/// 规范化 `MirrorDungeonInputAnalytics` 的 8 个字段（参数是 analytics 对象本身）。
///
/// 规则：`duration` 有限且非负（否则 0.0）；`mouseReal/keyReal` 限 0..1e9；
/// `mouseSynthetic/keySynthetic` 恒置 0；两个 ratio 按最终计数重算
/// `synthetic/(real+synthetic)`（分母 0→0.0，合成归零后结果即 0.0）；`platform`
/// 按 [`normalize_platform`] 归一。缺失字段补齐为默认值（0 / 0.0 / windows）。
/// 非对象输入不修改（由调用方保证对象形状）。结果幂等。
pub fn sanitize_input_analytics(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };

    match object.get_mut("duration") {
        Some(duration) => {
            let valid = duration
                .as_f64()
                .map(|number| number.is_finite() && number >= 0.0)
                .unwrap_or(false)
                && duration.is_number();
            if !valid {
                *duration = Value::from(0.0);
            }
        }
        None => {
            object.insert("duration".to_owned(), Value::from(0.0));
        }
    }

    ensure_input_count(object, "mouseReal");
    ensure_input_count(object, "keyReal");
    // 合成计数归零（无论原值/类型）。
    object.insert("mouseSynthetic".to_owned(), Value::from(0));
    object.insert("keySynthetic".to_owned(), Value::from(0));

    let mouse_real = field_i64(object, "mouseReal").unwrap_or(0);
    let mouse_synthetic = field_i64(object, "mouseSynthetic").unwrap_or(0);
    let key_real = field_i64(object, "keyReal").unwrap_or(0);
    let key_synthetic = field_i64(object, "keySynthetic").unwrap_or(0);
    object.insert(
        "mouseSyntheticRatio".to_owned(),
        Value::from(synthetic_ratio(mouse_real, mouse_synthetic)),
    );
    object.insert(
        "keySyntheticRatio".to_owned(),
        Value::from(synthetic_ratio(key_real, key_synthetic)),
    );

    let platform = object
        .get("platform")
        .and_then(Value::as_str)
        .map(normalize_platform)
        .unwrap_or("windows");
    object.insert("platform".to_owned(), Value::String(platform.to_owned()));
}

// ---------------------------------------------------------------------------
// 结算/关卡/剧情/铁道字段清理辅助
// ---------------------------------------------------------------------------

/// 镜子结算 `clearTurn` 恒写 0（真机核实；游戏构造器不赋值）。
pub fn sanitize_clear_turn(value: &mut Value) {
    *value = Value::from(0);
}

/// 剧情/铁道结算 `clearTurn` 限 0..9999（负值归 0）。
pub fn sanitize_bounded_clear_turn(value: &mut Value) {
    clamp_in_place(value, 0, MAX_CLEAR_TURN);
}

/// 关卡结算 `turn` 限 0..999（负值归 0）。
pub fn sanitize_stage_turn(value: &mut Value) {
    clamp_in_place(value, 0, MAX_TURN);
}

/// `noderesult` 限 0/1（有界但不翻转结果；非数字按 0）。
pub fn sanitize_noderesult(value: &mut Value) {
    clamp_in_place(value, 0, 1);
}

/// `battlePassParameters`：`enemyKillCount` 限 0..99，
/// `abnormalityKillCount` 限 0..`enemyKillCount`；`isUsed*` 布尔原样保留。
pub fn sanitize_battle_pass_parameters(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    clamp_field(object, "enemyKillCount", 0, MAX_KILLS);
    let enemy = field_i64(object, "enemyKillCount").unwrap_or(0);
    if object.contains_key("abnormalityKillCount") {
        clamp_field(object, "abnormalityKillCount", 0, enemy);
    }
}

/// 结算伤害统计行（`statistics` / `damageStatistics`）。
///
/// 每行对象：`id` 限 0..i32::MAX；有 [`BattleReport`] 且 `report.stat_for(id)` 命中时
/// 直接写入同源 `gd/rd`（字段缺失也会补上）；未命中或无战报时 `gd` 限
/// 0..1_000_000、`rd` 限 0..gd（`rd` 缺失则不改）。非对象行跳过，幂等。
pub fn sanitize_statistics(value: &mut Value, report: Option<&BattleReport>) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "id", 0, i64::from(i32::MAX));
        let id = field_i64(object, "id").unwrap_or(0) as i32;
        if let Some((give, received)) = report.and_then(|report| report.stat_for(id)) {
            object.insert("gd".to_owned(), Value::from(give));
            object.insert("rd".to_owned(), Value::from(received));
            continue;
        }
        if let Some(gd) = object.get_mut("gd") {
            clamp_in_place(gd, 0, MAX_STAT_DAMAGE);
        }
        let give = field_i64(object, "gd").unwrap_or(0);
        if let Some(rd) = object.get_mut("rd") {
            clamp_in_place(rd, 0, give);
        }
    }
}

/// `damageStatistics` 与 `statistics` 同口径（关卡结算使用该字段名）。
pub fn sanitize_damage_statistics(value: &mut Value, report: Option<&BattleReport>) {
    sanitize_statistics(value, report);
}

/// `missionConditionContexts`：`value` 限 0..999_999；`type == 80001`
/// （`ATTACK_DMG_PER_ONE_SKILL`）且有战报时改写为 `report.max_hit`（同源，缺失时补齐）。
/// 兼容 `{id,type,value}` 与 `{type,target1,target2,target3,value}`，其它字段原样保留。
pub fn sanitize_mission_condition_contexts(value: &mut Value, report: Option<&BattleReport>) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        let kind = field_i64(object, "type");
        if kind == Some(i64::from(MISSION_ATTACK_DAMAGE)) {
            if let Some(report) = report {
                let hit = i64::from(report.max_hit.max(0)).clamp(0, MAX_MISSION_VALUE);
                object.insert("value".to_owned(), Value::from(hit));
                continue;
            }
        }
        if let Some(slot) = object.get_mut("value") {
            clamp_in_place(slot, 0, MAX_MISSION_VALUE);
        }
    }
}

/// `abnormalityLogs`：`id` 非负、`k` 限 0..99；`s/p` 列表元素非负；
/// `ps[].id` 非负、`ps[].atrr/atkr` 元素非负。超出则改写，其余字段保留。
pub fn sanitize_abnormality_logs(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        let max_id = i64::from(i32::MAX);
        clamp_field(object, "id", 0, max_id);
        clamp_field(object, "k", 0, MAX_KILLS);
        for key in ["s", "p"] {
            if let Some(items) = object.get_mut(key) {
                clamp_array_items(items, 0, max_id);
            }
        }
        if let Some(parts) = object.get_mut("ps").and_then(Value::as_array_mut) {
            for part in parts.iter_mut() {
                let Some(part) = part.as_object_mut() else {
                    continue;
                };
                clamp_field(part, "id", 0, max_id);
                for key in ["atrr", "atkr"] {
                    if let Some(items) = part.get_mut(key) {
                        clamp_array_items(items, 0, max_id);
                    }
                }
            }
        }
    }
}

/// `egoSkillStockList`（镜子/剧情）与铁道 `RailwayEGOStockFormat` 共享的库存行清理：
/// `t` 必须是 [`SIN_CODES`] 之一，否则该行 `n` 置 0；`n` 限 0..120。
pub fn sanitize_ego_skill_stock_list(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "n", 0, MAX_EGO_STOCK);
        let known = object
            .get("t")
            .and_then(Value::as_str)
            .map(|code| SIN_CODES.contains(&code))
            .unwrap_or(false);
        if !known {
            match object.get_mut("n") {
                Some(slot) => *slot = Value::from(0),
                None => {
                    object.insert("n".to_owned(), Value::from(0));
                }
            }
        }
    }
}

/// `updatedEgoGifts`（以及 `DungeonMapEgoGiftFormat` 列表）：`un/ul/sn` 限 0..999，
/// `id` 非负，`pids` 元素非负；其余字段保留。
pub fn sanitize_updated_ego_gifts(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        let max_id = i64::from(i32::MAX);
        clamp_field(object, "id", 0, max_id);
        if let Some(pids) = object.get_mut("pids") {
            clamp_array_items(pids, 0, max_id);
        }
        for key in ["un", "ul", "sn"] {
            clamp_field(object, key, 0, MAX_GIFT_COUNTER);
        }
    }
}

/// `dungeonunitlist` / `dungeonUnitList` 单位行清理（镜子、剧情、单位同步包共用）。
///
/// 字段：`pid` 非负；`mhos` 0..99999；`ch` 0..max(10000, mhos)（真机 `mhos=0` 且
/// `ch` 为 0..10000）；`cm` -45..45；`l` 1..99；`g` 0..9；`isp` 0..1；
/// `sid` 0..999_999；`mlos` 0..99；`pord` -1..99；`es[]` 的 `id` 非负、`g` 0..9、
/// `idx` 0..99；`upidx` 元素非负；剧情单位额外的 `gi` 限 -1..9、`order` 限 -1..99，
/// 其它字段原样保留。
pub fn sanitize_dungeon_unit_list(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    let max_id = i64::from(i32::MAX);
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "pid", 0, max_id);
        clamp_field(object, "mhos", 0, MAX_HP);
        let mhos = field_i64(object, "mhos").unwrap_or(0);
        let ch_upper = if mhos > MAX_UNIT_CH { mhos } else { MAX_UNIT_CH };
        clamp_field(object, "ch", 0, ch_upper);
        clamp_field(object, "cm", MIN_SP, MAX_SP);
        clamp_field(object, "l", 1, MAX_LEVEL);
        clamp_field(object, "g", 0, MAX_UPTIE);
        clamp_field(object, "isp", 0, 1);
        clamp_field(object, "sid", 0, MAX_SKIN_ID);
        clamp_field(object, "mlos", 0, MAX_MLOS);
        clamp_field(object, "pord", -1, MAX_KILLS);
        clamp_field(object, "gi", -1, MAX_UPTIE);
        clamp_field(object, "order", -1, MAX_KILLS);
        if let Some(egos) = object.get_mut("es").and_then(Value::as_array_mut) {
            for ego in egos.iter_mut() {
                let Some(ego) = ego.as_object_mut() else {
                    continue;
                };
                clamp_field(ego, "id", 0, max_id);
                clamp_field(ego, "g", 0, MAX_UPTIE);
                clamp_field(ego, "idx", 0, MAX_KILLS);
            }
        }
        if let Some(upidx) = object.get_mut("upidx") {
            clamp_array_items(upidx, 0, max_id);
        }
    }
}

/// `currentnode`（`DungeonMapNodeFormat`）：`f` 0..999、`s` 0..9999、`nid` 0..i32::MAX。
pub fn sanitize_current_node(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    clamp_field(object, "f", 0, 999);
    clamp_field(object, "s", 0, 9_999);
    clamp_field(object, "nid", 0, i64::from(i32::MAX));
}

/// `choiceEventData`（`DungeonChoiceEventSaveDataFormat`）：`sl` 元素非负；
/// `cs` -1..99；`ri` -1..999；`nei`（新版本字段）0..999。
pub fn sanitize_choice_event_data(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if let Some(sl) = object.get_mut("sl") {
        clamp_array_items(sl, 0, i64::from(i32::MAX));
    }
    clamp_field(object, "cs", -1, MAX_KILLS);
    clamp_field(object, "ri", -1, 999);
    clamp_field(object, "nei", 0, 999);
}

/// 关卡单位 `unitInfo`（`UserStageStatisticPersonalityFormat` 列表）：
/// `id` 非负；`level` 1..99；`gacksung` 0..9；`order` -1..99；`isrental/isdead` 0..1；
/// `skinId` 0..999_999；`egos[].id` 非负、`egos[].gacksung` 0..9。
pub fn sanitize_unit_info(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    let max_id = i64::from(i32::MAX);
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "id", 0, max_id);
        clamp_field(object, "level", 1, MAX_LEVEL);
        clamp_field(object, "gacksung", 0, MAX_UPTIE);
        clamp_field(object, "order", -1, MAX_KILLS);
        clamp_field(object, "isrental", 0, 1);
        clamp_field(object, "isdead", 0, 1);
        clamp_field(object, "skinId", 0, MAX_SKIN_ID);
        if let Some(egos) = object.get_mut("egos").and_then(Value::as_array_mut) {
            for ego in egos.iter_mut() {
                let Some(ego) = ego.as_object_mut() else {
                    continue;
                };
                clamp_field(ego, "id", 0, max_id);
                clamp_field(ego, "gacksung", 0, MAX_UPTIE);
            }
        }
    }
}

/// 铁道单位 `unitStatusList`（`RailwayUnitStatusFormat` 列表）：
/// `pid` 非负；`hp` 0..99999；`mp` -45..45；`isp` 0..1；`sp`（支援标记）0..1；
/// `lv` 1..99；`g` 0..9；`gi` -1..9；`sid` 0..999_999；`pord` -1..99；
/// `egos[]`（`id/g/idx`）同 [`sanitize_dungeon_unit_list`]；
/// `sin.sp/cs` 元素 -1..i32::MAX、`sin.rs` 0..999_999。
pub fn sanitize_unit_status_list(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    let max_id = i64::from(i32::MAX);
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "pid", 0, max_id);
        clamp_field(object, "hp", 0, MAX_HP);
        clamp_field(object, "mp", MIN_SP, MAX_SP);
        clamp_field(object, "isp", 0, 1);
        clamp_field(object, "sp", 0, 1);
        clamp_field(object, "lv", 1, MAX_LEVEL);
        clamp_field(object, "g", 0, MAX_UPTIE);
        clamp_field(object, "gi", -1, MAX_UPTIE);
        clamp_field(object, "sid", 0, MAX_SKIN_ID);
        clamp_field(object, "pord", -1, MAX_KILLS);
        if let Some(egos) = object.get_mut("egos").and_then(Value::as_array_mut) {
            for ego in egos.iter_mut() {
                let Some(ego) = ego.as_object_mut() else {
                    continue;
                };
                clamp_field(ego, "id", 0, max_id);
                clamp_field(ego, "g", 0, MAX_UPTIE);
                clamp_field(ego, "idx", 0, MAX_KILLS);
            }
        }
        if let Some(sin) = object.get_mut("sin").and_then(Value::as_object_mut) {
            for key in ["sp", "cs"] {
                if let Some(items) = sin.get_mut(key) {
                    clamp_array_items(items, -1, max_id);
                }
            }
            clamp_field(sin, "rs", 0, MAX_MISSION_VALUE);
        }
    }
}

/// `danteAbilityUsageLogs`：逐条 `count` 限 0..99；总和超过 999 时按比例向下取整缩放
/// 并补足余数（保证总和恰为 999、每条 ≤99），返回净化后的总和（≤999）。
/// 非数组返回 0；非对象条目跳过；缺失 `count` 的条目按 0 计。
pub fn sanitize_dante_ability_usage_logs(logs: &mut Value) -> i64 {
    let Some(entries) = logs.as_array_mut() else {
        return 0;
    };
    // (entry index, count)
    let mut counts: Vec<(usize, i64)> = Vec::new();
    let mut total = 0_i64;
    for (index, entry) in entries.iter_mut().enumerate() {
        let Some(object) = entry.as_object_mut() else {
            continue;
        };
        if let Some(slot) = object.get_mut("count") {
            clamp_in_place(slot, 0, MAX_DANTE_PER_ABILITY);
            let count = slot.as_i64().unwrap_or(0);
            if count > 0 {
                total += count;
                counts.push((index, count));
            }
        }
    }
    if total <= MAX_DANTE_TOTAL {
        return total;
    }
    let mut scaled_total = 0_i64;
    for (index, count) in counts.iter_mut() {
        let scaled = (*count * MAX_DANTE_TOTAL) / total;
        *count = scaled;
        scaled_total += scaled;
        if let Some(object) = entries.get_mut(*index).and_then(Value::as_object_mut) {
            if let Some(slot) = object.get_mut("count") {
                *slot = Value::from(scaled);
            }
        }
    }
    let mut remainder = MAX_DANTE_TOTAL - scaled_total;
    for (index, count) in counts.iter_mut() {
        if remainder <= 0 {
            break;
        }
        if *count < MAX_DANTE_PER_ABILITY {
            *count += 1;
            remainder -= 1;
            scaled_total += 1;
            if let Some(object) = entries.get_mut(*index).and_then(Value::as_object_mut) {
                if let Some(slot) = object.get_mut("count") {
                    *slot = Value::from(*count);
                }
            }
        }
    }
    scaled_total
}

/// 写入/限幅 `usedDanteAbilityCount`：给定日志总和时直接对齐为该总和（0..999），
/// 否则（日志不可用）限 0..999。
pub fn sanitize_used_dante_ability_count(count: &mut Value, logs_total: Option<i64>) {
    match logs_total {
        Some(total) => *count = Value::from(total.clamp(0, MAX_DANTE_TOTAL)),
        None => clamp_in_place(count, 0, MAX_DANTE_TOTAL),
    }
}

/// 同时处理容器对象（整包或包含这两个键的对象）中的
/// `danteAbilityUsageLogs` 与 `usedDanteAbilityCount`：
/// 若日志字段存在且为数组，则重算逐步总和（≤999）并把 `usedDanteAbilityCount`
/// 对齐为该总和；若日志字段缺失/非数组，则仅把 `usedDanteAbilityCount` 限 0..999。
pub fn sanitize_dante_ability_fields(container: &mut Value) {
    let Some(object) = container.as_object_mut() else {
        return;
    };
    let logs_total = if object.contains_key("danteAbilityUsageLogs") {
        match object.get_mut("danteAbilityUsageLogs") {
            Some(value) if value.is_array() => Some(sanitize_dante_ability_usage_logs(value)),
            _ => None,
        }
    } else {
        None
    };
    if let Some(count) = object.get_mut("usedDanteAbilityCount") {
        sanitize_used_dante_ability_count(count, logs_total);
    }
}

// ---------------------------------------------------------------------------
// RPG 存档行（X02-rpg）
// ---------------------------------------------------------------------------

/// `items[]`：`count` 限 0..9999，`enabled` 限 0/1；其余列保留。
pub fn sanitize_rpg_items(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "count", 0, MAX_RPG_ITEM_COUNT);
        clamp_field(object, "enabled", 0, 1);
    }
}

/// `player[]`：`mp` 限 -45..45，但保留 `int.MinValue`（-2147483648）哨兵值。
pub fn sanitize_rpg_player(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    let sentinel = i64::from(i32::MIN);
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        if let Some(mp) = object.get_mut("mp") {
            if mp.as_i64() == Some(sentinel) {
                continue;
            }
            clamp_in_place(mp, MIN_SP, MAX_SP);
        }
    }
}

/// `egoStocks[]`：`count` 限 0..120，`attributeType` 限 0..12。
pub fn sanitize_rpg_ego_stocks(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "count", 0, MAX_EGO_STOCK);
        clamp_field(object, "attributeType", 0, 12);
    }
}

/// `fieldDrops[]`：`count` 限 0..9999。
pub fn sanitize_rpg_field_drops(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "count", 0, MAX_RPG_ITEM_COUNT);
    }
}

/// `npcKills[]`：`killed` 限 0..99。
pub fn sanitize_rpg_npc_kills(value: &mut Value) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut() {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        clamp_field(object, "killed", 0, MAX_KILLS);
    }
}

// ---------------------------------------------------------------------------
// 包级统一入口
// ---------------------------------------------------------------------------

fn for_each_field<F: FnMut(&mut Value)>(value: &mut Value, keys: &[&str], mut apply: F) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    for key in keys {
        if let Some(field) = object.get_mut(*key) {
            apply(field);
        }
    }
}

/// X02-settle：`ReqPacket_ExitMirrorDungeonMapNode` 整包净化。
/// 覆盖 `currentnode`、`choiceEventData`、`dungeonunitlist/dungeonUnitList`、
/// `noderesult`、`battlePassParameters`、`abnormalityLogs`、`egoSkillStockList`、
/// `updatedEgoGifts`、`statistics`、`usedDanteAbilityCount`/`danteAbilityUsageLogs`、
/// `clearTurn`（恒 0）、`missionConditionContexts`、`inputAnalytics`。
/// `report` 用于 `statistics` 与 80001 任务条件同源；无战报传 `None`。
pub fn sanitize_exit_mirror_dungeon_map_node(
    packet: &mut Value,
    report: Option<&BattleReport>,
) {
    if !packet.is_object() {
        return;
    }
    for_each_field(packet, &["currentnode"], sanitize_current_node);
    for_each_field(packet, &["choiceEventData"], sanitize_choice_event_data);
    for_each_field(
        packet,
        &["dungeonunitlist", "dungeonUnitList"],
        sanitize_dungeon_unit_list,
    );
    for_each_field(packet, &["noderesult"], sanitize_noderesult);
    for_each_field(
        packet,
        &["battlePassParameters"],
        sanitize_battle_pass_parameters,
    );
    for_each_field(packet, &["abnormalityLogs"], sanitize_abnormality_logs);
    for_each_field(packet, &["egoSkillStockList"], sanitize_ego_skill_stock_list);
    for_each_field(packet, &["updatedEgoGifts"], sanitize_updated_ego_gifts);
    for_each_field(packet, &["statistics"], |field| {
        sanitize_statistics(field, report)
    });
    sanitize_dante_ability_fields(packet);
    for_each_field(packet, &["clearTurn"], sanitize_clear_turn);
    for_each_field(packet, &["missionConditionContexts"], |field| {
        sanitize_mission_condition_contexts(field, report)
    });
    for_each_field(packet, &["inputAnalytics"], sanitize_input_analytics);
}

/// X02-settle：`ReqPacket_UpdateMirrorDungeonMapNode` 整包净化。
/// 覆盖 `currentnode`、`choiceEventData`、`dungeonUnitList/dungeonunitlist`、
/// `updatedEgoGifts`。`report` 当前未使用（保留统一签名）。
pub fn sanitize_update_mirror_dungeon_map_node(
    packet: &mut Value,
    _report: Option<&BattleReport>,
) {
    if !packet.is_object() {
        return;
    }
    for_each_field(packet, &["currentnode"], sanitize_current_node);
    for_each_field(packet, &["choiceEventData"], sanitize_choice_event_data);
    for_each_field(
        packet,
        &["dungeonUnitList", "dungeonunitlist"],
        sanitize_dungeon_unit_list,
    );
    for_each_field(packet, &["updatedEgoGifts"], sanitize_updated_ego_gifts);
}

/// X02-settle：`ReqPacket_UpdateMirrorDungeonUnits` 整包净化。
/// 覆盖 `dungeonunitlist/dungeonUnitList`。`report` 当前未使用（保留统一签名）。
pub fn sanitize_update_mirror_dungeon_units(
    packet: &mut Value,
    _report: Option<&BattleReport>,
) {
    if !packet.is_object() {
        return;
    }
    for_each_field(
        packet,
        &["dungeonunitlist", "dungeonUnitList"],
        sanitize_dungeon_unit_list,
    );
}

/// X02-stage：`ReqPacket_ExitStageBattle` 整包净化。
/// 覆盖 `turn`（0..999）、`battlePassParameters`、`abnormalityLogs`、
/// `missionConditionContexts`、`damageStatistics`/`statistics`、
/// `unitInfo`、`usedDanteAbilityCount`/`danteAbilityUsageLogs`。
pub fn sanitize_exit_stage_battle(packet: &mut Value, report: Option<&BattleReport>) {
    if !packet.is_object() {
        return;
    }
    for_each_field(packet, &["turn"], sanitize_stage_turn);
    for_each_field(
        packet,
        &["battlePassParameters"],
        sanitize_battle_pass_parameters,
    );
    for_each_field(packet, &["abnormalityLogs"], sanitize_abnormality_logs);
    for_each_field(packet, &["missionConditionContexts"], |field| {
        sanitize_mission_condition_contexts(field, report)
    });
    for_each_field(packet, &["damageStatistics", "statistics"], |field| {
        sanitize_statistics(field, report)
    });
    for_each_field(packet, &["unitInfo"], sanitize_unit_info);
    sanitize_dante_ability_fields(packet);
}

/// X02-stage：`ReqPacket_ExitStoryDungeonMapNode` 整包净化。
/// 覆盖 `noderesult`、`choiceEventData`、`dungeonunitlist/dungeonUnitList`、
/// `battlePassParameters`、`abnormalityLogs`、`egoSkillStockList`、
/// `updatedEgoGifts`、`statistics`、`missionConditionContexts`（若存在）、
/// `danteAbilityUsageLogs`、`clearTurn`（0..9999）。
pub fn sanitize_exit_story_dungeon_map_node(packet: &mut Value, report: Option<&BattleReport>) {
    if !packet.is_object() {
        return;
    }
    for_each_field(packet, &["noderesult"], sanitize_noderesult);
    for_each_field(packet, &["choiceEventData"], sanitize_choice_event_data);
    for_each_field(
        packet,
        &["dungeonunitlist", "dungeonUnitList"],
        sanitize_dungeon_unit_list,
    );
    for_each_field(
        packet,
        &["battlePassParameters"],
        sanitize_battle_pass_parameters,
    );
    for_each_field(packet, &["abnormalityLogs"], sanitize_abnormality_logs);
    for_each_field(packet, &["egoSkillStockList"], sanitize_ego_skill_stock_list);
    for_each_field(packet, &["updatedEgoGifts"], sanitize_updated_ego_gifts);
    for_each_field(packet, &["statistics"], |field| {
        sanitize_statistics(field, report)
    });
    for_each_field(packet, &["missionConditionContexts"], |field| {
        sanitize_mission_condition_contexts(field, report)
    });
    sanitize_dante_ability_fields(packet);
    for_each_field(packet, &["clearTurn"], sanitize_bounded_clear_turn);
}

/// X02-stage：`ReqPacket_ExitRailwayDungeonNode` 整包净化。
/// 覆盖 `unitStatusList`、`egoSkillStockList`、`battlePassParameters`、
/// `abnormalityLogs`、`statistics`、`danteAbilityUsageLogs`、
/// `clearTurn`（0..9999）。
pub fn sanitize_exit_railway_dungeon_node(packet: &mut Value, report: Option<&BattleReport>) {
    if !packet.is_object() {
        return;
    }
    for_each_field(packet, &["unitStatusList"], sanitize_unit_status_list);
    for_each_field(packet, &["egoSkillStockList"], sanitize_ego_skill_stock_list);
    for_each_field(
        packet,
        &["battlePassParameters"],
        sanitize_battle_pass_parameters,
    );
    for_each_field(packet, &["abnormalityLogs"], sanitize_abnormality_logs);
    for_each_field(packet, &["statistics"], |field| {
        sanitize_statistics(field, report)
    });
    sanitize_dante_ability_fields(packet);
    for_each_field(packet, &["clearTurn"], sanitize_bounded_clear_turn);
}

/// X02-rpg：`ReqPacket_Chapter10RPGUpdateSaveData` 整包净化。
/// 覆盖 `items`、`player`、`egoStocks`、`fieldDrops`、`npcKills`。
pub fn sanitize_rpg_update_save_data(packet: &mut Value) {
    if !packet.is_object() {
        return;
    }
    for_each_field(packet, &["items"], sanitize_rpg_items);
    for_each_field(packet, &["player"], sanitize_rpg_player);
    for_each_field(packet, &["egoStocks"], sanitize_rpg_ego_stocks);
    for_each_field(packet, &["fieldDrops"], sanitize_rpg_field_drops);
    for_each_field(packet, &["npcKills"], sanitize_rpg_npc_kills);
}

/// X02 域枚举，供 [`sanitize_domain_json`] 选择统一入口。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SanitizeDomain {
    /// `MirrorDungeonInputAnalytics` 对象本身（X02-in）。
    InputAnalytics,
    /// `ReqPacket_ExitMirrorDungeonMapNode`（X02-settle）。
    ExitMirrorDungeonMapNode,
    /// `ReqPacket_UpdateMirrorDungeonMapNode`（X02-settle）。
    UpdateMirrorDungeonMapNode,
    /// `ReqPacket_UpdateMirrorDungeonUnits`（X02-settle）。
    UpdateMirrorDungeonUnits,
    /// `ReqPacket_ExitStageBattle`（X02-stage）。
    ExitStageBattle,
    /// `ReqPacket_ExitStoryDungeonMapNode`（X02-stage）。
    ExitStoryDungeonMapNode,
    /// `ReqPacket_ExitRailwayDungeonNode`（X02-stage）。
    ExitRailwayDungeonNode,
    /// `ReqPacket_Chapter10RPGUpdateSaveData`（X02-rpg）。
    RpgUpdateSaveData,
}

impl SanitizeDomain {
    /// 稳定域名标识，供日志/审计使用。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InputAnalytics => "input_analytics",
            Self::ExitMirrorDungeonMapNode => "exit_mirror_dungeon_map_node",
            Self::UpdateMirrorDungeonMapNode => "update_mirror_dungeon_map_node",
            Self::UpdateMirrorDungeonUnits => "update_mirror_dungeon_units",
            Self::ExitStageBattle => "exit_stage_battle",
            Self::ExitStoryDungeonMapNode => "exit_story_dungeon_map_node",
            Self::ExitRailwayDungeonNode => "exit_railway_dungeon_node",
            Self::RpgUpdateSaveData => "rpg_update_save_data",
        }
    }

    /// 对已解析的 JSON 对象执行对应域的净化。
    pub fn sanitize(self, value: &mut Value, report: Option<&BattleReport>) {
        match self {
            Self::InputAnalytics => sanitize_input_analytics(value),
            Self::ExitMirrorDungeonMapNode => {
                sanitize_exit_mirror_dungeon_map_node(value, report)
            }
            Self::UpdateMirrorDungeonMapNode => {
                sanitize_update_mirror_dungeon_map_node(value, report)
            }
            Self::UpdateMirrorDungeonUnits => sanitize_update_mirror_dungeon_units(value, report),
            Self::ExitStageBattle => sanitize_exit_stage_battle(value, report),
            Self::ExitStoryDungeonMapNode => {
                sanitize_exit_story_dungeon_map_node(value, report)
            }
            Self::ExitRailwayDungeonNode => {
                sanitize_exit_railway_dungeon_node(value, report)
            }
            Self::RpgUpdateSaveData => sanitize_rpg_update_save_data(value),
        }
    }
}

/// 域名 JSON 包装器：`json` 必须是对象；解析失败返回 `sanitize_json`，根不是对象
/// 返回 `sanitize_shape`，净化后重新编码为紧凑 JSON。幂等。
/// （战报使用单独的 [`sanitize_battle_log`]，不在本枚举内。）
pub fn sanitize_domain_json(
    domain: SanitizeDomain,
    json: &str,
    report: Option<&BattleReport>,
) -> Result<String, SanitizeError> {
    let mut value: Value = serde_json::from_str(json).map_err(|_| SanitizeError::Json)?;
    if !value.is_object() {
        return Err(SanitizeError::Shape);
    }
    domain.sanitize(&mut value, report);
    serde_json::to_string(&value).map_err(|_| SanitizeError::Encode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: &str) -> Value {
        serde_json::from_str(value).expect("valid JSON")
    }

    fn sanitize_twice(mut value: Value, apply: impl Fn(&mut Value)) -> Value {
        apply(&mut value);
        let first = value.clone();
        apply(&mut value);
        assert_eq!(first, value, "sanitizer must be idempotent");
        value
    }

    fn normal_battle_log() -> Value {
        json!({
            "v": 0,
            "before": {
                "t": 3,
                "sid": 10101,
                "f": 1,
                "egi": [{"id": 1, "t": 0, "un": 1, "ul": 0}],
                "egs": [0, 1, 2, 3, 0, 0, 4],
                "un": [
                    {"pid": 10101, "l": 40, "sl": 4, "pn": 0, "hp": 200, "mp": 0,
                     "egs": [{"id": 20101, "l": 1}]},
                    {"pid": 10102, "l": 40, "sl": 4, "pn": 1, "hp": 180, "mp": 10, "egs": []}
                ]
            },
            "logs": [
                {
                    "w": 1, "r": 1,
                    "ba": [
                        {"uid": 11, "id": 10101, "hp": 200, "mp": 0, "bf": [{"id": 5, "va": 2}]},
                        {"uid": 12, "id": 10102, "hp": 180, "mp": 10, "bf": []},
                        {"uid": 1001, "id": 9001, "hp": 5000, "mp": 0, "bf": []}
                    ],
                    "sk": [{"uid": 11, "aid": 1, "sid": 20101, "ty": 1, "ta": 0, "i": 0, "aw": 1, "tc": 1}],
                    "egs": [0, 1, 2, 3, 0, 0, 4],
                    "dam": [
                        {"id1": 11, "id2": 1001, "aid": 1, "val": 120, "dst": 0, "bfk": -1},
                        {"id1": 12, "id2": 1001, "aid": 1, "val": 80, "dst": 0, "bfk": -1},
                        {"id1": 1001, "id2": 11, "aid": 1, "val": 15, "dst": 1, "bfk": -1}
                    ]
                },
                {
                    "w": 1, "r": 2,
                    "ba": [
                        {"uid": 11, "id": 10101, "hp": 185, "mp": 5, "bf": []},
                        {"uid": 12, "id": 10102, "hp": 180, "mp": 10, "bf": []}
                    ],
                    "sk": [],
                    "egs": [0, 0, 3, 3, 0, 0, 4],
                    "dam": [
                        {"id1": 11, "id2": 1001, "aid": 1, "val": 100, "dst": 0, "bfk": -1}
                    ]
                },
                {
                    "w": 2, "r": 1,
                    "ba": [{"uid": 11, "id": 10101, "hp": 185, "mp": 5, "bf": []}],
                    "sk": [],
                    "egs": [1, 0, 3, 3, 0, 0, 4],
                    "dam": [{"id1": 11, "id2": 2001, "aid": 1, "val": 50, "dst": 0, "bfk": -1}]
                }
            ]
        })
    }

    #[test]
    fn normal_battle_log_keeps_values_and_produces_report() {
        let original = normal_battle_log();
        let raw = original.to_string();
        let (clean, report) = sanitize_battle_log(&raw).unwrap();
        let clean_value: Value = parse(&clean);
        assert_eq!(clean_value, original, "in-range battle log values must stay unchanged");
        assert_eq!(report.turns, 3);
        assert_eq!(report.max_hit, 120);
        assert_eq!(report.total_dealt, 120 + 80 + 100 + 50);
        assert_eq!(report.total_taken, 15);
        assert_eq!(report.stat_for(10101), Some((120 + 100 + 50, 15)));
        assert_eq!(report.stat_for(10102), Some((80, 0)));
        assert_eq!(report.final_egs, [1, 0, 3, 3, 0, 0, 4]);
        assert_eq!(report.stats, vec![(10101, 270, 15), (10102, 80, 0)]);
        // wave increases -> round may reset to 1 (3rd log is w=2,r=1 and stays untouched)
        assert_eq!(clean_value["logs"][2]["r"], 1);
        // idempotent byte-for-byte
        let (again, report2) = sanitize_battle_log(&clean).unwrap();
        assert_eq!(clean, again);
        assert_eq!(report, report2);
    }

    #[test]
    fn battle_log_bounds_fields_and_truncates_lists() {
        let mut log = normal_battle_log();
        log["v"] = json!(7);
        log["before"]["t"] = json!(99);
        log["before"]["sid"] = json!(-1);
        log["before"]["f"] = json!(5000);
        log["before"]["egs"] = json!([-1, 121, 5, 1, 2, 3, 4, 99]);
        log["before"]["egi"] = Value::Array(
            (0..70)
                .map(|i| json!({"id": i, "t": -2, "un": 1200, "ul": -5}))
                .collect(),
        );
        log["before"]["un"] = Value::Array(
            (0..40)
                .map(|i| {
                    json!({
                        "pid": 20000 + i, "l": 500, "sl": 20, "pn": 99,
                        "hp": 0, "mp": 99, "egs": [{"id": -1, "l": 500}]
                    })
                })
                .collect(),
        );
        log["logs"][0]["w"] = json!(0);
        log["logs"][0]["r"] = json!(0);
        log["logs"][0]["ba"][0]["hp"] = json!(2_000_000);
        log["logs"][0]["ba"][1]["hp"] = json!(-5);
        log["logs"][0]["ba"][0]["mp"] = json!(99);
        log["logs"][0]["ba"][1]["mp"] = json!(-99);
        log["logs"][0]["ba"][0]["bf"] = Value::Array(
            (0..70)
                .map(|i| json!({"id": -i, "va": 100_000}))
                .collect(),
        );
        log["logs"][0]["sk"] = Value::Array(
            (0..300)
                .map(|_| json!({"uid": -1, "aid": -9, "sid": -2, "ty": 500, "ta": -1, "i": 500, "aw": -1, "tc": 500}))
                .collect(),
        );
        log["logs"][0]["egs"] = json!([-5, 200, 3]);
        log["logs"][0]["dam"] = Value::Array(
            (0..5_000)
                .map(|_| json!({"id1": -1, "id2": 1001, "aid": -9, "val": 999_999, "dst": 999, "bfk": -2}))
                .collect(),
        );

        let raw = log.to_string();
        let (clean, report) = sanitize_battle_log(&raw).unwrap();
        let value: Value = parse(&clean);
        assert_eq!(value["v"], 0);
        assert_eq!(value["before"]["t"], 16);
        assert_eq!(value["before"]["sid"], 0);
        assert_eq!(value["before"]["f"], 999);
        assert_eq!(value["before"]["egs"].as_array().unwrap().len(), 7);
        assert_eq!(value["before"]["egs"][0], 0);
        assert_eq!(value["before"]["egs"][1], 120);
        assert_eq!(value["before"]["egi"].as_array().unwrap().len(), MAX_GIFTS);
        assert_eq!(value["before"]["egi"][0]["un"], 999);
        assert_eq!(value["before"]["egi"][0]["ul"], 0);
        assert_eq!(value["before"]["un"].as_array().unwrap().len(), MAX_UNITS);
        let unit = &value["before"]["un"][0];
        assert_eq!(unit["l"], 99);
        assert_eq!(unit["sl"], 9);
        assert_eq!(unit["pn"], MAX_UNITS as i64);
        assert_eq!(unit["hp"], 1);
        assert_eq!(unit["mp"], 45);
        assert_eq!(unit["egs"][0]["id"], 0);
        assert_eq!(unit["egs"][0]["l"], 99);

        assert_eq!(value["logs"][0]["w"], 1);
        assert_eq!(value["logs"][0]["r"], 1);
        let ba = value["logs"][0]["ba"].as_array().unwrap();
        assert_eq!(ba.len(), 3);
        assert_eq!(ba[0]["hp"], MAX_HP);
        assert_eq!(ba[1]["hp"], 0);
        assert_eq!(ba[0]["mp"], 45);
        assert_eq!(ba[1]["mp"], -45);
        assert_eq!(ba[0]["bf"].as_array().unwrap().len(), MAX_BUFFS);
        assert_eq!(ba[0]["bf"][0]["id"], 0);
        assert_eq!(ba[0]["bf"][0]["va"], 9_999);
        assert_eq!(value["logs"][0]["sk"].as_array().unwrap().len(), MAX_SKILLS);
        let sk = &value["logs"][0]["sk"][0];
        assert_eq!(sk["uid"], 0);
        assert_eq!(sk["aid"], -1);
        assert_eq!(sk["sid"], 0);
        assert_eq!(sk["ty"], 99);
        assert_eq!(sk["ta"], 0);
        assert_eq!(sk["i"], 99);
        assert_eq!(sk["aw"], 0);
        assert_eq!(sk["tc"], 99);
        assert_eq!(value["logs"][0]["egs"], json!([0, 120, 3, 0, 0, 0, 0]));
        let dam = value["logs"][0]["dam"].as_array().unwrap();
        assert_eq!(dam.len(), MAX_DAMAGE_EVENTS);
        assert_eq!(dam[0]["id1"], 0);
        assert_eq!(dam[0]["aid"], -1);
        assert_eq!(dam[0]["val"], MAX_HIT_DAMAGE);
        assert_eq!(dam[0]["dst"], MAX_KILLS);
        assert_eq!(dam[0]["bfk"], -1);
        // all list caps reached; report turns still 3 (logs not > 200 here)
        assert_eq!(report.turns, 3);
    }

    #[test]
    fn battle_log_truncates_logs_to_200_and_handles_monotonic_turns() {
        let mut logs = Vec::new();
        for index in 0..205 {
            logs.push(json!({"w": 1, "r": index + 1, "ba": [], "sk": [], "egs": [0, 0, 0, 0, 0, 0, 0], "dam": []}));
        }
        // make sequence non-monotonic inside retained window: put r=2 then r=1 at index 1
        logs[1]["r"] = json!(1);
        logs[2]["r"] = json!(1);
        let log = json!({"v": 5, "before": {"un": []}, "logs": logs});
        let (clean, report) = sanitize_battle_log(&log.to_string()).unwrap();
        let value: Value = parse(&clean);
        let kept = value["logs"].as_array().unwrap();
        assert_eq!(kept.len(), MAX_ROUNDS);
        assert_eq!(report.turns, MAX_ROUNDS as i64);
        // non-decreasing within the same wave
        let mut prev = 0_i64;
        for entry in kept {
            let r = entry["r"].as_i64().unwrap();
            assert!(r >= prev, "rounds must be non-decreasing: {prev} -> {r}");
            prev = r;
        }
        // wave increase allows round reset
        let log2 = json!({
            "before": {"un": [{"pid": 1, "l": 1, "sl": 0, "pn": 0, "hp": 1, "mp": 0, "egs": []}]},
            "logs": [
                {"w": 1, "r": 3, "ba": [{"uid": 1, "id": 1, "hp": 1, "mp": 0, "bf": []}], "dam": []},
                {"w": 2, "r": 1, "ba": [], "dam": []},
                {"w": 1, "r": 1, "ba": [], "dam": []}
            ]
        });
        let (clean2, _) = sanitize_battle_log(&log2.to_string()).unwrap();
        let v2 = parse(&clean2);
        assert_eq!(v2["logs"][0]["r"], 3);
        assert_eq!(v2["logs"][1]["r"], 1);
        // wave decreased -> forced to previous wave and round floor
        assert_eq!(v2["logs"][2]["w"], 2);
        assert_eq!(v2["logs"][2]["r"], 1);
    }

    #[test]
    fn battle_log_scales_cumulative_player_damage_idempotently() {
        let mut log = normal_battle_log();
        let events: Vec<Value> = (0..30)
            .map(|_| json!({"id1": 11, "id2": 1001, "aid": 1, "val": 9999, "dst": 0, "bfk": -1}))
            .collect();
        log["logs"][0]["dam"] = Value::Array(events);
        log["logs"][1]["dam"] = Value::Array(vec![]);
        log["logs"][2]["dam"] = Value::Array(vec![]);
        let raw = log.to_string();
        let (clean, report) = sanitize_battle_log(&raw).unwrap();
        let value = parse(&clean);
        // 30 * 9999 = 299970 -> floor scaling to <= 99999
        let mut sum = 0_i64;
        for entry in value["logs"][0]["dam"].as_array().unwrap() {
            sum += entry["val"].as_i64().unwrap();
        }
        assert!(sum <= MAX_PLAYER_TOTAL_DAMAGE, "sum={sum}");
        assert!(sum > MAX_PLAYER_TOTAL_DAMAGE * 9 / 10, "sum={sum}");
        assert_eq!(i64::from(report.stat_for(10101).unwrap().0), sum);
        assert_eq!(report.total_dealt, sum);
        let max_val = value["logs"][0]["dam"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["val"].as_i64().unwrap())
            .max()
            .unwrap() as i32;
        assert_eq!(report.max_hit, max_val);
        assert!(report.max_hit <= MAX_HIT_DAMAGE as i32);
        // every val still <= 9999 and non-negative; idempotent
        for entry in value["logs"][0]["dam"].as_array().unwrap() {
            let v = entry["val"].as_i64().unwrap();
            assert!((0..=MAX_HIT_DAMAGE).contains(&v));
        }
        let (again, report2) = sanitize_battle_log(&clean).unwrap();
        assert_eq!(clean, again);
        assert_eq!(report, report2);

        // received damage is scaled independently too
        let mut log = normal_battle_log();
        log["logs"][0]["dam"] = Value::Array(
            (0..30)
                .map(|_| json!({"id1": 1001, "id2": 11, "aid": 1, "val": 9999, "dst": 1, "bfk": -1}))
                .collect(),
        );
        log["logs"][1]["dam"] = Value::Array(vec![]);
        log["logs"][2]["dam"] = Value::Array(vec![]);
        let (clean, report) = sanitize_battle_log(&log.to_string()).unwrap();
        let (rd, _) = (report.stat_for(10101).unwrap().1, report.stat_for(10101).unwrap().0);
        assert!(rd <= MAX_PLAYER_TOTAL_DAMAGE as i32);
        assert!(rd > 0);
        assert_eq!(report.total_taken, i64::from(rd));
        let (again, _) = sanitize_battle_log(&clean).unwrap();
        assert_eq!(clean, again);
    }

    #[test]
    fn battle_log_without_player_mapping_still_bounds_and_max_hit_falls_back() {
        let log = json!({
            "before": {},
            "logs": [
                {"w": 1, "r": 1, "ba": [{"uid": 11, "id": 10101, "hp": 10, "mp": 0, "bf": []}],
                 "dam": [{"id1": 11, "id2": 1001, "aid": 1, "val": 5000, "dst": 0, "bfk": -1},
                         {"id1": 1001, "id2": 11, "aid": 1, "val": 300, "dst": 1, "bfk": -1}]}
            ]
        });
        let (clean, report) = sanitize_battle_log(&log.to_string()).unwrap();
        let value = parse(&clean);
        assert_eq!(report.stats, Vec::new());
        assert_eq!(report.total_dealt, 0);
        assert_eq!(report.total_taken, 0);
        assert_eq!(report.max_hit, 5000);
        assert_eq!(report.final_egs, [0; 7]);
        assert_eq!(value["v"], 0);
    }

    #[test]
    fn battle_log_empty_and_missing_before() {
        let (clean, report) = sanitize_battle_log(r#"{"logs":[]}"#).unwrap();
        assert_eq!(parse(&clean), json!({"v": 0, "logs": []}));
        assert_eq!(report, BattleReport::default());
        // idempotent
        let (again, report2) = sanitize_battle_log(&clean).unwrap();
        assert_eq!(clean, again);
        assert_eq!(report, report2);
    }

    #[test]
    fn battle_log_errors_are_distinguishable() {
        assert_eq!(sanitize_battle_log("not json").unwrap_err().code(), "battle_log_json");
        assert_eq!(sanitize_battle_log("[]").unwrap_err().code(), "battle_log_json");
        assert_eq!(sanitize_battle_log("123").unwrap_err().code(), "battle_log_json");
        assert_eq!(sanitize_battle_log("null").unwrap_err().code(), "battle_log_json");
        assert_eq!(sanitize_battle_log("{}").unwrap_err().code(), "battle_log_shape");
        assert_eq!(sanitize_battle_log(r#"{"logs":{}}"#).unwrap_err().code(), "battle_log_shape");
        assert_eq!(
            sanitize_battle_log(r#"{"before":[],"logs":[]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"logs":[1]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"logs":[{"ba":{}}]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"logs":[{"dam":{}}]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"logs":[{"dam":[1]}]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"logs":[{"ba":[{"bf":{}}]}]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"before":{"un":{}},"logs":[]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"before":{"un":[1]},"logs":[]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"before":{"egi":{}},"logs":[]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"before":{"un":[{"egs":{}}]},"logs":[]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        assert_eq!(
            sanitize_battle_log(r#"{"logs":[{"egs":{}}]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        let too_big = format!(r#"{{"logs":[],"pad":"{}"}}"#, "x".repeat(MAX_BATTLE_LOG_BYTES));
        assert_eq!(sanitize_battle_log(&too_big).unwrap_err().code(), "battle_log_size");
        assert_eq!(SanitizeError::BattleLogJson.to_string(), "battle_log_json");
    }

    #[test]
    fn battle_log_shape_rejects_non_array_egs_and_non_object_scalars_are_clamped() {
        assert_eq!(
            sanitize_battle_log(r#"{"before":{"egs":"bad"},"logs":[]}"#).unwrap_err().code(),
            "battle_log_shape"
        );
        let log = json!({
            "v": "oops",
            "before": {"t": "x", "sid": null, "f": 1.9, "un": [
                {"pid": "x", "l": "high", "hp": 1e30, "mp": true, "egs": []}
            ]},
            "logs": [{
                "w": 1.2, "r": "3",
                "ba": [{"uid": "x", "id": null, "hp": [], "mp": {}, "bf": [{"id": "x", "va": null}]}],
                "sk": [{"uid": 1.9, "aid": "x", "sid": null, "ty": [], "ta": {}, "i": true, "aw": "9", "tc": 1e9}],
                "egs": [null, "x", 1.9],
                "dam": [{"id1": "x", "id2": [], "aid": null, "val": "99999", "dst": {}, "bfk": true}]
            }]
        });
        let (clean, report) = sanitize_battle_log(&log.to_string()).unwrap();
        let value = parse(&clean);
        assert_eq!(value["v"], 0);
        assert_eq!(value["before"]["t"], 0);
        assert_eq!(value["before"]["sid"], 0);
        assert_eq!(value["before"]["f"], 1);
        assert_eq!(value["before"]["un"][0]["pid"], 0);
        assert_eq!(value["before"]["un"][0]["l"], 1);
        assert_eq!(value["before"]["un"][0]["hp"], MAX_HP);
        assert_eq!(value["before"]["un"][0]["mp"], 1);
        // non-numeric w/r scalars degrade to the lower bound 1
        assert_eq!(value["logs"][0]["w"], 1);
        assert_eq!(value["logs"][0]["r"], 1);
        assert_eq!(value["logs"][0]["ba"][0]["uid"], 0);
        assert_eq!(value["logs"][0]["ba"][0]["id"], 0);
        assert_eq!(value["logs"][0]["ba"][0]["hp"], 0);
        assert_eq!(value["logs"][0]["ba"][0]["mp"], -45);
        assert_eq!(value["logs"][0]["ba"][0]["bf"][0]["id"], 0);
        assert_eq!(value["logs"][0]["ba"][0]["bf"][0]["va"], -9_999);
        assert_eq!(value["logs"][0]["egs"], json!([0, 0, 1, 0, 0, 0, 0]));
        assert_eq!(value["logs"][0]["dam"][0]["val"], 0);
        assert_eq!(report.stats, Vec::new());
        let _ = report;
    }

    #[test]
    fn input_analytics_normalizes_eight_fields_and_platform() {
        let mut value = json!({
            "duration": 78.2744140625,
            "mouseReal": 11,
            "mouseSynthetic": 0,
            "mouseSyntheticRatio": 0.0,
            "keyReal": 4,
            "keySynthetic": 0,
            "keySyntheticRatio": 0.0,
            "platform": "windows-modded"
        });
        sanitize_input_analytics(&mut value);
        let first = value.clone();
        sanitize_input_analytics(&mut value);
        assert_eq!(first, value, "input analytics sanitizer must be idempotent");
        assert_eq!(value["duration"], 78.2744140625);
        assert_eq!(value["mouseReal"], 11);
        assert_eq!(value["keyReal"], 4);
        assert_eq!(value["mouseSynthetic"], 0);
        assert_eq!(value["keySynthetic"], 0);
        assert_eq!(value["mouseSyntheticRatio"], 0.0);
        assert_eq!(value["keySyntheticRatio"], 0.0);
        assert_eq!(value["platform"], "windows");
        assert_eq!(value.as_object().unwrap().len(), 8);
    }

    #[test]
    fn input_analytics_clamps_bad_values_and_fills_missing() {
        let mut value = json!({
            "duration": -12.5,
            "mouseReal": -5,
            "mouseSynthetic": 999,
            "mouseSyntheticRatio": 0.42,
            "keyReal": 7_000_000_000_i64,
            "keySynthetic": -3,
            "keySyntheticRatio": 0.99,
            "platform": "proton-modded"
        });
        sanitize_input_analytics(&mut value);
        assert_eq!(value["duration"], 0.0);
        assert_eq!(value["mouseReal"], 0);
        assert_eq!(value["mouseSynthetic"], 0);
        assert_eq!(value["mouseSyntheticRatio"], 0.0);
        assert_eq!(value["keyReal"], MAX_INPUT_COUNT);
        assert_eq!(value["keySynthetic"], 0);
        assert_eq!(value["keySyntheticRatio"], 0.0);
        assert_eq!(value["platform"], "proton");
        // idempotent
        let first = value.clone();
        sanitize_input_analytics(&mut value);
        assert_eq!(first, value);

        let mut missing = json!({});
        sanitize_input_analytics(&mut missing);
        assert_eq!(
            missing,
            json!({
                "duration": 0.0,
                "mouseReal": 0,
                "mouseSynthetic": 0,
                "mouseSyntheticRatio": 0.0,
                "keyReal": 0,
                "keySynthetic": 0,
                "keySyntheticRatio": 0.0,
                "platform": "windows"
            })
        );

        let mut weird = json!({
            "duration": "long",
            "mouseReal": true,
            "keyReal": null,
            "platform": 5
        });
        sanitize_input_analytics(&mut weird);
        assert_eq!(weird["duration"], 0.0);
        assert_eq!(weird["mouseReal"], 1);
        assert_eq!(weird["keyReal"], 0);
        assert_eq!(weird["platform"], "windows");

        // non-object is left unchanged
        let mut not_object = json!([1, 2, 3]);
        sanitize_input_analytics(&mut not_object);
        assert_eq!(not_object, json!([1, 2, 3]));
    }

    #[test]
    fn platform_and_ratio_helpers() {
        assert_eq!(normalize_platform("windows"), "windows");
        assert_eq!(normalize_platform("windows-modded"), "windows");
        assert_eq!(normalize_platform("proton"), "proton");
        assert_eq!(normalize_platform("proton-modded"), "proton");
        assert_eq!(normalize_platform("  Proton-Modded "), "proton");
        assert_eq!(normalize_platform("proton-modded-modded"), "proton");
        assert_eq!(normalize_platform("windows-modded-modded"), "windows");
        assert_eq!(normalize_platform("linux"), "windows");
        assert_eq!(normalize_platform(""), "windows");

        let mut field = json!("proton-modded");
        sanitize_platform_field(&mut field);
        assert_eq!(field, "proton");
        let mut field = json!(123);
        sanitize_platform_field(&mut field);
        assert_eq!(field, "windows");

        assert_eq!(synthetic_ratio(0, 0), 0.0);
        assert_eq!(synthetic_ratio(10, 30), 0.75);
        assert_eq!(synthetic_ratio(0, 5), 1.0);
        assert_eq!(synthetic_ratio(5, 0), 0.0);
        assert_eq!(synthetic_ratio(i64::MAX, i64::MAX), 0.5);
    }

    #[test]
    fn simple_settlement_scalars() {
        let mut value = json!(7);
        sanitize_clear_turn(&mut value);
        assert_eq!(value, 0);
        sanitize_clear_turn(&mut value);
        assert_eq!(value, 0);

        let mut value = json!(-1);
        sanitize_bounded_clear_turn(&mut value);
        assert_eq!(value, 0);
        let mut value = json!(10_000);
        sanitize_bounded_clear_turn(&mut value);
        assert_eq!(value, 9_999);
        let mut value = json!(1234);
        sanitize_bounded_clear_turn(&mut value);
        assert_eq!(value, 1234);

        let mut value = json!(-5);
        sanitize_stage_turn(&mut value);
        assert_eq!(value, 0);
        let mut value = json!(1_000);
        sanitize_stage_turn(&mut value);
        assert_eq!(value, 999);
        let mut value = json!(10);
        sanitize_stage_turn(&mut value);
        assert_eq!(value, 10);

        for (input, expected) in [
            (json!(0), 0),
            (json!(1), 1),
            (json!(2), 1),
            (json!(-1), 0),
            (json!("x"), 0),
            (json!(true), 1),
        ] {
            let mut value = input.clone();
            sanitize_noderesult(&mut value);
            assert_eq!(value, Value::from(expected), "input={input:?}");
        }
    }

    #[test]
    fn battle_pass_parameters_bounds() {
        let mut value = json!({
            "enemyKillCount": 500,
            "abnormalityKillCount": 500,
            "isUsedDailyChar": true,
            "isUsedSeasonEgo": false,
            "isUsedSeasonAnnouncer": true
        });
        sanitize_battle_pass_parameters(&mut value);
        assert_eq!(value["enemyKillCount"], 99);
        assert_eq!(value["abnormalityKillCount"], 99);
        assert_eq!(value["isUsedDailyChar"], true);
        assert_eq!(value["isUsedSeasonEgo"], false);
        assert_eq!(value["isUsedSeasonAnnouncer"], true);

        let mut value = json!({"enemyKillCount": 3, "abnormalityKillCount": 9});
        sanitize_battle_pass_parameters(&mut value);
        assert_eq!(value["enemyKillCount"], 3);
        assert_eq!(value["abnormalityKillCount"], 3);

        let mut value = json!({"enemyKillCount": -2, "abnormalityKillCount": 5});
        sanitize_battle_pass_parameters(&mut value);
        assert_eq!(value["enemyKillCount"], 0);
        assert_eq!(value["abnormalityKillCount"], 0);

        // missing fields are not invented
        let mut value = json!({"isUsedDailyChar": false});
        sanitize_battle_pass_parameters(&mut value);
        assert_eq!(value, json!({"isUsedDailyChar": false}));
        // idempotent
        let value = sanitize_twice(
            json!({"enemyKillCount": 500, "abnormalityKillCount": 500}),
            sanitize_battle_pass_parameters,
        );
        assert_eq!(value["enemyKillCount"], 99);
        assert_eq!(value["abnormalityKillCount"], 99);
    }

    #[test]
    fn statistics_without_and_with_report() {
        let mut value = json!([
            {"id": 10101, "gd": 2_000_000, "rd": 9_000_000},
            {"id": 10102, "gd": -5, "rd": 100},
            {"id": 10103, "gd": 50, "rd": 10},
            {"id": "bad", "gd": "x", "rd": 10},
            "not-an-object"
        ]);
        sanitize_statistics(&mut value, None);
        assert_eq!(value[0]["gd"], MAX_STAT_DAMAGE);
        assert_eq!(value[0]["rd"], MAX_STAT_DAMAGE);
        assert_eq!(value[1]["gd"], 0);
        assert_eq!(value[1]["rd"], 0);
        assert_eq!(value[2]["gd"], 50);
        assert_eq!(value[2]["rd"], 10);
        assert_eq!(value[3]["id"], 0);
        assert_eq!(value[3]["gd"], 0);
        assert_eq!(value[3]["rd"], 0);
        assert_eq!(value[4], "not-an-object");
        let first = value.clone();
        sanitize_statistics(&mut value, None);
        assert_eq!(first, value);

        let report = BattleReport {
            turns: 2,
            max_hit: 123,
            total_dealt: 500,
            total_taken: 40,
            stats: vec![(10101, 400, 20), (10103, 100, 20)],
            final_egs: [0; 7],
        };
        let mut value = json!([
            {"id": 10101, "gd": 99999, "rd": 99999},
            {"id": 10102, "gd": 50, "rd": 10},
            {"id": 10103}
        ]);
        sanitize_statistics(&mut value, Some(&report));
        assert_eq!(value[0]["gd"], 400);
        assert_eq!(value[0]["rd"], 20);
        // not in report -> fallback bounded; rd <= gd
        assert_eq!(value[1]["gd"], 50);
        assert_eq!(value[1]["rd"], 10);
        // matching pid with missing gd/rd -> inserted from report
        assert_eq!(value[2]["gd"], 100);
        assert_eq!(value[2]["rd"], 20);
        let first = value.clone();
        sanitize_statistics(&mut value, Some(&report));
        assert_eq!(first, value);

        // damageStatistics alias behaves identically
        let mut damage = json!([{"id": 10101, "gd": 1, "rd": 1}]);
        sanitize_damage_statistics(&mut damage, Some(&report));
        assert_eq!(damage[0]["gd"], 400);
        assert_eq!(damage[0]["rd"], 20);
    }

    #[test]
    fn mission_condition_contexts_same_source_as_report_max_hit() {
        let report = BattleReport {
            max_hit: 4321,
            ..BattleReport::default()
        };
        let mut rows = json!([
            {"id": 201005001, "type": 80001, "value": 999_999_999_i64},
            {"id": 201005002, "type": 80002, "value": 5},
            {"id": 201005003, "type": 80001},
            {"id": 201005004, "type": 58, "value": -7},
            {"id": 201005005, "type": 80001, "value": 10, "target1": 3, "target2": 4, "target3": 5}
        ]);
        sanitize_mission_condition_contexts(&mut rows, Some(&report));
        assert_eq!(rows[0]["value"], 4321);
        assert_eq!(rows[1]["value"], 5);
        assert_eq!(rows[2]["value"], 4321);
        assert_eq!(rows[3]["value"], 0);
        assert_eq!(rows[4]["value"], 4321);
        assert_eq!(rows[4]["target1"], 3);
        assert_eq!(rows[4]["target2"], 4);
        assert_eq!(rows[4]["target3"], 5);
        let first = rows.clone();
        sanitize_mission_condition_contexts(&mut rows, Some(&report));
        assert_eq!(first, rows);

        // without report: bounded only (80001 not fabricated)
        let mut rows = json!([
            {"type": 80001, "value": 2_000_000},
            {"type": 80002, "value": 2_000_000},
            {"type": 80001, "value": 1234}
        ]);
        sanitize_mission_condition_contexts(&mut rows, None);
        assert_eq!(rows[0]["value"], MAX_MISSION_VALUE);
        assert_eq!(rows[1]["value"], MAX_MISSION_VALUE);
        assert_eq!(rows[2]["value"], 1234);

        // report max_hit 0 sets 0
        let zero = BattleReport::default();
        let mut rows = json!([{"type": 80001, "value": 500}]);
        sanitize_mission_condition_contexts(&mut rows, Some(&zero));
        assert_eq!(rows[0]["value"], 0);
    }

    #[test]
    fn abnormality_logs_bounds() {
        let mut rows = json!([
            {"id": 1544, "k": 3, "s": [1, 2], "p": [3], "ps": [{"id": 154401, "atrr": [10], "atkr": [20]}]},
            {"id": -5, "k": 500, "s": [-1, 2], "p": [-2], "ps": [{"id": -1, "atrr": [-3], "atkr": [4]}]},
            {"id": 1545, "k": -3}
        ]);
        sanitize_abnormality_logs(&mut rows);
        assert_eq!(rows[0], json!({"id": 1544, "k": 3, "s": [1, 2], "p": [3], "ps": [{"id": 154401, "atrr": [10], "atkr": [20]}]}));
        assert_eq!(rows[1], json!({"id": 0, "k": 99, "s": [0, 2], "p": [0], "ps": [{"id": 0, "atrr": [0], "atkr": [4]}]}));
        assert_eq!(rows[2], json!({"id": 1545, "k": 0}));
        let first = rows.clone();
        sanitize_abnormality_logs(&mut rows);
        assert_eq!(first, rows);
    }

    #[test]
    fn ego_skill_stock_list_codes_and_counts() {
        let mut rows = json!([
            {"t": "CR", "n": 120},
            {"t": "VI", "n": 121},
            {"t": "SH", "n": -4},
            {"t": "NO", "n": 7},
            {"t": "XX", "n": 7},
            {"t": "AM"},
            {"n": 5},
            {"t": 5, "n": 5}
        ]);
        sanitize_ego_skill_stock_list(&mut rows);
        assert_eq!(rows[0], json!({"t": "CR", "n": 120}));
        assert_eq!(rows[1], json!({"t": "VI", "n": 120}));
        assert_eq!(rows[2], json!({"t": "SH", "n": 0}));
        assert_eq!(rows[3], json!({"t": "NO", "n": 0}));
        assert_eq!(rows[4], json!({"t": "XX", "n": 0}));
        assert_eq!(rows[5], json!({"t": "AM"}));
        assert_eq!(rows[6], json!({"n": 0}));
        assert_eq!(rows[7], json!({"t": 5, "n": 0}));
        let first = rows.clone();
        sanitize_ego_skill_stock_list(&mut rows);
        assert_eq!(first, rows);
    }

    #[test]
    fn updated_ego_gifts_bounds() {
        let mut rows = json!([
            {"id": 100, "pids": [1, 2], "un": 5, "ul": 3, "sn": 2},
            {"id": -1, "pids": [-3], "un": 5000, "ul": -2, "sn": 2000}
        ]);
        sanitize_updated_ego_gifts(&mut rows);
        assert_eq!(rows[0], json!({"id": 100, "pids": [1, 2], "un": 5, "ul": 3, "sn": 2}));
        assert_eq!(rows[1], json!({"id": 0, "pids": [0], "un": 999, "ul": 0, "sn": 999}));
        let first = rows.clone();
        sanitize_updated_ego_gifts(&mut rows);
        assert_eq!(first, rows);
    }

    #[test]
    fn dungeon_unit_list_preserves_real_normal_values_and_bounds() {
        // Real capture-like normal unit: mhos=0, ch=10000 (fully healed ratio), cm=45, ...
        let mut rows = json!([
            {"pid": 10115, "es": [{"id": 20101, "g": 0, "idx": 0}], "ch": 10000, "cm": 45,
             "mhos": 0, "l": 65, "g": 4, "isp": 1, "upidx": [0], "mlos": 9, "pord": 11, "sid": 10812},
            {"pid": -1, "es": [{"id": -1, "g": 20, "idx": 999}], "ch": 20000, "cm": -99,
             "mhos": 50000, "l": 0, "g": 12, "isp": 5, "upidx": [-2], "mlos": 500, "pord": -5, "sid": 9_000_000_000_i64},
            {"pid": 1, "ch": 60000, "cm": 0, "mhos": 50000, "l": 1, "g": 0}
        ]);
        sanitize_dungeon_unit_list(&mut rows);
        assert_eq!(rows[0], json!({"pid": 10115, "es": [{"id": 20101, "g": 0, "idx": 0}], "ch": 10000, "cm": 45, "mhos": 0, "l": 65, "g": 4, "isp": 1, "upidx": [0], "mlos": 9, "pord": 11, "sid": 10812}));
        assert_eq!(rows[1]["pid"], 0);
        // mhos=50000 -> upper=max(10000, 50000)=50000; ch=20000 is already within range
        assert_eq!(rows[1]["ch"], 20000);
        assert_eq!(rows[1]["cm"], -45);
        assert_eq!(rows[1]["mhos"], 50000);
        assert_eq!(rows[1]["l"], 1);
        assert_eq!(rows[1]["g"], 9);
        assert_eq!(rows[1]["isp"], 1);
        assert_eq!(rows[1]["mlos"], 99);
        assert_eq!(rows[1]["pord"], -1);
        assert_eq!(rows[1]["sid"], MAX_SKIN_ID);
        assert_eq!(rows[1]["es"][0], json!({"id": 0, "g": 9, "idx": 99}));
        assert_eq!(rows[1]["upidx"][0], 0);
        assert_eq!(rows[2]["ch"], 50000);
        let first = rows.clone();
        sanitize_dungeon_unit_list(&mut rows);
        assert_eq!(first, rows);
    }

    #[test]
    fn current_node_choice_data_and_noderesult_bounds() {
        let mut node = json!({"f": 4, "s": 7, "nid": 40700});
        sanitize_current_node(&mut node);
        assert_eq!(node, json!({"f": 4, "s": 7, "nid": 40700}));
        let mut node = json!({"f": -1, "s": 100000, "nid": -5});
        sanitize_current_node(&mut node);
        assert_eq!(node, json!({"f": 0, "s": 9999, "nid": 0}));

        let mut choice = json!({"sl": [0, 10415], "cs": -1, "ri": -1, "nei": 0});
        sanitize_choice_event_data(&mut choice);
        assert_eq!(choice, json!({"sl": [0, 10415], "cs": -1, "ri": -1, "nei": 0}));
        let mut choice = json!({"sl": [-1, 5, "x"], "cs": -9, "ri": 50000, "nei": -3});
        sanitize_choice_event_data(&mut choice);
        assert_eq!(choice, json!({"sl": [0, 5, 0], "cs": -1, "ri": 999, "nei": 0}));
    }

    #[test]
    fn unit_info_bounds() {
        let mut rows = json!([
            {"id": 10101, "level": 50, "gacksung": 4, "order": 3, "isrental": 0, "isdead": 0,
             "egos": [{"id": 20101, "gacksung": 3}], "skinId": 10812},
            {"id": -1, "level": 0, "gacksung": 20, "order": 500, "isrental": 5, "isdead": -1,
             "egos": [{"id": -1, "gacksung": 99}], "skinId": 9_000_000_000_i64},
            {"id": 1, "level": 200, "order": -5, "isrental": true, "isdead": false}
        ]);
        sanitize_unit_info(&mut rows);
        assert_eq!(rows[0], json!({"id": 10101, "level": 50, "gacksung": 4, "order": 3, "isrental": 0, "isdead": 0, "egos": [{"id": 20101, "gacksung": 3}], "skinId": 10812}));
        assert_eq!(rows[1], json!({"id": 0, "level": 1, "gacksung": 9, "order": 99, "isrental": 1, "isdead": 0, "egos": [{"id": 0, "gacksung": 9}], "skinId": MAX_SKIN_ID}));
        assert_eq!(rows[2], json!({"id": 1, "level": 99, "order": -1, "isrental": 1, "isdead": 0}));
        let first = rows.clone();
        sanitize_unit_info(&mut rows);
        assert_eq!(first, rows);
    }

    #[test]
    fn unit_status_list_bounds() {
        let mut rows = json!([
            {"pid": 10101, "hp": 250, "mp": 10, "isp": 1, "sp": 0, "lv": 65, "g": 4, "gi": 1,
             "sid": 10812, "pord": 0,
             "sin": {"sp": [1, 2], "cs": [0, -1], "rs": 5},
             "egos": [{"id": 20101, "g": 3, "idx": 1}]},
            {"pid": -1, "hp": 2_000_000, "mp": -99, "isp": 5, "sp": 7, "lv": 0, "g": 20, "gi": -9,
             "sid": 9_000_000_000_i64, "pord": 500,
             "sin": {"sp": [-5, 2], "cs": [-9, 1], "rs": -3},
             "egos": [{"id": -1, "g": 99, "idx": 500}]}
        ]);
        sanitize_unit_status_list(&mut rows);
        assert_eq!(
            rows[0],
            json!({"pid": 10101, "hp": 250, "mp": 10, "isp": 1, "sp": 0, "lv": 65, "g": 4, "gi": 1,
                   "sid": 10812, "pord": 0, "sin": {"sp": [1, 2], "cs": [0, -1], "rs": 5},
                   "egos": [{"id": 20101, "g": 3, "idx": 1}]})
        );
        assert_eq!(rows[1]["pid"], 0);
        assert_eq!(rows[1]["hp"], MAX_HP);
        assert_eq!(rows[1]["mp"], -45);
        assert_eq!(rows[1]["isp"], 1);
        assert_eq!(rows[1]["sp"], 1);
        assert_eq!(rows[1]["lv"], 1);
        assert_eq!(rows[1]["g"], 9);
        assert_eq!(rows[1]["gi"], -1);
        assert_eq!(rows[1]["sid"], MAX_SKIN_ID);
        assert_eq!(rows[1]["pord"], 99);
        assert_eq!(rows[1]["sin"], json!({"sp": [-1, 2], "cs": [-1, 1], "rs": 0}));
        assert_eq!(rows[1]["egos"][0], json!({"id": 0, "g": 9, "idx": 99}));
        let first = rows.clone();
        sanitize_unit_status_list(&mut rows);
        assert_eq!(first, rows);
    }

    #[test]
    fn dante_ability_usage_logs_and_count_stay_consistent() {
        // normal case: sum == count, unchanged
        let mut logs = json!([
            {"abilityId": 1, "count": 2},
            {"abilityId": 2, "count": 3}
        ]);
        let total = sanitize_dante_ability_usage_logs(&mut logs);
        assert_eq!(total, 5);
        let mut container = json!({
            "usedDanteAbilityCount": 5,
            "danteAbilityUsageLogs": logs.clone()
        });
        sanitize_dante_ability_fields(&mut container);
        assert_eq!(container["usedDanteAbilityCount"], 5);
        let first = container.clone();
        sanitize_dante_ability_fields(&mut container);
        assert_eq!(first, container);

        // per-entry clamp and mismatch fix: logs [150, -2] -> [99, 0], total 99
        let mut logs = json!([
            {"abilityId": 1, "count": 150},
            {"abilityId": 2, "count": -2},
            {"abilityId": 3}
        ]);
        let total = sanitize_dante_ability_usage_logs(&mut logs);
        assert_eq!(total, 99);
        assert_eq!(logs[0]["count"], 99);
        assert_eq!(logs[1]["count"], 0);
        assert!(logs[2].get("count").is_none());

        // total > 999 gets proportionally scaled and keeps total exactly 999
        let mut logs = json!(
            (0..20)
                .map(|i| json!({"abilityId": i, "count": 99}))
                .collect::<Vec<_>>()
        );
        let total = sanitize_dante_ability_usage_logs(&mut logs);
        assert_eq!(total, MAX_DANTE_TOTAL);
        let sum: i64 = logs
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["count"].as_i64().unwrap())
            .sum();
        assert_eq!(sum, MAX_DANTE_TOTAL);
        for row in logs.as_array().unwrap() {
            let c = row["count"].as_i64().unwrap();
            assert!((0..=MAX_DANTE_PER_ABILITY).contains(&c));
        }
        let first = logs.clone();
        assert_eq!(sanitize_dante_ability_usage_logs(&mut logs), MAX_DANTE_TOTAL);
        assert_eq!(first, logs);

        // container with mismatch used count gets aligned to list sum
        let mut container = json!({
            "usedDanteAbilityCount": 999,
            "danteAbilityUsageLogs": [{"abilityId": 1, "count": 4}, {"abilityId": 2, "count": 6}]
        });
        sanitize_dante_ability_fields(&mut container);
        assert_eq!(container["usedDanteAbilityCount"], 10);

        // logs missing -> used count only bounded
        let mut container = json!({"usedDanteAbilityCount": 5000});
        sanitize_dante_ability_fields(&mut container);
        assert_eq!(container["usedDanteAbilityCount"], 999);

        // empty logs -> used count 0
        let mut container = json!({"usedDanteAbilityCount": 7, "danteAbilityUsageLogs": []});
        sanitize_dante_ability_fields(&mut container);
        assert_eq!(container["usedDanteAbilityCount"], 0);

        // logs non-array -> count bounded, logs untouched
        let mut container = json!({"usedDanteAbilityCount": 5000, "danteAbilityUsageLogs": "bad"});
        sanitize_dante_ability_fields(&mut container);
        assert_eq!(container["usedDanteAbilityCount"], 999);
        assert_eq!(container["danteAbilityUsageLogs"], "bad");

        // standalone count helper
        let mut count = json!(5000);
        sanitize_used_dante_ability_count(&mut count, None);
        assert_eq!(count, 999);
        let mut count = json!(7);
        sanitize_used_dante_ability_count(&mut count, Some(12));
        assert_eq!(count, 12);
    }

    #[test]
    fn rpg_rows_bounds_and_min_value_sentinel() {
        let mut items = json!([
            {"seq": 1, "del": false, "instanceId": "a", "itemId": 1, "count": 50, "enabled": 1},
            {"seq": 2, "count": -1, "enabled": 5},
            {"seq": 3, "count": 20_000, "enabled": -1},
            {"seq": 4, "enabled": true}
        ]);
        sanitize_rpg_items(&mut items);
        assert_eq!(items[0], json!({"seq": 1, "del": false, "instanceId": "a", "itemId": 1, "count": 50, "enabled": 1}));
        assert_eq!(items[1], json!({"seq": 2, "count": 0, "enabled": 1}));
        assert_eq!(items[2], json!({"seq": 3, "count": 9999, "enabled": 0}));
        assert_eq!(items[3], json!({"seq": 4, "enabled": 1}));
        let first = items.clone();
        sanitize_rpg_items(&mut items);
        assert_eq!(first, items);

        let mut player = json!([
            {"seq": 1, "playerId": 1, "mp": -2147483648_i64},
            {"seq": 2, "playerId": 1, "mp": 100},
            {"seq": 3, "playerId": 1, "mp": -100},
            {"seq": 4, "playerId": 1, "mp": 12}
        ]);
        sanitize_rpg_player(&mut player);
        assert_eq!(player[0]["mp"], -2147483648_i64);
        assert_eq!(player[1]["mp"], 45);
        assert_eq!(player[2]["mp"], -45);
        assert_eq!(player[3]["mp"], 12);
        let first = player.clone();
        sanitize_rpg_player(&mut player);
        assert_eq!(first, player);

        let mut stocks = json!([
            {"seq": 1, "attributeType": 0, "count": 5},
            {"seq": 2, "attributeType": 12, "count": 120},
            {"seq": 3, "attributeType": -1, "count": 500},
            {"seq": 4, "attributeType": 13, "count": -2}
        ]);
        sanitize_rpg_ego_stocks(&mut stocks);
        assert_eq!(stocks[0], json!({"seq": 1, "attributeType": 0, "count": 5}));
        assert_eq!(stocks[1], json!({"seq": 2, "attributeType": 12, "count": 120}));
        assert_eq!(stocks[2], json!({"seq": 3, "attributeType": 0, "count": 120}));
        assert_eq!(stocks[3], json!({"seq": 4, "attributeType": 12, "count": 0}));

        let mut drops = json!([{"seq": 1, "count": 3}, {"seq": 2, "count": 20_000}, {"seq": 3, "count": -4}]);
        sanitize_rpg_field_drops(&mut drops);
        assert_eq!(drops[0]["count"], 3);
        assert_eq!(drops[1]["count"], 9999);
        assert_eq!(drops[2]["count"], 0);

        let mut kills = json!([{"spawnId": 1, "killed": 2}, {"spawnId": 2, "killed": 500}, {"spawnId": 3, "killed": -1}]);
        sanitize_rpg_npc_kills(&mut kills);
        assert_eq!(kills[0]["killed"], 2);
        assert_eq!(kills[1]["killed"], 99);
        assert_eq!(kills[2]["killed"], 0);
        let first = kills.clone();
        sanitize_rpg_npc_kills(&mut kills);
        assert_eq!(first, kills);

        // packet-level sanitizer handles all five lists + leaves other fields
        let mut packet = json!({
            "nonce": 123,
            "items": [{"count": 20000, "enabled": 9}],
            "player": [{"mp": -2147483648_i64}, {"mp": 200}],
            "egoStocks": [{"attributeType": 99, "count": 999}],
            "fieldDrops": [{"count": 99999}],
            "npcKills": [{"killed": 500}],
            "quests": [{"seq": 1}]
        });
        sanitize_rpg_update_save_data(&mut packet);
        assert_eq!(packet["nonce"], 123);
        assert_eq!(packet["quests"], json!([{"seq": 1}]));
        assert_eq!(packet["items"][0]["count"], 9999);
        assert_eq!(packet["items"][0]["enabled"], 1);
        assert_eq!(packet["player"][0]["mp"], -2147483648_i64);
        assert_eq!(packet["player"][1]["mp"], 45);
        assert_eq!(packet["egoStocks"][0]["attributeType"], 12);
        assert_eq!(packet["egoStocks"][0]["count"], 120);
        assert_eq!(packet["fieldDrops"][0]["count"], 9999);
        assert_eq!(packet["npcKills"][0]["killed"], 99);
        let first = packet.clone();
        sanitize_rpg_update_save_data(&mut packet);
        assert_eq!(first, packet);
    }

    #[test]
    fn mirror_exit_packet_sanitizes_all_fields_and_matches_report() {
        let report = BattleReport {
            turns: 2,
            max_hit: 4321,
            total_dealt: 5000,
            total_taken: 100,
            stats: vec![(10101, 5000, 100)],
            final_egs: [0; 7],
        };
        let mut packet = json!({
            "isOrigin": 1,
            "currentnode": {"f": 9, "s": 5, "nid": 100},
            "dungeonunitlist": [{"pid": 10101, "ch": 20000, "cm": 99, "mhos": 0, "l": 120, "g": 12}],
            "choiceEventData": {"sl": [1], "cs": -1, "ri": -1, "nei": 0},
            "noderesult": 1,
            "statistics": [{"id": 10101, "gd": 1, "rd": 2}, {"id": 10102, "gd": 9999999, "rd": 9999999}],
            "battlePassParameters": {"enemyKillCount": 500, "abnormalityKillCount": 500, "isUsedDailyChar": true},
            "abnormalityLogs": [{"id": 1544, "k": 500}],
            "isupdatedEgoSkillStock": 1,
            "egoSkillStockList": [{"t": "CR", "n": 500}, {"t": "NO", "n": 9}],
            "updatedEgoGifts": [{"id": 1, "un": 5000, "ul": 5000, "sn": 5000}],
            "usedDanteAbilityCount": 50,
            "danteAbilityUsageLogs": [{"abilityId": 1, "count": 3}, {"abilityId": 2, "count": 4}],
            "clearTurn": 7,
            "missionConditionContexts": [{"id": 1, "type": 80001, "value": 999999}, {"id": 2, "type": 80002, "value": 5}],
            "inputAnalytics": {
                "duration": -1, "mouseReal": 10, "mouseSynthetic": 99, "mouseSyntheticRatio": 0.5,
                "keyReal": 2, "keySynthetic": 5, "keySyntheticRatio": 0.7, "platform": "proton-modded"
            }
        });
        sanitize_exit_mirror_dungeon_map_node(&mut packet, Some(&report));
        assert_eq!(packet["isOrigin"], 1);
        assert_eq!(packet["currentnode"], json!({"f": 9, "s": 5, "nid": 100}));
        assert_eq!(packet["dungeonunitlist"][0]["ch"], 10000);
        assert_eq!(packet["dungeonunitlist"][0]["cm"], 45);
        assert_eq!(packet["dungeonunitlist"][0]["l"], 99);
        assert_eq!(packet["dungeonunitlist"][0]["g"], 9);
        assert_eq!(packet["noderesult"], 1);
        assert_eq!(packet["statistics"][0]["gd"], 5000);
        assert_eq!(packet["statistics"][0]["rd"], 100);
        assert_eq!(packet["statistics"][1]["gd"], MAX_STAT_DAMAGE);
        assert_eq!(packet["statistics"][1]["rd"], MAX_STAT_DAMAGE);
        assert_eq!(packet["battlePassParameters"]["enemyKillCount"], 99);
        assert_eq!(packet["battlePassParameters"]["abnormalityKillCount"], 99);
        assert_eq!(packet["battlePassParameters"]["isUsedDailyChar"], true);
        assert_eq!(packet["abnormalityLogs"][0]["k"], 99);
        assert_eq!(packet["egoSkillStockList"], json!([{"t": "CR", "n": 120}, {"t": "NO", "n": 0}]));
        assert_eq!(packet["updatedEgoGifts"][0], json!({"id": 1, "un": 999, "ul": 999, "sn": 999}));
        assert_eq!(packet["usedDanteAbilityCount"], 7);
        assert_eq!(packet["clearTurn"], 0);
        assert_eq!(packet["missionConditionContexts"][0]["value"], 4321);
        assert_eq!(packet["missionConditionContexts"][1]["value"], 5);
        assert_eq!(packet["inputAnalytics"]["duration"], 0.0);
        assert_eq!(packet["inputAnalytics"]["mouseReal"], 10);
        assert_eq!(packet["inputAnalytics"]["mouseSynthetic"], 0);
        assert_eq!(packet["inputAnalytics"]["mouseSyntheticRatio"], 0.0);
        assert_eq!(packet["inputAnalytics"]["keySynthetic"], 0);
        assert_eq!(packet["inputAnalytics"]["keySyntheticRatio"], 0.0);
        assert_eq!(packet["inputAnalytics"]["platform"], "proton");
        let first = packet.clone();
        sanitize_exit_mirror_dungeon_map_node(&mut packet, Some(&report));
        assert_eq!(first, packet, "mirror exit sanitizer must be idempotent");
    }

    #[test]
    fn mirror_update_and_units_packets() {
        let mut update = json!({
            "isOrigin": 1,
            "currentnode": {"f": -1, "s": 7, "nid": 100},
            "choiceEventData": {"sl": [10415], "cs": 1, "ri": 0, "nei": 0},
            "dungeonUnitList": [{"pid": 10115, "ch": 10000, "cm": 45, "mhos": 0, "l": 65, "g": 4, "isp": 1}],
            "updatedEgoGifts": [{"id": 5, "un": 2, "ul": 1, "sn": 1}]
        });
        sanitize_update_mirror_dungeon_map_node(&mut update, None);
        assert_eq!(update["currentnode"], json!({"f": 0, "s": 7, "nid": 100}));
        assert_eq!(update["choiceEventData"], json!({"sl": [10415], "cs": 1, "ri": 0, "nei": 0}));
        assert_eq!(update["dungeonUnitList"][0]["ch"], 10000);
        assert_eq!(update["updatedEgoGifts"][0], json!({"id": 5, "un": 2, "ul": 1, "sn": 1}));
        let first = update.clone();
        sanitize_update_mirror_dungeon_map_node(&mut update, None);
        assert_eq!(first, update);

        let mut units = json!({
            "dungeonunitlist": [{"pid": 10115, "ch": 50000, "cm": 99, "mhos": 0, "l": 0}]
        });
        sanitize_update_mirror_dungeon_units(&mut units, None);
        assert_eq!(units["dungeonunitlist"][0]["ch"], 10000);
        assert_eq!(units["dungeonunitlist"][0]["cm"], 45);
        assert_eq!(units["dungeonunitlist"][0]["l"], 1);
        let first = units.clone();
        sanitize_update_mirror_dungeon_units(&mut units, None);
        assert_eq!(first, units);
    }

    #[test]
    fn stage_story_railway_packets() {
        let report = BattleReport {
            max_hit: 777,
            stats: vec![(10101, 1000, 50)],
            ..BattleReport::default()
        };
        let mut stage = json!({
            "mainchapterid": 91,
            "iswin": true,
            "turn": 1000,
            "battlePassParameters": {"enemyKillCount": 200, "abnormalityKillCount": 200},
            "abnormalityLogs": [{"id": 1, "k": 500}],
            "missionConditionContexts": [{"type": 80001, "value": 1}, {"type": 1, "value": 3}],
            "damageStatistics": [{"id": 10101, "gd": 1, "rd": 1}],
            "statistics": [{"id": 10101, "gd": 2, "rd": 2}],
            "unitInfo": [{"id": 10101, "level": 500, "gacksung": 20, "isdead": 5, "skinId": 99999999}],
            "usedDanteAbilityCount": 3,
            "danteAbilityUsageLogs": [{"abilityId": 1, "count": 3}]
        });
        sanitize_exit_stage_battle(&mut stage, Some(&report));
        assert_eq!(stage["mainchapterid"], 91);
        assert_eq!(stage["iswin"], true);
        assert_eq!(stage["turn"], 999);
        assert_eq!(stage["battlePassParameters"]["enemyKillCount"], 99);
        assert_eq!(stage["battlePassParameters"]["abnormalityKillCount"], 99);
        assert_eq!(stage["abnormalityLogs"][0]["k"], 99);
        assert_eq!(stage["missionConditionContexts"][0]["value"], 777);
        assert_eq!(stage["missionConditionContexts"][1]["value"], 3);
        assert_eq!(stage["damageStatistics"][0]["gd"], 1000);
        assert_eq!(stage["damageStatistics"][0]["rd"], 50);
        assert_eq!(stage["statistics"][0]["gd"], 1000);
        assert_eq!(stage["statistics"][0]["rd"], 50);
        assert_eq!(stage["unitInfo"][0]["level"], 99);
        assert_eq!(stage["unitInfo"][0]["gacksung"], 9);
        assert_eq!(stage["unitInfo"][0]["isdead"], 1);
        assert_eq!(stage["unitInfo"][0]["skinId"], MAX_SKIN_ID);
        assert_eq!(stage["usedDanteAbilityCount"], 3);
        let first = stage.clone();
        sanitize_exit_stage_battle(&mut stage, Some(&report));
        assert_eq!(first, stage);

        let mut story = json!({
            "noderesult": 5,
            "choiceEventData": {"sl": [1], "cs": 5, "ri": -9},
            "dungeonunitlist": [{"pid": 10101, "ch": 20000, "cm": -99, "mhos": 0, "l": 0, "g": 12, "sp": 0, "gi": 1, "order": -1}],
            "battlePassParameters": {"enemyKillCount": 500, "abnormalityKillCount": 500},
            "abnormalityLogs": [],
            "egoSkillStockList": [{"t": "CR", "n": 500}],
            "updatedEgoGifts": [{"id": 1, "un": 5000, "ul": 1, "sn": 1}],
            "statistics": [{"id": 10101, "gd": 5000000, "rd": 5000000}],
            "danteAbilityUsageLogs": [{"abilityId": 1, "count": 500}],
            "clearTurn": -1
        });
        sanitize_exit_story_dungeon_map_node(&mut story, Some(&report));
        assert_eq!(story["noderesult"], 1);
        assert_eq!(story["choiceEventData"], json!({"sl": [1], "cs": 5, "ri": -1}));
        assert_eq!(story["dungeonunitlist"][0]["ch"], 10000);
        assert_eq!(story["dungeonunitlist"][0]["cm"], -45);
        assert_eq!(story["dungeonunitlist"][0]["l"], 1);
        assert_eq!(story["dungeonunitlist"][0]["g"], 9);
        assert_eq!(story["battlePassParameters"]["enemyKillCount"], 99);
        assert_eq!(story["egoSkillStockList"][0]["n"], 120);
        assert_eq!(story["updatedEgoGifts"][0]["un"], 999);
        assert_eq!(story["statistics"][0]["gd"], 1000);
        assert_eq!(story["statistics"][0]["rd"], 50);
        assert_eq!(story["danteAbilityUsageLogs"][0]["count"], 99);
        assert_eq!(story["clearTurn"], 0);
        let first = story.clone();
        sanitize_exit_story_dungeon_map_node(&mut story, Some(&report));
        assert_eq!(first, story);

        let mut railway = json!({
            "dungeonId": 1,
            "clearTurn": 10000,
            "unitStatusList": [{"pid": 10101, "hp": 500000, "mp": 99, "isp": 9, "lv": 0, "g": 12, "gi": 20, "sid": 99999999, "pord": 500}],
            "egoSkillStockList": [{"t": "VI", "n": 999}],
            "battlePassParameters": {"enemyKillCount": 3, "abnormalityKillCount": 9},
            "abnormalityLogs": [{"id": 1, "k": -1}],
            "statistics": [{"id": 10101, "gd": 1, "rd": 99999999}],
            "danteAbilityUsageLogs": [{"abilityId": 1, "count": 1000}]
        });
        sanitize_exit_railway_dungeon_node(&mut railway, Some(&report));
        assert_eq!(railway["dungeonId"], 1);
        assert_eq!(railway["clearTurn"], 9999);
        assert_eq!(railway["unitStatusList"][0]["hp"], MAX_HP);
        assert_eq!(railway["unitStatusList"][0]["mp"], 45);
        assert_eq!(railway["unitStatusList"][0]["isp"], 1);
        assert_eq!(railway["unitStatusList"][0]["lv"], 1);
        assert_eq!(railway["unitStatusList"][0]["g"], 9);
        assert_eq!(railway["unitStatusList"][0]["gi"], 9);
        assert_eq!(railway["unitStatusList"][0]["sid"], MAX_SKIN_ID);
        assert_eq!(railway["unitStatusList"][0]["pord"], 99);
        assert_eq!(railway["egoSkillStockList"][0]["n"], 120);
        assert_eq!(railway["battlePassParameters"]["enemyKillCount"], 3);
        assert_eq!(railway["battlePassParameters"]["abnormalityKillCount"], 3);
        assert_eq!(railway["abnormalityLogs"][0]["k"], 0);
        assert_eq!(railway["statistics"][0]["gd"], 1000);
        assert_eq!(railway["statistics"][0]["rd"], 50);
        assert_eq!(railway["danteAbilityUsageLogs"][0]["count"], 99);
        let first = railway.clone();
        sanitize_exit_railway_dungeon_node(&mut railway, Some(&report));
        assert_eq!(first, railway);
    }

    #[test]
    fn domain_json_wrapper_routes_all_domains_and_reports_errors() {
        let report = BattleReport {
            max_hit: 123,
            stats: vec![(1, 10, 2)],
            ..BattleReport::default()
        };
        // input analytics
        let analytics = json!({"duration": -1, "platform": "windows-modded", "mouseReal": 5});
        let out = sanitize_domain_json(SanitizeDomain::InputAnalytics, &analytics.to_string(), None).unwrap();
        let out_value = parse(&out);
        assert_eq!(out_value["duration"], 0.0);
        assert_eq!(out_value["platform"], "windows");
        assert_eq!(out_value["mouseReal"], 5);
        assert_eq!(out_value["mouseSynthetic"], 0);
        assert_eq!(out_value["keyReal"], 0);

        // mirror exit
        let packet = json!({"clearTurn": 5, "statistics": [{"id": 1, "gd": 99, "rd": 99}]});
        let out = sanitize_domain_json(
            SanitizeDomain::ExitMirrorDungeonMapNode,
            &packet.to_string(),
            Some(&report),
        )
        .unwrap();
        let out_value = parse(&out);
        assert_eq!(out_value["clearTurn"], 0);
        assert_eq!(out_value["statistics"][0]["gd"], 10);
        assert_eq!(out_value["statistics"][0]["rd"], 2);

        // each remaining domain returns valid JSON and leaves unrelated keys alone
        for domain in [
            SanitizeDomain::UpdateMirrorDungeonMapNode,
            SanitizeDomain::UpdateMirrorDungeonUnits,
            SanitizeDomain::ExitStageBattle,
            SanitizeDomain::ExitStoryDungeonMapNode,
            SanitizeDomain::ExitRailwayDungeonNode,
            SanitizeDomain::RpgUpdateSaveData,
        ] {
            let packet = json!({"keep": true, "clearTurn": 20000});
            let out = sanitize_domain_json(domain, &packet.to_string(), Some(&report)).unwrap();
            let parsed = parse(&out);
            assert_eq!(parsed["keep"], true, "domain={}", domain.as_str());
            // idempotent at JSON string level
            let again = sanitize_domain_json(domain, &out, Some(&report)).unwrap();
            assert_eq!(out, again, "domain={}", domain.as_str());
        }
        assert_eq!(SanitizeDomain::InputAnalytics.as_str(), "input_analytics");
        assert_eq!(SanitizeDomain::RpgUpdateSaveData.as_str(), "rpg_update_save_data");

        assert_eq!(
            sanitize_domain_json(SanitizeDomain::RpgUpdateSaveData, "not json", None)
                .unwrap_err()
                .code(),
            "sanitize_json"
        );
        assert_eq!(
            sanitize_domain_json(SanitizeDomain::RpgUpdateSaveData, "[]", None)
                .unwrap_err()
                .code(),
            "sanitize_shape"
        );
        assert_eq!(
            sanitize_domain_json(SanitizeDomain::ExitMirrorDungeonMapNode, "null", None)
                .unwrap_err()
                .code(),
            "sanitize_shape"
        );
        assert_eq!(SanitizeError::Json.code(), "sanitize_json");
        assert_eq!(SanitizeError::Shape.code(), "sanitize_shape");
        assert_eq!(SanitizeError::Encode.code(), "sanitize_encode");
    }

    #[test]
    fn wrong_container_types_are_noops_and_never_panic() {
        let mut scalar = json!(42);
        sanitize_battle_pass_parameters(&mut scalar);
        sanitize_statistics(&mut scalar, None);
        sanitize_mission_condition_contexts(&mut scalar, None);
        sanitize_abnormality_logs(&mut scalar);
        sanitize_ego_skill_stock_list(&mut scalar);
        sanitize_updated_ego_gifts(&mut scalar);
        sanitize_dungeon_unit_list(&mut scalar);
        sanitize_current_node(&mut scalar);
        sanitize_choice_event_data(&mut scalar);
        sanitize_unit_info(&mut scalar);
        sanitize_unit_status_list(&mut scalar);
        sanitize_dante_ability_fields(&mut scalar);
        sanitize_rpg_items(&mut scalar);
        sanitize_rpg_player(&mut scalar);
        sanitize_rpg_ego_stocks(&mut scalar);
        sanitize_rpg_field_drops(&mut scalar);
        sanitize_rpg_npc_kills(&mut scalar);
        sanitize_exit_mirror_dungeon_map_node(&mut scalar, None);
        sanitize_exit_stage_battle(&mut scalar, None);
        sanitize_exit_story_dungeon_map_node(&mut scalar, None);
        sanitize_exit_railway_dungeon_node(&mut scalar, None);
        sanitize_rpg_update_save_data(&mut scalar);
        assert_eq!(scalar, json!(42));

        // non-object entries inside arrays are skipped, not converted/dropped
        let mut rows = json!([1, "x", null, {"k": 500}]);
        sanitize_abnormality_logs(&mut rows);
        assert_eq!(rows, json!([1, "x", null, {"k": 99}]));

        // wrong-type fields within objects are clamped to the lower bound (0/flags)
        let mut row = json!({"enemyKillCount": "many", "abnormalityKillCount": []});
        sanitize_battle_pass_parameters(&mut row);
        assert_eq!(row, json!({"enemyKillCount": 0, "abnormalityKillCount": 0}));
    }
}
