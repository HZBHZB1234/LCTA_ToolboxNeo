# P3 实机修改落地报告

2026-12-30 · Neo 0.6.0 · `E:\desktop\work\LCTA_ToolboxNeo`

## 1. 范围与结论

按 `docs/game-enhancement/dispatch/p3-sub.md` 把“游戏增强”中修改类（02 矩阵 M01–M25 与 05 自实现 A/B 修改项）从离线索例落成**真实原生行为**：扩展 `HookRegistry`（多参数与浮点参数适配、入参改写、短路与返回值改写）、`MemberResolver`（含 `ByRef` / 私有方法校验）、`StateStore`（有界写入与恢复账本）与 `EventBus`，在 `native/game-enhancement/src/features/mods.rs` 中绑定真实游戏成员，经桌面端既有控制文件/状态文件链路生效，并在真实会话页面新增“修改”面板。

**没有启动游戏，没有挂接真实游戏进程；所有真实修改均未经过游戏内验收。** 下文“真实”表示已实现真实 API 调用/回调路径并有离线合成测试，不等于已实机验证。默认全部关闭；关闭时按恢复账本/所有权还原。

范围外或仅记录：X 类（X01/X02/X03/X05）未实现；A13/A35 保持未实现；P2 遗留 E07 仍不可用，E10/E11 维持 P2 的“部分实现”，本轮未扩展。B25（RPG 存档导出）未找到可用存档接口证据，保持未实现；B26（Steam 重启）不自行拉起游戏，保持未实现。

## 2. 协议、安全与开关

- `crates/game-enhancement/src/mods.rs`：新增 `Mods`（camelCase、拒绝未知字段、全字段边界校验，Copy 值类型）与一次性 `Action`（固定 48 字节 ASCII 名称，按 `id` 去重）。`Options.mods` 缺省即全关；`Options::valid()` 校验范围；`Change::allowed()` 要求修改项变化且非恢复默认时 `confirmed=true`。离线演练拒绝任何非默认 `mods`（“离线演练不接受实机参数”）。
- 原生：每个修改项独立订阅；单个分组 `bind_role` 失败只影响该组并记录固定错误码（`abi_unsupported`、`class_not_found`、`method_not_found`、`field_not_found` 等），不静默成功。未知签名（浮点返回值、结构体、`ByRef` 返回值）在安装前被 `abi_ok` 拒绝并写回执。
- 会话中每次应用整组提交；修改项默认关闭；顶部“全部停用”/“恢复默认”/急停会卸载订阅并触发恢复（时间倍率按所有权还原；`SetDante` 的 `ObscuredInt` 三段、`SetItem`/`SetLunacy` 的 `Item._num` 写入恢复账本）。
- 页面：“修改”分区仅真实会话显示，分类标签（时间/战斗/单位/敌方/资源/探索/控制/回执），每项独立开关或数值，变更前后差异确认框、每项风险文字、回执页（命中数、值、错误码、`feedback.mods` 读回、最近动作）。`A32` 防误触锁定仅锁面板修改区。热键：`Ctrl+S` 切换 1×/2×（开启需确认）、`Ctrl+Shift+S` 聚焦倍率输入、`Ctrl+Alt+Backspace` 急停；仅面板聚焦且未打开对话框时响应。`A33` 复用既有偏好保存。`B21` 会话核对、`B24` 版本/协议表计数显示在本地工具区。

## 3. 逐项进度与影响面

状态：**真实**（已接入真实回调/动作，未实机验证）/ **部分**（主路径已接入，存在未覆盖分支）/ **未实现**。  
“可能影响的上报/持久化字段”均为**推测且未核实**：本轮不采集、不修改任何网络报文，也不提供隐藏字段清单；仅供 P4/P7 出网脱敏对照排查。实际影响可能为零（例如仅本地内存、未被上报）。

| 编号 / 合并来源 | 行为 | 状态 | 原生实现与入口 | 可能影响的游戏状态 | 可能影响的上报/持久化字段（推测，未核实） | 未验证与限制 |
|---|---|---|---|---|---|---|
| M01 剧情自动跳过 | 进入 Story 场景后自动发送 ESC / Enter | 真实 | Hook `GlobalGameManager.SetFrameRateOnSceneLoaded`，读 `sceneState==3`，后台线程 `SendInput` ESC→320ms→Enter（2 秒节流） | 剧情进度、对白、分支选择 | 剧情进度、观看/跳过记录、任务进度 | 按键只发往当前前台窗口；场景切换时机、分支是否跳过未实测；输入统计未处理 |
| M02 / A08 全局变速 | Unity 全局时间倍率 0.5×–10× | 真实 | `UnityEngine.Time.get/set_timeScale`，记录原值与写入值，冲突时 `time_conflict`，回读失败 `time_readback`/`restore_incomplete` | 演出、冷却、判定、探索计时、帧时序 | 游戏时长、任务/关卡用时、战斗回合时长、探索计时 | 全局时间可能影响服务器时间校验；仅按所有权还原；100（1×）按关闭处理 |
| M03 麻痹胜率修正 | 预测计算加固定增量 | 真实 | 实例 Hook `BattleActionModel.GetExpectedCalculation` / `GetParryingCalculation`（`out int adder` 为 ByRef 参数但返回 I4），返回后加 -20..20 | 选招提示、拼点预测 | 战斗决策、伤害预测 | 仅影响预测计算，是否同步影响实际结算未验证；修正公式沿用旧参考实现 |
| M04 / A03 己方伤害倍率 | 我方对敌扣血按 1%–100000% 缩放 | 真实 | Hook `BattleUnitModel.ChangeHp`，对 `faction==1` 改写入参 `newHp = hp - scaled(damage)` | 敌方生命、死亡、阶段阈值 | 伤害统计、击杀数、通关用时、战斗结果 | 只处理 `ChangeHp` 入参正值扣血；不覆盖 `InstantDeath`/直接写字段/护盾外伤害 |
| M05 / A04 己方承伤倍率 | 敌方对我方扣血按 0%–100000% 缩放 | 真实 | 同上 `ChangeHp`，对 `faction==0` 缩放；受 M07 优先 | 我方生命、受击触发、失败判定 | 承伤统计、存活/失败、治疗需求 | 不覆盖友伤/反伤特殊路径（均可能走不同方法） |
| M06 / B01 伤害结算层 | 选择生命结算层或护甲层 | 部分 | 生命结算层(0/1)复用 M04/M05；`damageLayer==2` 明确回执 `damage_layer_unsupported` | 同 M04/M05 | 同 M04/M05 | 护甲前/技能专用层未实现，不静默模拟 |
| M07 / A05 我方生命保护 | 我方扣血归零被拦截；`Die` 前置短路 | 部分 | Hook `ChangeHp`（我方 newHp 钳回当前值）与 `Die`（`before` 返回短路）双通道 | 我方生命、退场、阶段推进 | 存活/失败、退场记录、任务结果 | 脚本直接置死、`InstantDeath` 或其他死亡入口未覆盖 |
| M08 己方全体回血 | 在场我方补满生命 | 真实 | 动作 `HealAll`：`live_units(faction=0)` 逐个 `ChangeHp(maxHp)` 并回读确认 | 我方生命 | 治疗后生命、关卡结果 | 需处于战斗且有存活我方；治疗回调/溢出护盾未验证 |
| M09 / B02 SP 消耗保护 | 阻止理智下降但允许回复 | 真实 | Hook `ChangeHp` 同组的 `ChangeMp`，`newMp<mp` 时改写为原值 | 理智轨迹、恐慌触发 | 理智变化、恐慌/混乱记录 | 不阻止特殊上限/清零路径 |
| M10 / B03 指定理智 | 一次设置选中/全体/指定实例 SP | 真实 | 动作 `SetSp`：`ChangeMp(value)`（受 M09/A12 钩子叠加影响） | 理智、行动可用性 | 理智值、技能使用记录 | 目标 -45..45；特殊单位上限由游戏方法自行裁剪 |
| M11 / B04 拼点加值 | 我方拼点/预测加固定值 | 真实 | Hook `GetParryingResultAdder`、`GetExpectedParryingResultAdder`，仅 `faction==0` 返回后加 -1000..1000 | 拼点胜负、后续行动 | 拼点统计、战斗结果 | 只对“我方单位”方法命中的调用生效；技能自带修正未核实 |
| M12 / B05 硬币威力 | 我方硬币威力加值 | 真实 | Hook `GetCoinScaleAdder`、`GetExpectedCoinScaleAdder`，仅 `faction==0` 加值 | 硬币数值、拼点与伤害 | 硬币/伤害统计、战斗结果 | 特殊硬币、E.G.O 饰品叠加顺序未验证 |
| M13 敌方单次削血 | 下一次命中指定敌人时设剩余 HP | 真实 | 动作 `EnemyHp` 设置 `pending_kill`；`ChangeHp` 钩子匹配首个敌方命中，改写 `newHp=clamp(remain,0,hp-1)` | 敌方生命、阶段、击杀 | 击杀数、伤害、阶段进度 | 只消费一次；未命中或目标 0 时挂起；不覆盖非 `ChangeHp` 伤害 |
| M14 / A06 后续伤害必杀 | 我方造成伤害时把敌方生命清零 | 真实 | `ChangeHp` 钩子对敌方 `newHp=0`；与 M13 冲突时 M13 优先 | 敌方生命/死亡、波次 | 击杀数、战斗节奏、结算 | 首领锁血/阶段保护可能阻止实际死亡（由游戏逻辑决定） |
| M15 / B06 敌方登场即死 | 敌方 `OnAddUnit` 后立即触发 `InstantDeath` | 真实 | Hook `BattleUnitModel.OnAddUnit`，`after` 中对该敌方调用 `InstantDeath(FORCED=9, NONE=39, null, null)` | 登场单位、波次、增援 | 波次进度、击杀、通关时间 | 登场回调时序与增援队列未实测；可能提前结束阶段 |
| M16 / B07 光之树苗不消耗 | 剩余次数保持 ≥2，`CanUseAbility` 返回真 | 部分 | Hook `DanteAbilityManager.GetRemainedCount`（返回 2）与 `DanteAbilityModel.CanUseAbility`（返回 1） | 能力使用次数、冷却状态 | 树苗/能力使用记录、进度 | 已消耗列表/后续扣除逻辑未清理，仍可能被原逻辑限制 |
| M17 指定树苗次数 | 写入剩余次数 0–99 | 真实 | 动作 `SetDante`：通过 `StateStore` 读取 `_sRemainedCount` 的 key，写入 hidden/fake/inited 三段（`RestoreOnStop`） | 能力资源数 | 资源数、进度一致性 | 需先捕获 `DanteAbilityManager` 实例；仅改 Obscured 结构，未同步 UI 缓存 |
| M18 胜率自动战斗 | 回合开始自动选择并提交 | 部分 | Hook `SinManager.OnRoundStart_Before` 触发轮次，`UpdateOperationUIAfterOneFrame` 后调用 `AutoSelectByWinRate` + `StageController.CompleteCommand`（当前导出无 `BeginBattle`） | 选招、行动顺序、回合推进 | 操作来源、回合耗时、战斗结果 | 没有 `BeginBattle` 的真实导出证据，属近似链；可能不推进完整自动战斗 |
| M19 / B09 RPG 全队恢复 | 全部 RPG 角色回满 | 真实 | 动作 `RpgRestore`：`RpgPlayerManager.GetRuntimeData` 逐角色 `RestoreToFull` | 探索队伍生命 | 探索生命、补给消耗 | 需 RPG 管理器存活；探索外调用失败 |
| M20 / B08 RPG 指定生命 | 设置全部 RPG 角色当前与上限生命 | 真实 | 动作 `RpgSetHp`：`SetMaxHpDirect` + `SetCurrentHpDirect`（1–99999999） | 探索生命上限与现值 | 探索进度、战斗难度 | 跨层/存档持久化未验证 |
| M21 RPG 攻击加成 | 探索攻击结算追加固定值 | 真实 | Hook 静态 `RpgFieldAttackExecutor.ResolveTargetAttackPower` 返回后 `+value`；失败时回退 Hook `RpgArtifactEffectManager.GetAdditionalAttackPowerAdd` | 探索伤害、击杀 | 探索战斗结果 | 两个入口择一；是否所有攻击路径经该静态方法未实测 |
| M22 / B10 RPG 攻击覆盖 | 覆盖探索攻击结算返回值 | 真实 | 同一静态 Hook 返回后直接设为指定值，再叠加 M21 | 探索伤害、战斗难度 | 探索战斗结果 | 仅返回值覆盖，不写共享攻击定义；饰品/技能二次修正顺序未核实 |
| M23 / B11 RPG 饰品补齐 | 已持有物品栈补到上限 | 部分 | 动作 `RpgFill`：`RpgInventoryManager.GetItems` → 读 `RpgItemData.maxStack` → `RpgItemStack.set_Count` | 探索物品数量 | 探索物品/奖励记录 | 仅补已拥有堆叠，不新增未持有物品；与存档一致性未验证 |
| M24 / B12 RPG 探索移速 | 调试移速倍率 10%–2000% | 真实 | `RpgPlayerManager.SetDebugSpeedMultiplier(pct/100)`；关闭时对同一管理器恢复 100% | 探索移动、事件触发、碰撞 | 探索耗时、移动统计 | 换层/重建后需重新应用；移动碰撞未验证 |
| M25 / B13 全部皮肤解锁 | 让 `HasUISkin` 返回真 | 部分 | Hook `UserUISkinData.HasUISkin(self,int)` 返回 1 | 外观/皮肤显示 | 外观选择记录、权益一致性 | 当前 r4_final_1229 导出未找到 `UserUISkinData`，实际会明确回执 `class_not_found`；需按实际版本重新核对类型 |
| A07 当场清敌 | 对每个存活敌人调用 `Die` | 真实 | 动作 `ClearEnemies`：`GetModelList(ENEMY)` 中 HP>0 逐个 `Die(null,null,null,FORCED,NONE,ON_DIE)` | 在场敌人、波次 | 在场单位、击杀、结算 | 不代表通关；死亡流程中断未验证 |
| A10 单位生命调整 | 按上限 1%–100% 设当前生命 | 真实 | 动作 `UnitHp`：`ChangeHp(maxHp*value/100)` | 生命比例、低血阈值 | 生命/存活统计 | 可能触发低血被动；不处理已死亡单位 |
| A11 硬币正反面控制 | 强制本回合硬币结果 | 真实 | Float Hook `CoinModel.RollOnEvent` / `RollOnBattle`，`after` 按实例大小校验后写 `_result` 字段（导出偏移 0x34）为 HEAD/TAIL，并把 bool 返回值改写为 true/false | 硬币结果、拼点与伤害 | 硬币统计、战斗结果 | 作用于**所有**硬币（含敌方），无法只限己方；与真实随机规则交互未验证 |
| A12 理智锁满 | 每次理智变化后恢复上限 | 真实 | Hook `ChangeMp`：不一致时改写为 `GetMaxMp` 并回执 `A12` | 理智恒为上限、恐慌免疫 | 理智记录、恐慌条件、战斗结果 | 覆盖 M09；特殊单位上限由 `GetMaxMp` 决定 |
| A14 倍率组合预设 | 1/1、5/0、50/0、999/0 组合 | 部分 | 由 M04+M05（+M07 保护）组合达成；前端未提供一键预设按钮 | 双方伤害、存活、回合 | 伤害/存活/关卡结果 | 仅组合等价，无独立入口；数值边界按 M04/M05 校验 |
| A17 单体/全体回满 | 目标回满生命与理智 | 真实 | 动作 `FullRestore`：目标可选 0 选中 / -1 我方 / -2 全体（含敌） / >0 实例；`ChangeHp(maxHp)`+`ChangeMp(maxMp)` | 生命、理智、存活 | 治疗/资源、关卡结果 | “全体”包含敌方且可能改变战斗平衡；死亡单位不复活 |
| A18 护盾 | 给目标增加护盾 | 真实 | 动作 `AddShield`：`AddShield(value, false, UNIT=9, NONE=39, SHIELD_DEFAULT=0)` | 护盾吸收、受伤 | 护盾/承伤统计 | 满盾/上限与持续时间由游戏裁剪 |
| A19 单位加速 | 按原始速度加值并 `SetSpeed` | 真实 | 动作 `AddSpeed`：`GetIntegerOfOriginSpeed` + delta → `SetSpeed` | 速度、行动顺序 | 速度/行动条、回合顺序 | 行动条即时重排未验证 |
| A20 解除混乱 | 恢复全部混乱区段 | 真实 | 动作 `CureStagger`：`RecoverAllBreakSections()` | 混乱/眩晕状态 | 状态记录、行动资格 | 只清区段，不改混乱阈值 |
| A21 单体击杀 | 对目标触发死亡流程 | 真实 | 动作 `KillTarget`：目标 HP>0 时调用 `Die(...)` | 目标死亡、阶段 | 击杀、结算、任务进度 | 关键单位脚本/锁血未验证 |
| A24 添加状态 | 按枚举名添加状态 | 真实 | 动作 `AddBuff`：`TryAddBuff_Giver`（13 参含 3 个 out，ByRef 调用） | 状态层数/回合、衍生效果 | 状态与战斗统计 | 枚举名（ASCII ≤48）须存在；`addedStack` 等 out 未回读 |
| A25 清理状态 | 移除指定状态或全部状态 | 真实 | 动作 `RemoveBuff`（`LoseBuffAllStack`+`LoseBuffAllTurn`）/`ClearBuffs`（`GetActivatedBuffModels`） | 状态集合与衍生效果 | 状态记录、战斗结果 | 清空会同时移除增益；机制状态未验证 |
| A27 本地物品调整 | 修改本地物品缓存数量 | 真实 | 动作 `SetItem`：`UserDataManager._items._itemList._list` 找 `Item._id`，写 `_num`（`Manual` 恢复策略） | 本地库存显示 | 库存/奖励界面、若被上报则影响账户数据 | 仅本地内存，不同步服务器；重启/同步覆盖未知 |
| A28 本地狂气显示值 | 修改本地显示狂气（物品 3） | 真实 | 动作 `SetLunacy`：同 A27，ID 固定 3 | 本地狂气显示 | 资源显示、若被上报则影响账户数据 | 仅显示数值，不代表真实余额或可消费 |
| A29 自动提交与延迟 | 回合开始延迟后自动 `CompleteCommand` | 真实 | Hook `SinManager.OnRoundStart_Before` 记时，界面每帧回调检查延迟 0–5000ms（每轮一次） | 提交时机、操作顺序 | 操作来源/耗时、回合结果 | 依赖 UI 每帧回调存活；延迟计时精度未验证 |
| A30 自动指定目标 | 自动把我方空位目标指向首个存活敌人 | 真实 | 动作/M18 链中调用 `assign_targets`：遍历 `SinActionModel_Player` 写 `_CHECK_TARGET`（`Manual` 策略） | 目标选择 | 目标/行动结果 | 仅写第一个存活敌人的 InstanceID；部位/嘲讽未支持 |
| A31 手动提交 | 立即调用 `StageController.CompleteCommand` | 真实 | 动作 `Submit`：`StageController` 单例 `CompleteCommand()` | 当前指挥提交 | 操作次数/时间、回合结果 | 非战斗或阶段不允许时游戏侧可能忽略/抛错 |
| A32 防误触锁定 | 锁定修改区 UI 操作 | 真实（仅 UI） | 页面开关传给 `ModsPanel`，锁定后控件禁用；不拦截游戏键鼠 | 无（仅面板） | 无 | 仅 UI 防护，非安全边界 |
| A09 环境自检 | 复核内嵌组件摘要 | 真实（既有） | 沿用 P2 `preflight`（`state`/摘要校验） | 无（本地） | 无 | 仅检查嵌入/安装痕迹，不证明游戏内可用 |
| A33 偏好持久化 | 保存显示偏好草稿 | 真实（既有） | 沿用 P2 `save` 本地文件 | 无（本地配置） | 无 | 只保存显示项，不保存修改项 |
| A34 恢复默认/复位 | 一键关闭全部修改并还原 | 真实 | 面板“恢复默认”发送默认 `mods`；原生 `configure` 卸载订阅并按所有权恢复；`pause`/急停走 `features.stop` 与 `StateStore.restore_all` | 按各项 | 按各项 | 会话异常/冲突时回执 `restore_incomplete`/`time_conflict` 等，不得视为已恢复 |
| B17 热键提示与冲突 | 面板热键说明/焦点保护 | 真实（仅 UI） | 仅面板聚焦响应、模态优先、输入框忽略普通设速键；安全区列出当前热键 | 无 | 无 | 无系统级热键 |
| B18 全部停用 | 恢复默认并停用 | 真实（既有） | 沿用 P2 `pause`/`stop`，新增恢复触发 | 按各项 | 按各项 | 冲突时按错误码报告 |
| B19 真实许可 | 默认关闭的显式许可 | 真实（既有） | 沿用 P2 `real-consent.json` / `real_consent` | 无（本地） | 无 | 未修改 |
| B21 会话核对 | 显示会话号核对一致性 | 真实（仅 UI） | 本地工具区比对 `view.real.sessionId` 与 `session.sessionId` | 无 | 无 | 仅提示，不阻断 |
| B24 版本/协议表 | 显示版本、协议与数据表规模 | 真实（仅 UI） | 读取 `package.json`、`catalog.json`、`mods.json` | 无 | 无 | 仅显示 |
| B25 RPG 存档导出 | 导出/读取 RPG 存档 | 未实现 | 本地工具区注明无存档接口证据，不伪造入口 | 探索存档 | 存档数据 | 需 P4 补充真实存档接口证据后另立 |
| B26 Steam 重启 | 由面板重启游戏/Steam | 未实现 | 不自行拉起游戏，提示使用启动器 | 进程状态 | — | 遵守“不启动游戏”约束 |
| E07 | 战斗界面分组显隐 | 未实现（P2 遗留） | 不变 | — | — | 依赖 P2 阻塞项 |
| E10 / E11 | RPG 标注 / 小地图 | 部分（P2 遗留） | 不变 | — | — | 本轮未扩展 |

## 4. 变更文件

- 共享协议：`crates/game-enhancement/src/lib.rs`、`crates/game-enhancement/src/mods.rs`（新增）、`crates/game-enhancement/src/display.rs`、`crates/game-enhancement/data/mods.json`（新增）。
- 原生：`native/game-enhancement/src/hooks.rs`（多参/浮点 ABI、入参改写、短路/返回值改写）、`native/game-enhancement/src/features/access.rs`（`hook_method`、`static_reference`、`invoke_byref`）、`native/game-enhancement/src/features/mods.rs`（新增）、`native/game-enhancement/src/features/mod.rs`（接线、场景清空、ModStore）、`native/game-enhancement/src/win.rs`（`SendInput` 按键）、`native/game-enhancement/Cargo.toml`（windows-sys 键盘特性）、`native/game-enhancement/src/real.rs` / `lib.rs`（Options 新字段/所有权）。
- 桌面端：`src-tauri/src/game_enhancement/real.rs`（状态回执 `mods` 字段）、`src-tauri/src/game_enhancement/mod.rs`（离线拒绝 mods、校验调整）。
- 前端：`frontend/game-enhancement/bridge.ts`、`frontend/game-enhancement/mods.ts`（新增）、`frontend/game-enhancement/ModsPanel.vue`（新增）、`frontend/game-enhancement/GameEnhancementPage.vue`（面板接入、热键、A32 锁）、`frontend/game-enhancement/LocalTools.vue`（B21/B24/B25/B26/A09 展示）。
- 测试与配置：`native/game-enhancement/src/hooks.rs`（新增多参改写/浮点适配单测）、`native/game-enhancement/src/features/mods.rs`（决策/时间/ABI 单测）、`crates/game-enhancement/src/mods.rs`（校验/去重单测）、`tests/game-enhancement.spec.ts`（真实修改面板、热键、回执、动作清空测试）、`playwright.config.ts`（冷启动超时放宽到 90s）。
- 文档：本文件、`docs/game-enhancement/06-implementation.md`（第 7/8 节）。

## 5. 离线测试与验证

本轮所有验证都在离线环境完成，未启动游戏、未修改游戏目录或参考目录、未提交 Git。

- 原生单测覆盖：多参数调用/入参改写/短路/返回值改写（`extra_stack_arguments_argument_rewrite_and_return_override`、`float_argument_adapter_rewrites_and_restores`）；修改决策（`damage_plan_covers_m04_to_m14`、`sp_plan_covers_m09_and_a12`、`damage_scaling_rounds_and_clamps`、`time_target_and_restore_rules`、`story_scene_state_is_enum_and_only_story_triggers`、`abi_rejects_float_struct_and_byref_return`）。
- 共享库单测覆盖：Mods 边界与 `Options::valid()`、Action 校验/名称/去重（`mods::tests::*`）。
- 前端单测/端到端：新增“真实修改面板：分组、确认应用、动作回执与恢复默认”“真实修改热键变速确认与修改变更回读”；既有离线演练/预览/急停用例保持不变。
- 命令与结果（最终执行记录见下节“命令结果”）。

### 命令结果

最终验证在最后一次原生修复（A11 硬币返回值改写）之后重跑了原生构建与必跑命令；`./build.ps1 -Check` 的完整 79 项 UI 用例运行于该修复前一轮，前端自那之后未再改动。

- `./native/game-enhancement/build.ps1 -Check`：通过；`neo-game-enhancement` 19 个单测、`neo-game-native` 53 个单测全部通过，DLL SHA-256 `4C900CB1…494104`。
- `cargo test --workspace --release --locked --features lcta-neo/game-enhancement-embedded`：通过；workspace 各 crate 测试 `ok`（54/18/19/15/53/13 通过，部分需外部环境的用例标为 ignored），无失败。
- `npm run build`：通过（`vue-tsc --noEmit && vite build`，1629 modules）。
- `npm test`：通过；79 passed（含新增 2 个真实修改面板用例；前端自该轮后未改动）。
- `./build.ps1 -Check`：通过；含 npm build、原生构建与单测、workspace 测试、79 个 Playwright 用例、最终 EXE 构建。
- `./build.ps1`（修复后重建）：通过；最终 `release/LCTA_ToolboxNeo.exe` SHA-256 `4C891E7A9CF58C85E19FC2208441195335B33A34F02244358E765A40466AA678`。
- `./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe`：通过（`True True 0.6.0`，离线宿主冒烟）。

## 6. 未验证项与风险

1. 未在真实 `LimbusCompany.exe` 中加载：注入、初始化时序、成员解析、类型/方法签名、钩子冲突与内联、线程重入、场景销毁、恢复均只在假 API/合成成员/进程内测试函数上验证。任何 `class_not_found` / `method_not_found` / `field_not_found` / `abi_unsupported` / `*_not_ready` 回执都表示该项未生效。
2. 本机导出与实机版本可能不一致：`M25` 依赖的 `UserUISkinData` 在当前导出中未找到；`M18` 依赖的 `BattlePhaseManager.BeginBattle` 未在导出中出现，现用 `CompleteCommand` 近似；`A11` 的 `CoinModel._result` 偏移 0x34 来自导出，偏移变更时会错写或由字段解析拒绝。
3. 修改随时可能改变战斗结算、资源、探索进度与服务器校验/上报；`A27/A28` 只改本地缓存，不保证与服务器一致；`A11` 同时影响敌方硬币；`M02` 改变全局时间可能影响计时逻辑。
4. 恢复只保证按所有权/账本回写：游戏或其他插件改写同一值、对象销毁、线程竞争或异常退出时可能只得到 `restore_incomplete`/`time_conflict` 回执，不能视为完整回滚；`InstantDeath`/脚本强制死亡等路径不受 `M07` 保护。
5. `Options.mods` 仅在真实会话有效；离线演练拒绝非默认 mods。旧快照缺少 `mods` 时按全关处理，前端已做归一化。
6. 页面只在真实会话且可停用时显示修改面板；面板内“动作”为一次性触发，成功后会自动提交一次清空 `action` 的应用（保留回执与 `feedback.mods.note`）；若第二次应用被拒绝或面板关闭，快照中的 `action` 仍可能保留，但原生按 `id` 去重不会重复执行同一动作。
