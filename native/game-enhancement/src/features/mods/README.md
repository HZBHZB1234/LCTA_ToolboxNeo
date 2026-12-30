# 时间与战斗修改

签名和枚举以 `run_20261224_110317/dump/dump.cs` 为准，下表数字是该文件行号。运行时通过 `Runtime` 按名称、签名或唯一参数个数定位，类名别名与结构匹配交由绑定层处理。实例方法的槽 0 为 `this`，下表从槽 1 起按顺序列出其余参数。静态方法从槽 0 起。托管对象只作为 `Object` 交给绑定层校验，代码不解引用地址。

## M02 全局变速

| 方法 | 槽位与返回值 | 行号 |
|---|---|---|
| `UnityEngine.Canvas.SendPreWillRenderCanvases` | 静态无参，返回 void，After 处理时间账本 | 2471854 |
| `UnityEngine.Time.get_timeScale` | 静态无参，返回 float | 1787473 |
| `UnityEngine.Time.set_timeScale` | 静态槽 0 为 float，返回 void | 1787476 |

共享配置接受 50 到 2000，实际倍率为 `min(value, 1000) / 100`，回执显示限幅后的百分比。只修改全局游戏时间，可能影响演出与计时。参考旧分支 `features/mods.rs::apply_time` 的所有权核对和 `function_speed.py` 的倍率约定。M24 独立。

`timeScale` 是 Unity 属性，元数据没有供 `ctx.write` 使用的字段。与 E08 一样，属性由游戏线程上的专用账本管理。只接受 1× 原值。每轮先对照上次写入值，写后立即回读。停用、暂停或停止时，仅在仍拥有该值时恢复并验证 1×。初始非 1× 或外部接管会显示 `time_conflict` 并停止覆盖，重新启用才重新尝试。若还有未恢复的写入，控制线程最多等 450 ms 让渲染回调处理，超时返回 `restore_incomplete` 并保留账本供重试。回调只尝试取锁，且不申请钩子独占权。

## M04、M05、M06、M07 生命结算

`BattleUnitModel` 定义在 647507。以下用 U 表示 `BattleUnitModel`，A 表示 `BattleActionModel`，C 表示 `CoinModel`。所有单位先过 `is_instance`，再读 `UnitModel.get_Faction() -> UNIT_FACTION`（658023、582456–582462）。0 为我方，1 为敌方，其他值不参与方向判断。

| 实例方法 | 槽 1 起的类型与顺序 | 返回值 | 行号 |
|---|---|---|---|
| `ChangeHp` | 1 int 目标生命，2 DAMAGE_SOURCE_TYPE，3 BATTLE_EVENT_TIMING，4 U 攻击者，5 A 行动，6 C 硬币，7 BUFF_UNIQUE_KEYWORD，8–10 bool 依次为 deactivePassedBreakSection、ignorePassedBreakSection、ignoreOnChangeHpAbility | int | 650011 |
| `Die` | 1 U 击杀者，2 A，3 C，4 DAMAGE_SOURCE_TYPE，5 BUFF_UNIQUE_KEYWORD，6 BATTLE_EVENT_TIMING | void | 649666 |
| `InstantDeath`、`InstantDeathIgnoreImmortal` | 1 DAMAGE_SOURCE_TYPE，2 BATTLE_EVENT_TIMING，3 U，4 A | void | 650200、650206 |
| `get_Hp`、`get_MaxHp` | 无参 | int | 649873、649876 |

- M04、M05、M07 共享一次 `ChangeHp` 安装。最先启用的模块持有入口，最后一个关闭时释放。M07 单独管理 `Die`。配置一次发布整组规则，各项单独计数。M06 的 Auto 和 Health 都按生命结算。Armor 在发布新规则前拒绝，返回 `damage_layer_unsupported`，不写护甲。
- 旧树 `BattleUnitModel.cs` 24246–24275、28277–28283 及旧分支 `rewrite_change_hp` 表明槽 1 是目标值。Before 只改槽 1，保留原方法及其返回值，不调用自身。仅在原生命为正且目标更低时计算。按旧分支 `scale_damage` 用 64 位整数计算损失乘百分比，四舍五入后把目标限制到 0 至当前生命。
- M04 只处理我方攻击敌方，M05 只处理敌方攻击我方。来源枚举见 582513–582528。仅接受 COMBAT 或 SKILL 且关键词为 None 的攻击。必须有攻击者，行动非空时还要求 `BattleActionModel._model`（645550）等于攻击者。排除同阵营、来源缺失、带关键词、被动、持续伤害以及行动归属相反的反伤。若某种反伤完全沿用普通攻击参数，该入口无法进一步区分。
- M05 先算，M07 最后将我方致命结果保到 1 HP，并在 Before 短路普通我方 `Die`。M07 保留非致命伤害。旧分支 `plan_damage` 会取消所有我方掉血，旧 `Role::Die` 也未区分脚本置死。这里按保底要求仅保护 COMBAT、BUFF、PASSIVE、SKILL、EGO_GIFT、SYNERGY。放行 EVENT、STAGE、SYSTEM、SYSTEM_ABILITY、FORCED、NONE 和未知来源。旧树 29951–30023 显示两类即死也会调用普通改血和死亡方法，因此用 Before/After 按线程及单位记录嵌套范围，范围内该单位不改血也不拦死。
- 旧分支的敌方剩余生命覆盖 M13、致死 M14 在 M04 前处理。本模块没有实现这两项，后续应接入同一入口，保留我方 M07 与敌方分支隔离。

## M09、M11、M12 理智与加值

| 实例方法 | 槽 1 起的参数 | 返回值 | 行号 |
|---|---|---|---|
| `ChangeMp` | 1 int newMp | int | 650110 |
| `get_Mp`、`GetMaxMp`、`GetMinMp` | 无参 | int | 649888、650026、650029 |
| `GetParryingResultAdder` | 1 A，2 int actorResult，3 A，4 int oppoResult，5 int parryingCount | int | 649060 |
| `GetExpectedParryingResultAdder` | 同上前四槽 | int | 649063 |
| `GetCoinScaleAdder` | 1 A，2 A，3 C | int | 649045 |
| `GetExpectedCoinScaleAdder` | 1 A，2 C，3 COIN_ROLL_TYPE，4 SinActionModel | int | 649048 |

M09 依据旧树 29027–29052、旧分支 `plan_sp` 比较目标与当前值。只把我方下降改为当前理智，负数区间的回复保留。After 回读一致才计数。直接走内部 `_changeStat` 的调用不经过该入口。M11、M12 依据 `Hooks.cs` 1301–1398 和旧分支 `rewrite_adders`，在 After 对我方原返回值叠加 −1000 至 1000，按 int 边界饱和。预览与实际方法使用同一选项。

## M08、M10 一次性动作

参考 `Trainer.cs` 1886–2051、`Registry.cs` 406–496 及旧树 `BattleObjectManager.cs` 13609–13615。通过 `Utils.UnityUtils.IsBattleScene() -> bool`（768517）检查场景。读取 `BattleObjectManager` 已有的继承静态字段 `SingletonBehavior<T>._instance`（21065、683695），调用 `GetAliveList(bool includeAssistance, UNIT_FACTION faction) -> List<BattleUnitModel>`（21771），参数为 true 和 PLAYER。列表上限 128，按原列表零基索引取目标。逐个复核阵营、`IsAliveOnBattleField()`、`IsRetreated()`（650131、650149）。无效对象、退场和非我方跳过，索引不顺延。

- M08 按旧树 `RecoverHp` 27187–27192 调用十参 `ChangeHp(maxHp, NONE, NONE, null, null, null, None, false, false, false)`。三个枚举值分别为 10、39、2268（582528、581903、585888）。回读 `get_Hp` 等于目标才成功。满血只校验，不复活、不下调超出上限的生命。
- M10 校验 −45 至 45、`HasMp()`（650023）和个体上下限，全队先检查再逐人执行。调用 `ChangeMp(value)` 一次，已达目标则只回读。仅允许本线程这次匹配单位和目标值的同步调用越过 M09，回读 `get_Mp` 必须等于目标。不会先试写增量。
- 两项均使用 `Runtime::call` 的 Invoke 模式，依赖绑定层处理线程亲和性及对象寿命。无常驻订阅，执行结果不在 stop 时撤销。回执记录成功、跳过、失败数和首个错误索引，M08 的 value 为成功数，M10 为验证后的理智。若调用中途失败，已成功的动作可能已生效。
- 越界返回 `invalid_argument`，空场景或无可操作目标返回 `feature_failed` 并附原因。回读不符返回 `state_conflict`。未就绪、缺类、缺方法、缺字段、类型或钩子错误沿用运行时错误码。
