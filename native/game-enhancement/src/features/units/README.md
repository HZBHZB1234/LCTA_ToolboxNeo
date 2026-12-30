# 单位一次性动作

签名、字段和枚举行号来自 `run_20261224_110317/dump/dump.cs`。行为参照 `r4_final_1229/Assembly-CSharp` 旧树，以下未注明文件的旧树行号均指 `BattleUnitModel.cs`。旧分支 `crates/game-enhancement/src/mods.rs` 说明动作意图和状态参数顺序。目标与数值范围采用当前共享库 `actions.rs`。指定的 `mods` 目录没有找到对应的 SinnerKit 或 LimiNexDebug 源码，护盾类型和速度处理依据旧树与当前签名选择。

## 目标和调用边界

七个实例用各自的 `ModId` 注册，核对 `Action::receipt_id()` 后执行。没有常驻挂点。配置和停止不持有资源，不重放或撤销动作。调用统一走 `Runtime::call` 的 Invoke 模式。对象仅在本次动作中使用，线程亲和性和对象寿命由绑定层管理。仅写本项回执，不用一次性列表快照更新会话的 `targets` 或选中项。

- `Roster` 检查静态 `Utils.UnityUtils.IsBattleScene() -> bool`（768517），读取现有 `BattleObjectManager` 继承的静态字段 `_instance`（21065、683695）。调用 `GetAliveList(bool includeAssistance, UNIT_FACTION faction) -> List<BattleUnitModel>`（21771），含助战。我方 PLAYER=0，敌方 ENEMY=1（582460–461）。旧树 `BattleObjectManager.cs` 13609–13615 先按阵营取列表。沿用 M08、M10 的零基索引和 128 个单位上限，空位不顺延。
- `Unit` 只代表通过检查的对象。按 A07 复核类型、`UnitModel.get_Faction() -> UNIT_FACTION`（658023）、`IsDead()`、`IsAliveOnBattleField()`、`IsRetreated()` 三个布尔值（650131–149）和正生命。单体已死或失效时拒绝。全队先复制句柄，再去重并逐人复核，跳过死亡、退场、失效和异阵营单位。列表已排除死亡单位时，越界只能报告当前列表长度。
- 以下单位方法属于 `BattleUnitModel`（647507），U、A、C 分别表示该类、`BattleActionModel`、`CoinModel`。时机默认取 `BATTLE_EVENT_TIMING.NONE=39`（581903）。不读取原生地址，不直接修改字段。

## 战斗动作

| 动作 | 方法和当前 dump 行号 | 行为依据与回读 |
|---|---|---|
| A17 回满 | `get_Hp()`、`get_MaxHp()`、`get_Mp()`、`GetMaxMp()` 返回 int（649873、649876、649888、650026），`HasMp() -> bool`（650023），`ChangeHp(int,DAMAGE_SOURCE_TYPE,BATTLE_EVENT_TIMING,U,A,C,BUFF_UNIQUE_KEYWORD,bool,bool,bool) -> int`（650011），`ChangeMp(int) -> int`（650110） | 旧树 27187–27192、28277–28283、29027–29052 及 M08、A12。生命参数为个人上限、NONE=10（582528）、时机、三个 null、None=2268（585888）、三个 false。理智传个人上限。无理智单位仅回满生命，超出上限时拒绝下调。已满只核对，回读相等才计数。 |
| A18 护盾 | `GetShield() -> int`（650263），`AddShield(int,bool,ABILITY_SOURCE_TYPE,BATTLE_EVENT_TIMING,SHIELD_MANAGABLE_TYPE,AbilityBase) -> void`（650230） | 旧树 25796–25797、30277–30281、30420–30445。采用普通防御的临时护盾，isVolatile=true，管理类型 DEFAULT=0（582415）。本次无关联技能，来源 NONE=0（582536），时机 NONE，连接 null。先检查原值和加法溢出，回读总量等于原值加 1 至 9999 的增量。 |
| A19 加速 | `GetOriginSpeedForCompare() -> int`（647927）、`GetIntegerOfOverwritedSpeed() -> int`（647921）、`IsSpeedFixed() -> bool`（647912）、`SetSpeed(int,bool,bool)`（647900）、`ChangeIntegerPartOfSpeed(int,bool)`（647903）均按当前签名调用，两个修改方法返回 void | 旧树 3449–3531、17059–17064。速度单位和下限均为 1000（647513、647516）。按比较速度加减整数点，最低 1，保留排序余数。普通速度用三参 SetSpeed，checkMinMax=false，保留 isFixed。若存在覆盖速度，用 ChangeIntegerPartOfSpeed 传完整值及 needCorrection=false。对应字段为 `_originSpeed`、`_overwritedSpeed`、`_isSpeedFixed`（647545–547）。回读比较速度的完整值。 |
| A20 解混乱 | `IsBreak()`、`IsForcelyBreak()`、`IsNextTurnBreak()` 返回 bool（650326–332），`RecoverBreakStateOnly(BATTLE_EVENT_TIMING)`、`RecoverAllBreakSections()` 返回 void（650374、650368） | 旧树 30914–30929、31092–31124，`CharacterState.cs` 1954–1983、2537–2599。清混乱标记并按原始区段重建。回读标记，比较 `GetOriginBreakSections()` 与 `GetBreakSections()` 两个 List<BreakSection> 的长度（650362、650359），逐段核对 `BreakSection.get_IsActive() -> bool`（644168），最多 128 段。不清除其他状态。 |
| A21 击杀 | `InstantDeath(DAMAGE_SOURCE_TYPE,BATTLE_EVENT_TIMING,U,A) -> void`（650200） | 旧树 29951–29983、A07。传 FORCED=9（582526）、NONE、null、null，让游戏处理不死检查、生命变化与 Die。回读已死或生命归零，仍存活则报告冲突。不使用忽略不死的变体。 |

## 状态动作

名称使用 `BUFF_UNIQUE_KEYWORD`（583624–585888）的精确枚举名，如 Agility=1、Combustion=38。按旧分支的 ASCII 标识符约定，限制为 128 字节，当前枚举最长 44 字节。区分大小写，拒绝数字开头、空白、NUL、组合名和 None。使用 `System.Enum.IsDefined(Type,object)` 与 `Parse(Type,string)`（1358603、1358566）核实已定义成员，避免数字或未知名称落入默认状态。

### A24 添加

`TryAddBuff_NonGiver(BUFF_UNIQUE_KEYWORD,int stack,int turn,int activeRound,ABILITY_SOURCE_TYPE,BATTLE_EVENT_TIMING,A,out BUFF_UNIQUE_KEYWORD,out int addedStack,out int addedTurn) -> bool`（648478）。旧树 8064–8075、8281–8310 由游戏检查允许条件、处理替换并返回实际增量。按顺序原样传层数、回合数（各 0 至 999）及生效轮（0 至 99，0 为当前轮），无施加者、来源 NONE、时机 NONE、行动 null。拒绝时返回失败并说明可能免疫或到达上限。成功记录实际关键词、实际增加的层数和回合数。生效轮字段是请求值，接口没有返回最终生效轮。

旧分支 `features/access.rs::invoke_byref` 需要原生出参指针。当前 Runtime 没有 byref 参数类型，因此构造托管 object[10]，交给 `MethodBase.Invoke` 填回末三项。数组前六项为装箱的枚举和整数，第七项为 null。使用 `Array.CreateInstance(Type,int)`、`SetValue(object,int)`（1352657、1352639）和 `Convert.ChangeType(object,Type)`、`ToBoolean(object)`、`ToInt32(object)`（1256534、1256567、1256871），不假设装箱内存布局。

### A25 移除

只处理所选单位。读取 `U._buffDetail` 和 `BuffDetail._grantedBuffList`（647555、25385），过滤 `BuffModel.IsDestroyed() -> bool`（61631），最多检查 1024 项。旧树 9566–9572 的 GetBuffAll 包含已销毁历史，不能直接用来计数。按仍持有的模型计数，包含待生效状态，不区分正负或中性。

- 仅长度为零的名称才调用 `U.ClearBuff(BATTLE_EVENT_TIMING) -> void`（648781）。空白名称会被拒绝。
- 指定名称仅匹配 `BuffModel.GetMainKeyword() -> BUFF_UNIQUE_KEYWORD`（61471）。按旧树 `BuffDetail.cs` 56–92、8438–8456 和 `BuffModel.cs` 3567–3601，对快照中的匹配项调用 `BuffModel.Destroy(U,BATTLE_EVENT_TIMING) -> void`（61694），再调用 `BuffDetail.CheckBuffsDestroyed() -> void`（25790）清理。保留销毁回调，避免旧树 10820–10843 的 DestroyBuff 只扣层数。若事件已销毁后续项则跳过。
- 重新读取列表，按操作前后消失的匹配对象数记录 hits 和 value。无匹配时成功返回 0，仍有匹配项时报冲突。中途失败尽量回读已生效的数量。

## 绑定、回执和验证

`managed.rs` 通过 `System.Type.GetType(string)`、`GetMethod(string)` 与 `System.Reflection.MethodBase.Invoke(object,object[])`（1279735、1279572、1427895）调用固定名称的公共方法。列表成员优先直接绑定，仅当泛型解析返回 `abi_unsupported` 时改用托管元数据读取同一成员。私有列表字段按已有树苗模块使用 `RuntimeType.GetField`、`RuntimeFieldInfo.GetValue`（1359242、1430486），BindingFlags 为 Instance 4 加 NonPublic 32（1427255、1427258）。找不到成员或签名不唯一时保留错误，不改用实例 ID 推算索引。

每次重置自身回执。A17 的 hits 和 value 为核对成功的单位数，部分失败保留成功数和首个错误索引。A18、A19、A20、A21 的 value 依次为护盾总量、整数速度、恢复区段数、死亡单位数。A24 拒绝时 value 为 false，成功时为结果对象。A25 记录移除数。批量或多步操作可能已部分生效，不自动重试。

`Features::run` 填写稳定错误码。错路由为 `unsupported`，越界或无效名称为 `invalid_argument`，不在战斗、无有效对象或游戏拒绝为 `feature_failed`，回读不符或运算溢出为 `state_conflict`，集合超限为 `state_limit`。保留 `runtime_unavailable`、`class_not_found`、`method_not_found`、`field_not_found`、`abi_unsupported`、`instance_type`、`field_type`、`invoke_failed` 等绑定错误。

离线测试使用模拟 Runtime。实机还需验证反射元数据是否保留、托管出参装箱、列表句柄身份、助战排序、个人上限和护盾重置时机、覆盖速度刷新、强制混乱、剧情不死与状态免疫及销毁回调。
