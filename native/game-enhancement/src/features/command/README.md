# 指挥控制与界面皮肤

以下行号来自指定的 `run_20261224_110317/dump/dump.cs`。旧树指 `r4_final_1229/Assembly-CSharp`，只用来解释行为。所有定位都交给 Runtime，沿用精确名、构建别名和结构匹配。没有地址或固定字段偏移。实例从本次回调或现有单例取得，继承的静态字段是 `Singleton<T>._instance` 和 `SingletonBehavior<T>._instance`（683659、683695）。

## 指挥阶段及共享调度

| 当前构建成员 | 行号 | 用途 |
| --- | --- | --- |
| `StageController.get_Phase() -> STAGE_PHASE`、`IsAllowedPlayerAction(bool) -> bool` | 245575、246027、582373–375 | 只接受 WAIT_COMMAND（11）且玩家可操作，传 false 排除准备阶段 |
| `StageController._stageModel: StageModel`、`GetCurrentWaveIndex() -> int`、`GetCurrentRound() -> int` | 245497、245928、245931 | 与控制器实例一起标识一次指挥，避免跨波、跨回合或换关沿用倒计时 |
| `BattleUI.Operation.NewOperationController.LateUpdate() -> void` | 1143953 | M18、A29 共用一个 After 钩子，最后一项关闭时卸载。已有功能使用了 StageController.FixedUpdate |
| 同类的 `_isRunningCompleteEffect: bool`、`get_IsDrawing() -> bool`、`IsSelectedEmpty() -> bool` | 1143841、1143935、1144005 | 避开确认动画和拖动，拒绝空指挥。旧树 NewOperationController.cs 第 2012、2106 行及选择谓词 |
| `StageController.CompleteCommand() -> void` | 245824 | 自动和手动共用的提交入口。调用前复核指挥标识，调用后要求已离开 WAIT_COMMAND。旧树 StageController.cs 第 5097–5167 行同步进入 END_COMMAND |

**M18** 按 LimbusTrainer 的 AutoBattle.cs 第 87–116、134–167 行、Hooks.cs 第 2931–3017 行以及旧分支的 auto_round、auto_tick、submit_command 移植。Trainer.cs 第 58 行默认关闭。启用后以 `SinManager.OnRoundStart_Before() -> void`（212278）的 After 通知标记待选，在可操作的指挥阶段执行一次 `SinManager.AutoSelectByWinRate() -> void`（212456），确认选择非空再提交。中途启用等待下一次回合通知。已有选择时保留，只有另行启用 A29 才会自动提交已有选择。

如果找不到胜率方法，用 `NewOperationController.get_AutoSelectManager() -> NewOperationAutoSelectManager`（1143923）及 `BattleUI.Operation.NewOperationAutoSelectManager.SetWinRateToggle(bool) -> void`（1143197），传 true。旧树两入口都会调用 SelectByWinRate，故只走一条。旧树 SinManager.cs 第 3541、3729、3813 行显示游戏管理 IsAutoSelecting 的起止，不额外写该标记。当前导出确实列有 `BattlePhaseManager.BeginBattle() -> void`（22207），但旧树该类未见此入口，无法证明它完成指挥结算。采用旧分支的 CompleteCommand 近似链。它不模拟 UI 确认动画，也不处理编队、过场、奖励或自动开下一场。

**A29** 按任务卡对 SinnerKit/LimiNexDebug 的行为描述和旧分支 `native/game-enhancement/src/features/mods.rs`、`access.rs`、`crates/game-enhancement/src/mods.rs` 核对。指定的 mods 目录没有找到对应项目的 GameApi.cs、DebugPanel.cs 和 Hooks.cs。以首个可操作帧的单调时钟为起点，0–5000 毫秒，默认 300。到期后的首个可用帧按 M18 选择、A30 指定、提交的顺序执行。空指挥且未触发 M18 时等待玩家选择。没有 sleep、工作线程或桌面面板依赖。游戏停止更新时不执行，恢复后重新检查阶段。

相同配置保留倒计时。修改延迟时重新计时，关闭、停止或离开阶段时取消。订阅 SceneChanged、BattleEntered、BattleExited 让旧状态在下次访问时失效。配置按 M18 至 A31 的注册键顺序生效，反序停止。共享锁保护一次完整操作，回调只尝试加锁，递归或并发进入立即返回。安装与卸载都在锁外。自动选择或目标失败不按帧反复尝试，仍可用 A31 手动纠正。调用提交前占用本次指挥，结果不确定时也不重放。

**A31** 按旧分支 Submit 动作直接提交当前选择，不自动选技能或重定向。没有常驻钩子时也可通过 `BattleUI.BattleUIRoot.get_BattleBasicUIController() -> BattleUI.UIRoot.BattleBasicUIController`（1126892）、`get_NewOperationController() -> BattleUI.Operation.NewOperationController`（1138193）取得指挥控制器。提交占用与自动路径共享，待提交任务随之取消。控制线程的调用依赖绑定层履行线程亲和性约定。

## A30 目标

旧分支 assign_targets 的行为是选择列表中首个存活敌人，替我方槽位指定目标。实际导出中 `SinActionModel_Player._CHECK_TARGET` 是 ObscuredInt（654587），旧树构造器还以随机数初始化。这里采用游戏的主目标方法，避免把实例 ID 写进该字段。

1. 用 `BattleObjectManager.GetAliveList(bool, UNIT_FACTION) -> List<BattleUnitModel>`（21771）取含助战的有序列表。我方 PLAYER=0，敌方 ENEMY=1（582460–461）。核对 `UnitModel.get_Faction() -> UNIT_FACTION`（658023）及 `BattleUnitModel.IsAliveOnBattleField()/IsDead()/IsRetreated() -> bool`、`get_Hp() -> int`（650131、650134、650149、649873）。取首个存活敌人的 `GetFirstTargetSinAction() -> SinActionModel`（648242）。没有目标槽就跳过。
2. 遍历我方 `BattleUnitModel.GetSinActionList() -> List<SinActionModel>`（648230），每份列表和我方槽位总数均限 128。两个泛型列表入口用唯一参数数量解析。只处理 `SinActionModel_Player`（654584）。用 `SinActionModel.get_UnitModel() -> BattleUnitModel`、`get_CurrentBattleAction() -> BattleActionModel`、`BattleActionModel.get_Model() -> BattleUnitModel`（654078、654084、645608）核对归属并去重。没有选定行动的槽位不替玩家选技能。
3. 调用 `BattleActionModel.ChangeMainTargetSinAction(SinActionModel, BattleActionModel, bool) -> void`（645776），传目标槽、null、true。旧树 TargetDataDetail_Ally 不使用 oppositeAction。用 `GetMainTargetSinAction() -> SinActionModel`（645710）回读。失败且仍在同一次指挥时，按逆序恢复仍指向本次目标的行动，原主目标为空时用 `RemoveTargetData(false) -> void`（645692）。仅按主目标核验，游戏对副目标和拼点关系的处理需实测。
4. 自动路径遇到无敌人、无可用行动或改目标失败时不提交。A30 另在原生 CompleteCommand 的 Before 处理游戏内确认，始终放行玩家的原调用。自动和 A31 的嵌套钩子由共享锁排除。关闭即卸载，不保留跨回合槽位或改写持久字段。已被游戏消费的行动不回放。

## M25 来源对照

LimbusUiUnlock/Plugin.cs 只用 Dobby 替换了一个实例方法，没有 Harmony 补丁或按 ID 筛选。HookHasUISkin 计数，前 300 次写文件，所有调用直接返回 true。当前导出第 758298–758310 行明确存在空命名空间的 `UserUISkinData.HasUISkin(int uiSkinId) -> bool`。通过 Runtime 查找确切签名，ctx.install 在 Before 以布尔真短路，回执 hits 计数。宿主负责等待就绪、线程附着和卸载，不复刻启动等待、文件日志或加载 Dobby。不会写入持有列表。若实际绑定找不到类或方法，启用失败并回传不可用原因和 false，供控件禁用。前端不在本模块内。

## 回执与验证边界

缺少类、方法、字段分别返回 `class_not_found`、`method_not_found`、`field_not_found`。范围错误为 `invalid_argument`，无可操作阶段、空指挥、无目标或提交未推进为 `feature_failed`。重复提交、操作冲突或目标回读不符为 `state_conflict`，列表超限为 `state_limit`，恢复失败为 `restore_incomplete`。保留运行时的类型、歧义、ABI、调用和钩子错误码。自动功能按成功次数报告 hits，A29 的 value 为毫秒，A30 为本次涉及的行动数。

单测使用模拟 Runtime 和 Win64 测试进程自身的替身函数。实际绑定需验证继承单例、两种泛型列表、钩子入口可用性、线程调度、普通战与集中战的帧及阶段顺序、胜率选择是否同步可见、目标是否保留到结算、关闭与暂停恢复，以及界面皮肤刷新。
