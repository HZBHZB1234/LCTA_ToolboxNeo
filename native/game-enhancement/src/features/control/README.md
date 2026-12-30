# 敌方与资源控制

行号对应 `run_20261224_110317/dump/dump.cs`。行为参考同名旧树 C# 文件、Trainer 与旧分支 `features/mods.rs`。以本次 dump 的签名和枚举为准。除注明静态方法外，槽 0 都是实例，表内从槽 1 开始。U、A、C 分别表示 `BattleUnitModel`、`BattleActionModel`、`CoinModel`。

## M13、M14 生命结算

| 挂点或字段 | 槽位与语义 | 行号 |
|---|---|---|
| `ChangeStatIncludeMp.ChangeHp`、`ChangeStatPart.ChangeHp`、`ChangeStatPlayer.ChangeHp` | 1 int newHp，2 DAMAGE_SOURCE_TYPE，3 BATTLE_EVENT_TIMING，4 U 攻击者，5 A，6 C，7 BUFF_UNIQUE_KEYWORD，8、9 bool 破坏区间标志，返回 int | 643510、643534、643549 |
| `ActionForBattleUnitModel._targetModel`、`BattleActionModel._model` | 分别为受击单位和行动归属 | 643460、645550 |
| `UnitModel.get_Faction()`、`U.get_Hp()` | 无参，返回 UNIT_FACTION、int | 658023、649873 |

旧树 `BattleUnitModel.cs` 28277–28283 将目标生命交给 `_changeStat`。当前外层 650011 有十个参数，已由 M04、M05、M07 共用。此处在其下游三个具体实现的 Before 共用一组挂钩，只改槽 1。`ChangeStatExceptMp` 继承第一个实现（643442）。必须实机确认当前构建仍经过这些入口。M04 若将损失舍入到零，该次不算有效命中。仍有损失时，M13 或 M14 覆盖倍率结果。M07 仅处理我方受击。

按 `Trainer.cs` 2122–2150、`Hooks.cs` 1132–1151 和旧分支 `plan_damage`，M13 指定本次命中后的绝对生命，范围 0 至 999999，实际最多为当前生命减 1。按任务要求采用旧分支的 M13 优先级。只接受我方对存活敌方的减血，来源限 COMBAT、BUFF、PASSIVE、SKILL、EGO_GIFT、SYNERGY（582513–582528）。无攻击者、行动归属不符、治疗及脚本来源不消耗待命值。成功改参后仅消费一次，回执先显示待命值，再显示实际改写值。重新指定覆盖原值，暂停和停止清空。仅有一次性动作时，消费后入口空转到下一次配置或停止才卸载。

M14 把目标生命改成 0。参考 `Hooks.cs` 522–553，同一对象两次被改为 0 后再次存活则暂停对它的致死改写，等待其他有效目标。最多记 128 个对象，切场景或战斗事件重置。命中数表示改参成功，脚本锁血、复活和最终结算仍由游戏处理。

## M15、A07、A12 战斗单位

| 挂点或调用 | 槽位与返回值 | 行号 |
|---|---|---|
| `U.OnAddUnit` 及 `BattleUnitModel_Enemy`、`BattleUnitModel_Abnormality` 的重写 | 1 BATTLE_EVENT_TIMING，void | 647747、652365、650922 |
| `StageController.FixedUpdate` | 1 float fixedDeltaTime，void | 245734 |
| `BattleObjectManager.GetAliveList` | 1 bool true，2 UNIT_FACTION，返回 List<U> | 21771 |
| `get_NextBattleUnitInstanceID`、`GetModel` | 无参返回 int，或 1 int 实例 ID 返回 U | 21170、21513 |
| `U.get_InstanceID`、`IsAliveOnBattleField`、`IsDead`、`IsRetreated` | 无参，依次返回 int、bool、bool、bool | 647681、650131、650134、650149 |
| `U.InstantDeath` | 1 FORCED=9，2 NONE=39，3、4 为 null，void | 650200、582526、581903 |
| `U.HasMp`、`get_Mp`、`GetMaxMp`、`ChangeMp` | 前三者无参，返回 bool、int、int。最后一项槽 1 为 int 目标理智，返回 int | 650023、649888、650026、650110 |

- M15 参考 `Hooks.cs` 671–708、830、1915。After 只按敌方实例 ID 和对象标识排队。最多 64 项，保留最近 128 个已处理标识，战斗或场景事件重置。在至少 200 ms 后的战斗更新 After，每次取一项，先标记再通过当前管理器重新取对象，核对身份和在场状态后调用普通即死。不会在登场回调内调用即死，不强行跳过不死保护。
- A07 先检查静态 `Utils.UnityUtils.IsBattleScene()`（768517）。从 `BattleObjectManager._instance` 取得现有管理器，参照旧树 `BattleObjectManager.cs` 13609–13615 先完整复制敌方列表再逐个检查并调用即死。仅当泛型签名返回 `abi_unsupported`，才按旧树 363、7809、15275–15277，枚举 1 至下一 ID 之前的单位。两条路径上限均为 128。无效、已死、退场、重复和阵营不符的对象跳过。调用后核对死亡或零生命，部分失败保留成功数和首个错误。旧分支 `instant_death` 的枚举按当前 dump 更新。不处理后续波次或触发结算。
- A12 参考旧分支 `plan_sp`，与 M15 共用一次战斗更新挂钩。按实时时钟每 100 ms 至多扫描一次我方，包含助战。只为有理智且偏离个人上限的在场单位调用 `ChangeMp(max)`，回读相等才计数。游戏线程执行，不创建工作线程，不占用 M09 的入口。M10 可以先设置，到下一次扫描再补满。停用后停止补满，已发生的游戏理智变化保留。

## M16、M17 光之树苗

| 挂点或成员 | 槽位与返回值 | 行号 |
|---|---|---|
| `StageController._instance`、`get_DanteAbilityManager` | 继承的静态单例字段，无参实例 getter | 683659、245631 |
| `DanteAbilityManager.GetRemainedCount`、`CanUseAbility` | 1 bool isTotal 返回 int，无参返回 bool | 128342、128363 |
| `DanteAbilityModel.CanUseAbility` | 无参，bool | 128463 |
| `DanteAbilityManager.ActivateDanteAbility`、`GetDanteAbilities` | 1 SEPIRA，2 int id，void。后者无参返回模型列表 | 128369、128336 |
| 管理器和模型字段 | `_sRemainedCount`、`_sUsedList`、`_bUsedList`，模型的 `_sUsedCount`、`_bRemainCount`、`_bUsedCount` | 128323–325、128429–431 |

M16 采用 `Hooks.cs` 2306–2361 的固定 2 和真，覆盖两种可用性判断。参考 2416–2460、2544–2589 与旧树 `DanteAbilityManager.cs` 763–864、1346–1354，在发动前保留原始使用列表和计数，换入构造器生成的空列表，清零模型已用次数。最大 64 个模型。余额为零时用临时账本为本次调用提供 2 次。发动后只退回与预期单次增减一致的变化，比较交换恢复原始值类型，清理当次产生的列表并撤销临时余额。停用时恢复旧记录。保留游戏的技能效果和生命周期栈。模型或管理器若被外部接管则报告冲突。

泛型字段优先用 `runtime.field` 和 `ctx.write`。遇到 `abi_unsupported` 时，改用托管 `Type.GetType/GetMethod`、`RuntimeType.GetField`、`MethodBase.Invoke` 和 `FieldInfo` 访问同名成员（1279735、1279575、1359242、1427895、1430486、1427559）。此时没有字段槽，单独记录原始和最后写入的列表引用，回读并核对所有权后恢复。反射元数据被裁剪时可能不可用。

M17 采用 `Trainer.cs` 1383–1387 的次数语义。当前 `CodeStage.AntiCheat.ObscuredTypes.ObscuredInt`（2317448–2317470）依次为 int currentCryptoKey、hiddenValue、fakeValue（0、4、8），bool fakeValueActive、inited（12、13）。与相邻字段间距一致，按 16 字节校验。旧 `Hooks.cs` 2606–2634 的四整数写法与当前布局不符。核对字段名、值类型、长度后仅通过两个静态 `op_Implicit`（槽 0 是 int 或 ObscuredInt）转换，拒绝未知布局。写入 0 到 99 前先往返校验，使用宿主 `ctx.write` 保存首次完整原值，写后同时验证字节和数值。M16 显示值不参与回读。暂停或停止时按账本核对恢复，外部更改不覆盖。

## A11 硬币

旧分支 `coin_force` 的偏移 0x34 在当前 dump 76040 对应 `CoinModel._result`。按类和字段名解析，代码不依赖偏移。枚举 `COIN_RESULT` 在 583521–583528 定义 NONE=0、HEAD=1、TAIL=2。旧树 `CoinModel.cs` 501–537、541–654、702–816 表明事件、行动和拼点共用 `CoinModel.Roll`（76134，槽 1 float prob，槽 2 A，返回 bool）。返回值代表投掷成功，反面也保留成功。After 对成功投出的所有阵营硬币强制正面或反面。原随机过程仍执行，内部更早读取结果的能力、内联调用和后续其他写入可能影响效果。重投按最新一次重新记账。Off 卸载并恢复仍属于本模块的结果，游戏已重置的值保留。无法定位字段或方法时拒绝配置。

## 回执与离线验证

缺少运行时、类、字段、方法、结构或 ABI 时分别沿用 `runtime_unavailable`、`class_not_found`、`field_not_found`、`method_not_found`、`structural_unavailable`、`abi_unsupported` 等代码。参数越界为 `invalid_argument`，类型不符为 `field_type` 或 `instance_type`，无有效目标为 `feature_failed`，超限为 `state_limit`，调用失败为 `invoke_failed`，回读不符或外部接管为 `state_conflict`，未能恢复为 `restore_incomplete`。钩子失败使用绑定层的具体错误码。

离线测试使用模拟 Runtime 和测试进程内独占的 Win64 函数。实机还需核对方法是否被内联、枚举 ABI、对象寿命、列表反射路径、技能发动时序、战斗更新节奏、首领脚本与其他模块联用时的最终结算。
