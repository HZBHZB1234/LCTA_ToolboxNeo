# 安全功能覆盖基线（最终复核 P7）

2026-12-31 · Neo 0.6.0 · `E:\desktop\work\LCTA_ToolboxNeo`

本文是「安全」类功能的**最终覆盖基线**（由 P7 最终复核重写，取代 P4 的 07 版本）：逐项列出已实现修改类功能改变的游戏状态/上报字段、对应的出网净化/伪造项、覆盖状态与证据。**没有任何一项经过真实游戏进程或真实服务器验证**：客户端只知道本地构造路径，服务器是唯一裁判；标为“已覆盖/部分”的结论仅指本地可验证的构造/发送路径，不代表服务器不会观察到异常，也不代表账号安全。所有净化项默认关闭，真实会话中逐项开启需要确认。修改类功能逐项状态见 [11-p3-real-report.md](11-p3-real-report.md)，本轮缺口与修复见 [15-final-review.md](15-final-review.md)。

状态记号与 P4 一致：`已覆盖`（该字段/路径在本地被明确处理且离线测试覆盖）；`部分`（只处理了部分字段、只跳过发送，或本地字段已处理但服务端判定/轨迹级一致性不可见）；`未覆盖`（有潜在上报/持久化路径但没有可验证挂点）；`无适用字段`（功能只影响本地显示/预测/内存或未找到出网字段）。

**当前统计（71 行）**：`已覆盖 0` / `部分 49` / `未覆盖 4` / `无适用字段 18`。P4 基线为 `部分 47 / 未覆盖 16 / 无适用字段 8`。本轮没有任何一行标为“已覆盖”：所有带出网字段的修改项都已完成本地字段净化/伪造，但服务端判定、奖励/进度发放与轨迹级（逐回合血量/击杀）一致性在本地不可见，因此仍为“部分”；没有把未覆盖伪装成已覆盖。

## 1. 已实现修改类功能与出网影响面（枚举）

`features/mods.rs` 与 `11-p3-real-report.md` 中的真实/部分实现项（M01–M25、A/B 修改项）按“改变的运行状态 → 可能进入的出网请求/字段 → 构造/发送位置”归类如下（游戏侧路径均在只读参考树 `E:\desktop\work\LimbusDecompile\il2csharp\out\limbus\r4_final_1229\Assembly-CSharp\` 下，发送方与序列化路径以 12-24 运行时名称为准）：

| 修改类别（项） | 改变的运行状态 | 可能进入的请求/字段 | 构造/发送位置（游戏证据） | 本工具挂点 |
|---|---|---|---|---|
| 伤害倍率/结算层/拼点/硬币/即死/清敌/击杀（M04–M06、M11–M15、A03/A04/A06/A07/A11/A14/A21、B01/B04/B05/B06） | 敌我 HP、伤害、击杀、回合数、胜负 | ① `BattleLogSet` JSON：`logs[].dam[].val`、`ba[].hp`、`ba[].bf`、`logs[].egs`；② 镜牢结算 `ReqPacket_ExitMirrorDungeonMapNode`：`statistics[].gd/rd`、`battlePassParameters.enemyKillCount/abnormalityKillCount`、`missionConditionContexts[].value`、`abnormalityLogs[].k`、`dungeonunitlist[].ch`、`noderesult`、`clearTurn`、`usedDanteAbilityCount`、`danteAbilityUsageLogs`；③ 关卡/剧情/铁道结算 `ReqPacket_ExitStageBattle`（`turn`、`damageStatistics`、`battlePassParameters`、`abnormalityLogs`、`missionConditionContexts`、`danteAbilityUsageLogs`、`unitInfo`）、`ReqPacket_ExitStoryDungeonMapNode`、`ReqPacket_ExitRailwayDungeonNode`；④ 镜牢单位同步 `ReqPacket_UpdateMirrorDungeonMapNode/Units` | 日志：`Logger/Battle/BattleLogger_V2.cs:244-310` 经 `Server/ReqPacket_SubAccountLog.cs:35-61` 构造并上传（normal/story/mirror/railway/bossraid 五条命令都经该构造器）；镜牢结算：`UserMirrorDungeonSaveData.cs:1718-1748`、`Server/HttpExitMirrorDungeonMapNodeCommand.cs:24-30` 调 `Server/ReqPacket_ExitMirrorDungeonMapNode.cs:39-406`；关卡结算：`Server/HttpExitStageBattleCommand.cs:26`、`ExitStoryBattleCommand.cs:43` 调 `Server/ReqPacket_ExitStageBattle.cs`；剧情地牢：`UserStoryDungeonSaveData.cs:508` / `Server/HttpExitStoryDungeonMapNodeCommand.cs:28`；铁道：`UserRailwayDungeonSaveData.cs:480` / `Server/HttpExitRailwayDungeonNodeCommand.cs:29`；单位同步：`UserMirrorDungeonSaveData.cs:1556,1776`、`Server/HttpUpdateMirrorDungeonMapNodeCommand.cs:28`、`HttpUpdateMirrorDungeonUnitsCommand.cs:28` | X02-battle（`Server.ReqPacket_SubAccountLog..ctor` 改写 log 实参）、X02-settle（`ExitMirrorDungeonMapNode`、`UpdateMirrorDungeon*`）、X02-stage（`ExitStageBattle`、`ExitStoryDungeonMapNode`、`ExitRailwayDungeonNode`） |
| SP/理智类（M09、M10、A12、B02、B03） | 单位 SP、恐慌触发 | 日志 `ba[].mp`（-45..45）；单位列表 `cm`（-45..45） | 同上一行 | X02-battle / X02-settle / X02-stage |
| 生命保护/回血/回满/生命调整/护盾/状态/加速/解除混乱（M07/M08/A05/A10/A17/A18/A19/A20/A24/A25） | 我方 HP 不低于 1、回满、护盾、状态层数、速度 | 日志 `before.un[].hp/mp`、`ba[].hp/mp/bf`、`egs`；结算单位列表 `mhos/ch/cm`、`isp`、`l/g`；`unitInfo[].isdead` | 同上 | X02-battle / X02-settle / X02-stage |
| 树苗次数（M16/M17/B07） | 光之树能力剩余次数/使用次数 | 结算 `usedDanteAbilityCount`、`danteAbilityUsageLogs[].abilityId/count`；关卡结算同字段 | `UserMirrorDungeonSaveData.cs:1718-1738`、`Server/ReqPacket_ExitStageBattle.cs:29,62` | X02-settle / X02-stage |
| 全局变速/自动战斗/自动提交/自动目标（M02/M18/A08/A29/A30/A31） | 时间倍率、行动时序、提交来源 | 战报无时间戳字段；结算 `turn`/`clearTurn`；`Security.SpeedHackHandler.SendReportIfNotReported` 的 `ReqPacket_ReportSpeedHack`；输入统计 | `Security/SpeedHackHandler.cs:284-310`；`ReqPacket_SubAccountLog`；`Player*` 结算 | X02-other（仅抑制 SpeedHack 上报）、X02-settle/stage（`turn`/`clearTurn` 有界）、X02-battle |
| 输入统计/剧情跳过（M01、X01） | 合成输入计数、剧情进度 | `Server.MirrorDungeonInputAnalytics`（`duration/mouseReal/mouseSynthetic/mouseSyntheticRatio/keyReal/keySynthetic/keySyntheticRatio/platform`）内嵌于镜牢结算与退出节点；`SendInput` 合成按键 | `Server/MirrorDungeonInputAnalytics.cs:21-78`、`Server/ReqPacket_ExitMirrorDungeonMapNode.cs:396-402`；`GlobalGameManager.SetFrameRateOnSceneLoaded` | X01（CommonLib 9 导出）+ X02-in/X02-other（分析对象 7 数值 + platform） |
| 预测/选招（M03） | 仅 `BattleActionModel.GetExpectedCalculation/GetParryingCalculation` 的 UI 预测值 | 无出网字段（实际结算仍由游戏正常逻辑计算） | `BattleActionModel`（mods.rs 绑定） | 无适用字段 |
| RPG 探索（M19–M24、B08–B12） | 角色 HP/MP、攻击、饰品数量、移动速度 | `Server.ReqPacket_Chapter10RPGUpdateSaveData`（`player[].mp`、`items[].count`、`egoStocks[].count`、`fieldDrops[].count`、`npcKills[].killed` 等）；HP/攻击/移速无对应出网行 | 行构造 `Server/Chapter10RpgSaveWireCodec.cs:1622-1792`（`MakeItemRow`/`MakePlayerRow` 等）；发送 `Server/Chapter10RPGSaveSync.cs:269,297,3609,3890`、`RPGSystem/RpgSaveInjector.cs:17-42`（`Prepare` → `BuildFullSnapshot`、`SendAsync`） | X02-rpg（`RPGSystem.RpgSaveInjector.SendAsync` 参数 packet 的存档行有界） |
| 本地物品/狂气/皮肤（A27/A28/M25/B13） | 本地缓存/显示值、皮肤可用性 | 未找到主动上报字段；消耗/购买/编队请求由服务端按权威数据校验（装备未拥有皮肤的 `skinId` 可能被校验） | — | 未覆盖（见 §5） |

其它出网路径核对结论（对 `Server/ReqPacket_*.cs` 全量清单与 `HttpRequestCommand` 发送器检索）：

- `ReqPacket_ExitMirrorDungeon`（退出整个镜牢，`Server/ReqPacket_ExitMirrorDungeon.cs:9-33`）除 `PacketId` 外无结算字段——无适用字段；奖励/进度由前置节点包与服务端决定。
- `ReqPacket_ExitStoryDungeon` / `ReqPacket_ExitRailwayDungeon` 同样只有 `PacketId`/关卡标识，无受修改项影响的数值字段。
- `ReqPacket_ReportSpeedHack` 归 X02-other（仅当本会话启用过修改项时短路 `SendReportIfNotReported`，`Security/SpeedHackHandler.cs:284-310`）。
- `ReqPacket_UpdateStoryDungeonMapNode/Units`、`ReqPacket_UpdateMirrorDungeon` 等编队/节点同步包只携带节点/编队标识或单位列表；单位列表与 X02-settle 的 `dungeonunitlist` 同构（`DungeonSaveUnitInfoFormat` 字段），**未单独挂钩**，其单位数值仍可能带出修改后的 HP/SP（见 §5 残留项 R13）。
- 成就/通行证/任务完成请求（`ReqPacket_Complete*`、`ReqPacket_Acquire*` 等）由服务端成就/任务状态驱动，本地无修改项直接写入其请求字段。
- RPG 除 `Chapter10RPGUpdateSaveData` 外仅有 Get/Reset/Restore 类请求，无伤害/HP 结果行。

## 2. 出网净化项（X02 六域）与挂点（证据）

所有净化项默认关闭；真实会话中变更需 `confirmed=true`（`crates/game-enhancement/src/lib.rs:97-113`）；离线演练拒绝任何非默认 `security`（`src-tauri/src/game_enhancement/mod.rs:380`）。每个域绑定失败写回执错误码（`class_not_found`/`method_not_found`/`field_not_found`/`hook_conflict`/`hook_already_installed`/`restore_incomplete` 等），不静默成功。

| 域 / 回执 | 挂点（canonical → 12-24 原生类） | 净化/伪造字段与规则 | 证据（代码 / 离线测试） |
|---|---|---|---|
| X02-in / X02-other | `Server.MirrorDungeonInputAnalytics..ctor` → 原生同名（未改名） | 7 个数值字段：`duration` 有限非负；`mouseReal/keyReal` 非负；合成计数与比例归 0（`input` 域）；比例按 `synthetic/(real+synthetic)` 重算；`platform` 去 `-modded` 归一为 `windows`/`proton`（`other` 域） | `crates/game-enhancement/src/security.rs:155-286`（`synthetic_ratio`/`sanitize_analytics`）；`native/game-enhancement/src/features/security.rs` `sanitize_analytics_object`；单测 `security.rs::analytics_normalisation_covers_fields` |
| X02-battle | `Server.ReqPacket_SubAccountLog..ctor(uuid, log, platform)` → `""!GDKGIIBIBOC`（字段 `uuid/log/platform/url/type` 保留原名） | **不再跳过/短路 BattleLog 上传**：`before` 读取实参 `log`（UTF-16 托管字符串，≤4 MiB），解析 `BattleLogSet` JSON，按 §3 规则有界化/缩放伪造后经 `il2cpp_string_new` 生成新字符串并改写 `args[2]`；原构造器、五条 `HttpBattleLog*Command` 与网络发送照常执行。仅当本会话启用过修改项（`mods_touched`，与旧实现同一门控）时改写；解析失败保留原日志继续上传并写回执错误码 | `native/game-enhancement/src/features/security.rs` `OutRole::BattleLog`、`battle_log_rewrite_allowed`；`crates/game-enhancement/src/sanitize.rs:137-450`；单测 `sanitize::tests::battle_log_*`、原生 `battle_log_rewrites_instead_of_suppressing` |
| X02-settle | `Server.ReqPacket_ExitMirrorDungeonMapNode..ctor`（17 参）→ `""!NBDFGIDHPEN`；`Server.ReqPacket_UpdateMirrorDungeonMapNode..ctor`（5 参）→ `""!LGDDIPMCGEG`；`Server.ReqPacket_UpdateMirrorDungeonUnits..ctor`（2 参）→ `""!AHIJKDHLAGN` | 镜牢结算：`clearTurn` 归 **0**（真实抓包恒 0，构造器从不赋值）；`usedDanteAbilityCount` 与 `danteAbilityUsageLogs[].count`（0..99）一致，列表为空时钳到 0..999；`noderesult`/`isupdatedEgoSkillStock` 归 0/1；`statistics[].gd/rd` 与刚净化的战报同源（无战报时 gd≤1e6、rd≤gd）；`battlePassParameters.enemyKillCount≤99`、`abnormalityKillCount≤enemyKillCount`；`missionConditionContexts[].value`（类型 `80001`＝单次技能最大伤害，取自净化后战报 `max_hit`；其余 ≤999999）；`abnormalityLogs[].k` 0..99；`egoSkillStockList[].n` 0..120 且未知 `t` 归 0；`updatedEgoGifts[].un≤999/ul≤9/sn≤999`、`id≥0`；`dungeonunitlist[].mhos/ch/cm`（ch≤mhos，cm∈[-45,45]）、`l/g/isp/sid/mlos` 有界；`currentnode`/`choiceEventData` 非负有界；内嵌 `inputAnalytics` 同 X02-in/other 规则。单位同步包只净化 `dungeonUnitList`（同规则）、`updatedEgoGifts`、`currentnode`/`choiceEventData` | `native/.../security.rs` `sanitize_mirror_settlement`、`sanitize_mirror_node`、`sanitize_mirror_units`、`clean_*` 字段清理器；`crates/.../sanitize.rs:454-551`；单测 `sanitize::settlement_policies_bound_every_field` |
| X02-stage | `Server.ReqPacket_ExitStageBattle..ctor`（1 参 `StageNormalReqResultFormat`）→ `""!NLEJCGNOPGB`；`Server.ReqPacket_ExitStoryDungeonMapNode..ctor`（16 参）→ `""!KHBCCHHNNMF`；`Server.ReqPacket_ExitRailwayDungeonNode..ctor`（14 参）→ `""!JIFOEHHOLOJ` | 关卡结算：`turn` 0..999、`damageStatistics[].gd/rd` 与战报同源、`battlePassParameters` 同上、`abnormalityLogs[].k`、`missionConditionContexts`（含 80001 同源）、`danteAbilityUsageLogs`+`usedDanteAbilityCount`、`unitInfo[].level/gacksung/order/isrental/isdead/skinId` 与 `egos[]` 有界；剧情地牢：`noderesult` 0/1、`clearTurn` 0..9999、单位列表（`StoryDungeonSaveUnitInfoFormat` 的 `sp/gi/order` 与基类字段）、`statistics`、`battlePassParameters`、`abnormalityLogs`、`egoSkillStockList`、`updatedEgoGifts`、`danteAbilityUsageLogs`、`isupdatedEgoSkillStock`；铁道：`clearTurn` 0..9999、`statistics`（`RailwayStatisticsDataFormat`）、`battlePassParameters`、`abnormalityLogs`、`egoSkillStockList`（`RailwayEGOStockFormat`）、`danteAbilityUsageLogs`、`unitStatusList[]`（hp/mp/pid/isp/sp/lv/g/sid/pord 有界） | `native/.../security.rs` `sanitize_stage_battle`、`sanitize_story_node`、`sanitize_railway_node`、`clean_relay_units`、`clean_stage_units`；`crates/.../sanitize.rs:454-551` |
| X02-rpg | `RPGSystem.RpgSaveInjector.SendAsync(ReqPacket_Chapter10RPGUpdateSaveData)`（静态分析：签名保留原名；`UniTask<bool>` 为 16 字节 struct，x64 ABI 隐藏返回指针在 rcx、`this` 在 rdx、packet 在 r8，即固定读取 `args[2]`） | `ReqPacket_Chapter10RPGUpdateSaveData` → `""!NBDCLIMLCGN` 的行：`items[].itemId/count(≤9999)/enabled(0/1)`、`player[].playerId/mp`（保留 `int.MinValue` 未变哨兵，其它钳到 -45..45）、`egoStocks[].attributeType(0..12)/count(≤120)`、`fieldDrops[].count(≤9999)`、`npcKills[].killed(0..99)` | `native/.../security.rs` `sanitize_rpg`、`OutRole::Rpg` before 分支；`crates/.../sanitize.rs:539-551` |
| X02-other（另一子项） | `Security.SpeedHackHandler.SendReportIfNotReported` → 原生同名 | 本会话启用过修改项时 `before` 短路（返回 0）抑制 `ReqPacket_ReportSpeedHack`；**不抑制 BattleLog 上传**（战报改为内容净化后照常发送） | `native/.../security.rs` `OutRole::SpeedHack`；回执共享 `X02-other` |

### 2.1 运行时类名解析（不依赖 PortableLethe）

12-24 构建对 `Server.ReqPacket_*` 与 `Server.*Format` 类型整体改名为 11 位混淆名且清空 namespace（字段名与 `.ctor` 参数顺序保留）。本任务按既有 H 方案使用：

- `crates/game-enhancement/data/aliases.json`：29 条 GA 绑定别名（`gaSha256=b3ceb74b…`，含原 1 条 + 本轮 28 条；证据 = 官方 DeobfuscationMap 类型行 + 12-24 dump 字段/构造器签名 + 只读 `ilspycmd -t` 读取 `BepInEx/interop/Assembly-CSharp.dll` 的 `[ObfuscatedName]`，三方一致）。
- `crates/game-enhancement/data/structural.json`：20 条构建无关类级不变量提示（原 1 条 + 本轮 19 条）：带唯一字段组合/构造器签名的请求包与子格式类；`id/gd/rd` 统计行、`{t,n}` 库存行等歧义格式类**不加提示**，在未知构建上按 fail-closed 写回执错误（不会猜偏移）。
- 所有字段读取按运行时字段 kind 处理（`ValueType` 枚举按 32 位底层整数读写，`native/.../security.rs` `find_field` 一组），不假设外层对象类未被改名。
- 既有 `X01`/`X02-in` 使用的 `CommonLib.dll` 导出与 `MirrorDungeonInputAnalytics` 仍未改名。

## 3. 战报净化/伪造规则（X02-battle，数值来自 `crates/game-enhancement/src/sanitize.rs`）

对 `BattleLogSet` JSON（`{v, before{t,sid,egi,egs,un,f}, logs[{w,r,ba[{uid,id,hp,mp,bf[{id,va}]}],sk[{uid,aid,sid,ty,ta,i,aw,tc}],egs[7],dam[{id1,id2,aid,val,dst,bfk}]}]}`）执行：

1. 结构：`v` 归 0（真实客户端 `SetBefore` 从未赋值）；`logs` 截到 200 回合、`ba`≤32、`bf`≤64、`sk`≤256、`dam`≤4096、`egi`≤64、`un`≤32；回合 `(w,r)` 强制非递减。
2. 有界：HP 0..99999（`before.un[].hp` 1..99999）；SP/理智 -45..45（游戏理智区间）；等级 1..99、gacksung 0..9；buff `id≥0`、层数 `va` -9999..9999；技能字段 0..99/非负；EGO 库存 `egs` 0..120（SOM `config.py` `ego_stock_cap=120`，抓包 CR=51/IN=112）；礼物计数 `un/ul` 0..999；`dam[].val` 单次 0..9999（SOM 真机语料单技能伤害 p10/p50/p90 = 128/373/2327，`mission_condition.py`）。
3. 伪造缩放：按战报中玩家 uid（`ba[].id` ∈ `before.un[].pid`）把每个玩家累计造成/承受伤害缩放到 ≤99999（`MAX_PLAYER_TOTAL_DAMAGE`；按比例向下取整，幂等，不制造零和或超界事件）；战报输出的 `BattleReport{total_dealt,total_taken,max_hit,stats[(pid,gd,rd)],final_egs,turns}` 交给结算净化器，使 `statistics`/`damageStatistics`/`missionConditionContexts(80001)` 与战报同源（SeedOfMirror `battle_sim.py::synth_battle_log_json` + `mission_condition.py::condition_values` 的同源思路）。
4. 失败语义：非 JSON/非对象/无 `logs` 数组 ⇒ 返回错误码 `battle_log_json`/`battle_log_shape`（回执 `X02-battle` 标错），**仍以原日志继续上传**，不丢包、不静默。

已明确的限制：不重建逐回合 `ba[].hp`/击杀轨迹，不伪造整场胜负、波次数量与奖励；伤害缩放保持事件方向但不再与 `ba[].hp` 逐点可加（真实日志本身也含治疗/护盾等非可加项）。

## 4. 字段语义与数值依据（参考 SeedOfMirror-server，只读）

| 规则 | 取值/公式 | 依据 |
|---|---|---|
| 战报结构 `{v,before,logs,ba,sk,egs,dam}` 与字段名 | 原样保留，只改数值 | `battle_sim.py::synth_battle_log_json`（SOM）与 `docs/BATTLE_LOG.md` 字段表 |
| `clearTurn` | 镜牢结算恒 0 | SOM `to_payload` 注释“真机核实 clearTurn 恒上报 0”；游戏 `ReqPacket_ExitMirrorDungeonMapNode` 构造器不赋值 |
| `missionConditionContexts` | `{80001}=max(玩家单次伤害)`；其余 0..999999 | SOM `mission_condition.py::condition_values/build_contexts`（真机 16,347 非零样本 p10/p50/p90=128/373/2327） |
| `battlePassParameters` | enemyKill≤99、abnormalityKill≤enemyKill | SOM 官方语义（异常体关卡两者相等，普通关卡异常击杀恒 0）+ `battle_sim.py::to_payload` |
| `statistics`/`damageStatistics` | gd、rd 与战报同源；无战报时 gd≤1e6、rd≤gd（SOM 合成 rd=0..0.15gd） | SOM `battle_sim.py::to_payload`/`final_units` |
| `egoSkillStockList` | n∈[0,120]，`t` ∈ `CR,SC,AM,SH,AZ,IN,VI`（`NO` 占位），未知 `t` 归 0 | 游戏 `ATTRIBUTE_TYPE_FORSERVER.cs`、`DungeonEgoSkillStock.GetServerFormat`；SOM `config.py` `ego_stock_cap=120` 与 `SIN_CODES` |
| `danteAbilityUsageLogs`/`usedDanteAbilityCount` | count 0..99，总数 = 列表和（≤999），空列表按 0..999 | 游戏 `DanteAbilityUsedLogFormat{abilityId,count}`；SOM `battle_sim.py` 默认 0/空 |
| 单位 `mhos/ch/cm` | ch∈[0,mhos]；cm∈[-45,45]；l 1..99；g 0..9 | 游戏 `DungeonSaveUnitInfoFormat` 字段；SOM `build_before_from_save` 的 `hp/SP` 口径 |
| HP/SP/库存/伤害上限 | 99999 / -45..45 / 120 / 9999（单次）、99999（每人累计） | 见上；上限取“宽松但可解释”的正常带上界，不含复制/倍率特征 |
| RPG 行 | count≤9999、mp -45..45 且保留 `int.MinValue` 哨兵、attributeType 0..12、killed 0..99 | 游戏 `Chapter10RpgSaveWireCodec.MakeItemRow/MakePlayerRow`、`RpgSet` 字段；SOM 存档行同构 |

这些值全是**伪造/归一**值：正常范围内的原值保持不变，超界才改写；不声称与官方统计分布完全一致（SOM 文档也明确“自洽优先于像真人”），也不声称能骗过服务端逻辑校验。

## 5. 覆盖基线表（修改项 → 影响字段/场景 → 净化项 → 状态 → 证据）

每行的“影响字段/场景”只列可能随该修改项带上网络的字段/场景；“证据”指向净化代码与离线测试/文档位置（`sanitize.rs` = `crates/game-enhancement/src/sanitize.rs`；`nat/sec.rs` = `native/game-enhancement/src/features/security.rs`；`security.json` = `data/security.json` 同行）。计划/限制详见 [15-final-review.md](15-final-review.md)。

| 修改项 | 影响字段/场景 | 净化项 | 状态 | 证据 |
|---|---|---|---|---|
| M01 剧情自动跳过 | SendInput 合成按键统计；剧情推进/观看记录；战斗日志（若有战斗） | X01 / X02-battle | 部分 | `security.rs` 审计/`nat/sec.rs` `OutRole::BattleLog`；进度为服务端状态（R1） |
| M02 全局变速 | SpeedHack 上报；任务/关卡用时；`turn`/`clearTurn` | X02-other / X02-stage / X02-settle | 部分 | `nat/sec.rs` `OutRole::SpeedHack`；`sanitize.rs` `reconcile_unit_vitals`/`MAX_TURN`；服务端时间校验不可见（R2） |
| M03 麻痹胜率修正 | 仅本地预测计算，无出网字段 | 无适用字段 | 无适用字段 | `features/mods.rs` `GetExpectedCalculation`；`security.json` |
| M04 己方伤害倍率 | 战报 `dam.val/ba.hp/egs`；`statistics.gd`；`missionConditionContexts(80001)`；击杀；单位列表 | X02-battle / X02-settle / X02-stage / X02-in | 部分 | `sanitize.rs:137-450,454-495`；`nat/sec.rs` `sanitize_mirror_settlement`；R3（轨迹） |
| M05 己方承伤倍率 | 战报 `dam.val(rd)/ba.hp`；`statistics.rd`；单位列表 | 同上 | 部分 | 同上；R3 |
| M06 伤害结算层 | 同 M04/M05（护甲/技能层未实现） | 同上 | 部分 | 同上 |
| M07 我方生命保护 | 战报 `ba.hp`；单位列表 `ch`；失败/阵亡结果 | X02-battle / X02-settle / X02-stage | 部分 | `sanitize.rs` `reconcile_unit_vitals`；结果/阵亡不可伪造（R4） |
| M08 己方全体回血 | 战报 `ba.hp`；单位列表 `ch` | 同上 | 部分 | 同上；治疗轨迹未伪造（R3） |
| M09 SP 消耗保护 | 战报 `ba.mp`；单位列表 `cm` | 同上 | 部分 | `sanitize.rs` `MIN_SP/MAX_SP`；SP 轨迹未伪造（R3） |
| M10 指定理智 | 同 M09 | 同上 | 部分 | 同上 |
| M11 拼点加值 | 拼点明细不在出网字段；间接伤害/胜负 | X02-battle / X02-settle / X02-stage | 部分 | 拼点无字段（R5）；伤害按 M04 |
| M12 硬币威力 | 同 M11；战报无硬币明细 | 同上 | 部分 | R5 |
| M13 敌方单次削血 | 战报 `dam.val/ba`；`statistics`；击杀；`clearTurn` | X02-battle / X02-settle / X02-stage | 部分 | `nat/sec.rs` `sanitize_mirror_settlement`；`sanitize.rs:137-450`；R3/R4 |
| M14 后续伤害必杀 | 同 M13；波次/首领阶段 | 同上 | 部分 | 同上；波次不在结算包内（R3） |
| M15 登场即死 | 同 M13；敌方存活轨迹 | 同上 | 部分 | 同上；R3 |
| M16 树苗不消耗 | `usedDanteAbilityCount`；`danteAbilityUsageLogs`；战报 | X02-settle / X02-stage / X02-battle | 部分 | `sanitize.rs` `reconcile_dante_usage/dante_usage_total`；`nat/sec.rs` `clean_dante`；剩余次数不在出网包（R6） |
| M17 指定树苗次数 | 同 M16；本地剩余次数 | 同上 | 部分 | 同上；R6 |
| M18 胜率自动战斗 | 战报/结算结果；操作来源/耗时 | X02-battle / X02-settle / X02-stage / X01 | 部分 | 自动提交非合成输入；来源/耗时无字段（R7） |
| M19 RPG 全队恢复 | RPG 存档行仅 `player.mp` 等，无 HP 字段 | 无适用字段 | 无适用字段 | `ReqPacket_Chapter10RPGUpdateSaveData.cs:12-22`；`Chapter10RpgSaveWireCodec.cs:1790-1800` |
| M20 RPG 指定生命 | 同 M19 | 无适用字段 | 无适用字段 | 同上 |
| M21 RPG 攻击加成 | 探索战斗无独立出网结果行 | 无适用字段 | 无适用字段 | `Server/ReqPacket_Chapter10RPG*` 仅存档同步；R8 |
| M22 RPG 攻击覆盖 | 同 M21 | 无适用字段 | 无适用字段 | 同上；R8 |
| M23 RPG 饰品补齐 | `ReqPacket_Chapter10RPGUpdateSaveData.items[].count/enabled` | X02-rpg | 部分 | `nat/sec.rs` `sanitize_rpg`；`sanitize.rs` `reconcile_rpg_count`；来源链服务端判定（R9） |
| M24 RPG 探索移速 | 无移动/耗时出网字段 | 无适用字段 | 无适用字段 | 存档行无该字段；R8 |
| M25 全部皮肤解锁 | 当前类型缺失未生效；编队/皮肤请求 `skinId` | 未覆盖 | 未覆盖 | R10 |
| A03 己方伤害倍率 | 同 M04 | X02-battle / X02-settle / X02-stage / X02-in | 部分 | 同 M04 |
| A04 承伤倍率 | 同 M05 | 同上 | 部分 | 同 M05 |
| A05 生命保护 | 同 M07 | X02-battle / X02-settle / X02-stage | 部分 | 同 M07 |
| A06 后续伤害必杀 | 同 M14 | 同上 | 部分 | 同 M14 |
| A07 当场清敌 | 战报/统计/击杀/单位列表 | 同上 | 部分 | R3 |
| A08 全局变速 | 同 M02 | X02-other / X02-battle / X02-settle / X02-stage | 部分 | 同 M02 |
| A10 单位生命调整 | 战报 `before.un[].hp/ba.hp`；单位列表 `mhos/ch` | X02-battle / X02-settle / X02-stage | 部分 | `sanitize.rs:499-505`；`nat/sec.rs` `clean_units` |
| A11 硬币正反面 | 同 M12 | 同上 | 部分 | R5 |
| A12 理智锁满 | 同 M09 | 同上 | 部分 | R3 |
| A14 倍率组合预设 | 由 M04/M05/M07 组合 | 同上 | 部分 | 同 M04/M05/M07 |
| A17 单体/全体回满 | 同 M08 | 同上 | 部分 | R3 |
| A18 护盾 | 护盾不在出网字段；影响承伤统计 | X02-battle / X02-settle / X02-stage | 部分 | R5 |
| A19 单位加速 | 行动顺序不在出网字段；影响结果 | 同上 | 部分 | R5 |
| A20 解除混乱 | 战报 `ba.bf`；状态集合 | 同上 | 部分 | `sanitize.rs` buff 有界；`nat/sec.rs` `clean_units`；R5 |
| A21 单体击杀 | 同 A07 | 同上 | 部分 | R3 |
| A24 添加状态 | 战报 `bf` 条数/层数 | X02-battle / X02-settle / X02-stage | 部分 | `sanitize.rs` `MAX_BUFFS`/`va`；R5 |
| A25 清理状态 | 同 A24 | 同上 | 部分 | R5 |
| A27 本地物品调整 | 本地缓存，无主动上报字段；消耗请求服务端权威校验 | 未覆盖 | 未覆盖 | R11 |
| A28 本地狂气显示值 | 本地显示值，无上报字段 | 未覆盖 | 未覆盖 | R11 |
| A29 自动提交与延迟 | 战报/结算；操作来源/延迟无字段 | X02-battle / X02-settle / X02-stage | 部分 | R7 |
| A30 自动指定目标 | 目标选择无字段；结果字段 | 同上 | 部分 | R7 |
| A31 手动提交 | 提交次数/时间无字段；战报/结算 | 同上 | 部分 | R7 |
| A32 防误触锁定 | 仅面板 UI | 无适用字段 | 无适用字段 | `SecurityPanel.vue` |
| A33 偏好持久化 | 仅本地偏好 | 无适用字段 | 无适用字段 | `preferences.ts` |
| A34 恢复默认/复位 | 本地控制动作 | 无适用字段 | 无适用字段 | `mod.rs` |
| B01 伤害结算层 | 同 M06 | X02-battle / X02-settle / X02-stage | 部分 | 同 M06 |
| B02 SP 消耗保护 | 同 M09 | 同上 | 部分 | 同 M09 |
| B03 指定 SP | 同 M10 | 同上 | 部分 | 同 M10 |
| B04 拼点加值 | 同 M11 | 同上 | 部分 | 同 M11 |
| B05 硬币威力 | 同 M12 | 同上 | 部分 | 同 M12 |
| B06 登场即死 | 同 M15 | 同上 | 部分 | 同 M15 |
| B07 树苗不消耗 | 同 M16 | X02-settle / X02-stage / X02-battle | 部分 | 同 M16 |
| B08 RPG 指定生命 | 同 M20 | 无适用字段 | 无适用字段 | 同 M20 |
| B09 RPG 全队恢复 | 同 M19 | 无适用字段 | 无适用字段 | 同 M19 |
| B10 RPG 攻击覆盖 | 同 M22 | 无适用字段 | 无适用字段 | 同 M22 |
| B11 RPG 饰品补齐 | 同 M23 | X02-rpg | 部分 | 同 M23 |
| B12 RPG 探索移速 | 同 M24 | 无适用字段 | 无适用字段 | 同 M24 |
| B13 全部皮肤解锁 | 同 M25 | 未覆盖 | 未覆盖 | 同 M25 |
| B17 热键提示与冲突 | 仅面板 | 无适用字段 | 无适用字段 | `SecurityPanel.vue` |
| B18 全部停用 | 本地控制动作 | 无适用字段 | 无适用字段 | `mod.rs` |
| B19 真实许可 | 本地许可 | 无适用字段 | 无适用字段 | `lib.rs` |
| B21 会话核对 | 仅面板 | 无适用字段 | 无适用字段 | `security.ts` |
| B24 版本/协议表 | 仅面板 | 无适用字段 | 无适用字段 | `security.ts` |
| X01 输入反检测（重做） | 输入统计 8 字段 | X01 / X02-in | 部分 | `security.rs:155-286`；服务器判定不可见（R12） |
| X02 出网上报改写 | 六域全部出网字段 | X02-in / X02-battle / X02-settle / X02-stage / X02-rpg / X02-other | 部分 | `sanitize.rs`、`nat/sec.rs` `sanitize_*`、`data/security.json`；R1–R13 |
| X03 伪造战斗结果或日志 | 战报内容、结算统计/任务条件 | X02-battle / X02-settle / X02-stage | 部分 | `sanitize.rs:137-450`；不伪造整场胜负/奖励/回放（R4） |

### 5.1 仍未覆盖项（R 清单）与原因

| 编号 | 未覆盖/残留项 | 涉及修改项 | 原因与影响 |
|---|---|---|---|
| R1 | 剧情观看/跳过进度、任务进度是否被跳过判定 | M01 | 进度由服务端记录且本地无对应上报字段；只能影响账号数据一致性判定 |
| R2 | 关卡/任务实际用时、服务器时间校验 | M02、A08 | 战报与结算包不含时间戳；`duration` 只是输入统计窗口（已有限界），真实 wall-clock 无法本地伪造 |
| R3 | 战报 `ba[].hp`/敌方消失轨迹、击杀回合、波次轨迹级一致性 | M04/M05/M08/M09/M10/M13–M15/A07/A10/A12/A17/A21 | 只做有界与同源聚合；不重建逐回合血量/死亡脚本。若服务端做回合级语义校验（如 HP 递减与 dam 累计匹配），仍可能被发现 |
| R4 | 整场胜负、失败结算、奖励/进度发放 | M07/M13–M15/A07/A21/A06 | 由游戏与服务端按关卡状态决定，本地伪造会破坏正常进度；仅 `noderesult` 0/1 有界，未翻转结果 |
| R5 | 拼点/硬币/护盾/行动顺序/状态合法性与可达性 | M11/M12/A11/A18/A19/A20/A24/A25 | 这些实体的明细不在战报/结算字段内；仅能净化其影响的结果字段与 `bf` 有界 |
| R6 | 树苗剩余次数与使用记录的全局资源一致性 | M16/M17/B07 | 结算包只有使用计数与日志；剩余资源在服务端账本与本地管理器，未发现出网字段 |
| R7 | 自动战斗/自动提交/自动目标的操作来源与耗时 | M18/A29/A30/A31 | 出网协议不含操作来源/延迟字段，无法本地消除 |
| R8 | RPG 探索战斗伤害/HP/移速 | M19–M22、M24、B08–B10、B12 | 全量检索 `Server/ReqPacket_Chapter10RPG*` 仅存档同步（`player.mp/items/currency/...`），无战斗结果/HP/移速行；伤害/HP/移速仅本地表现 |
| R9 | RPG 物品补齐的来源链路与差值检测 | M23/B11 | 行内容已限界（count≤9999、enabled 0/1），但“突然拥有 maxStack 物品”的来源由服务端账本判定，本地无字段可证来源 |
| R10 | 未拥有皮肤的 `skinId` 请求校验 | M25/B13 | 当前构建类型缺失未生效；若生效后编队/皮肤请求带未拥有 skinId，服务端可按权益拒绝/记录 |
| R11 | 本地物品/狂气与服务端库存的后续消耗校验 | A27/A28 | 仅本地内存/缓存修改，未发现主动上报；消费/购买请求由服务端权威校验，可能导致请求失败或异常记录 |
| R12 | 全部净化后的服务端风控/统计判定 | 所有 | 服务端规则不可见；本工具只保证本地字段在正常带内并与战报同源，**不声明账号安全** |
| R13 | `ReqPacket_UpdateStoryDungeonMapNode/Units`、`ReqPacket_UpdateMirrorDungeon` 等其它同步包的单位/节点数值 | M04/M05/M07/M08/M09/M10/A10 等 | 未单独挂钩（与已覆盖单位列表同构）；若这些包在战斗后发送带修改后的 HP/SP，可能仍上报异常（见 15 号报告未验证项 U4） |

## 6. 未验证与风险

1. 未启动游戏：所有挂钩命中时机、别名/结构类解析结果、`ReqPacket_SubAccountLog..ctor` 三参 ABI、`RpgSaveInjector.SendAsync` 16 字节 struct 返回下 packet 位于 `args[2]` 的假设（实现只读该槽，避免探测其它槽造成野指针解引用）、`HookRegistry` 内联/冲突行为均未实机验证。
2. 未向真实服务器发送任何数据；`clearTurn=0`、`missionConditionContexts` 80001、`statistics` 同源等基于只读参考仓库 SeedOfMirror-server 的真机抓包口径（2026-11/12），与当前游戏版本可能漂移。
3. 战报门控仍是“本会话启用过任意修改项”后生效（`mods_touched` 不回落）；仅开安全项不开修改项时战报原样上传。实机若 `_isSaveLog` 为假则 `SendLog` 不构造包，净化钩子也不会被调用（无命中，不代表覆盖）。
4. 回执错误码（`class_not_found`/`method_not_found`/`field_not_found`/`instance_type`/`field_type`/`battle_log_json`/`battle_log_shape` 等）表示对应域未生效或部分字段失败；界面显示错误，不会把失败当作已覆盖。解析失败仍按原日志上传（不丢包）。
5. 新别名表与结构提示只对当前 12-24 构建做了只读核验（dump + interop `[ObfuscatedName]`）；游戏更新后 GA 不匹配时别名失效，仅带不变量锚点的类可经结构定位，歧义格式类会 fail-closed。
6. 所有净化/伪造默认关闭，开启需确认；合规与账号风险由使用者承担；本工具不做反封禁或账号安全保证。
