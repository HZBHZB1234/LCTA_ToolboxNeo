# RPG 修改 M19 至 M24

下表行号取自 `run_20261224_110317/dump/dump.cs`。游戏类位于 `RPGSystem`。类、字段、签名和真实入口由 `Runtime` 解析，别名与结构匹配交给绑定层。功能只保留会话句柄，不解引用地址。托管调用使用 `CallMode::Invoke`，由绑定层保证线程亲和性和对象寿命。

| 功能 | 当前构建的入口与字段 | 行号 |
|---|---|---|
| 查找管理器 | `RpgSystemManager._current` 静态对象、`_rpgManagers: List<IRpgManager>`，按实例类型选择 | 977320、977314 |
| 全队 | `RpgPlayerManager._allProfiles: RpgPlayerProfileData[]`、`RpgPlayerProfileData.playerId: int`、`GetRuntimeData(int)`、`GetCurrentRuntimeData()`，两方法返回 `RpgPlayerRuntimeData` | 967012、971513 起、967351、967357 |
| M19、M20 | `RpgPlayerRuntimeData.get_CurrentHp() / get_MaxHp() → int`、`RestoreToFull() / SetCurrentHpDirect(int) / SetMaxHpDirect(int) → void` | 971618、971621、971651、971660、971666 |
| 刷新生命显示 | `RpgPlayerManager.GetVitals() → RpgPlayerVitalsAgent`、`RpgPlayerVitalsAgent.RaiseOnRestored() → void` | 967240、972561 |
| M21 主入口 | `static int RpgFieldAttackExecutor.ResolveTargetAttackPower(int, bool, in RpgFieldAttackContext)` | 948466、948109 |
| M21 备用入口 | `int RpgArtifactEffectManager.GetAdditionalAttackPowerAdd()` | 964789 |
| 静态数据 | `RpgStaticDataManager._instance`、`GetAllAny<TData>() → TData[]` | 941793、942103 |
| M22 | `RpgAttackTypeData.attackPower: int` 实例字段 | 934263 |
| M23 | `RpgInventoryManager._items: List<RpgItemStack>`、`RpgItemStack.Data: RpgItemData`、`itemId / maxStack: int`、`replaceGroupKey: string`、`inventoryEffects: List<RpgArtifactEffectData>` | 966220、962550、962308、962310、962315、962319 |
| M23 | `RpgInventoryManager.AddItem(RpgItemData, int, RpgItemAddReason) → int`、`GetItemCount(int) → int`、`RpgItemAddReason.Default = 0` | 966297、966321、962537 起 |
| M24 | `RpgPlayerManager.Process(float) → void`、`SetDebugSpeedMultiplier(float) → void`、`_debugSpeedMultiplier: float` | 967219、967519、967062 |

## 一次性动作

M19、M20 参考 `Rpg.cs` 的 GetRuntimeDatas、805–885 行和 `Trainer.cs` 的 1091–1093、1143–1147 行，范围与旧分支 `features/mods.rs` 的 rpg_runtime_data 一致。按非零档案 ID 取运行数据，跳过空档案和空返回值，按 ID 和对象去重。整队为空时才尝试当前角色。先校验全队的上限为正且当前生命在零与上限之间，逐人调用前再次确认数据未变。

- M19 逐人调用 RestoreToFull，回读当前值和上限均须等于该角色原上限。
- M20 对全队同时指定当前生命和上限，允许 1 至 99999999。目标低于当前生命时先降当前生命，其余情况先设上限。核对第一步后再调用第二个 setter，最后核对两值都等于目标。
- 回执 hits 为回读成功人数。至少一人成功才通知生命界面，通知失败单独写入消息。一次性动作出现部分失败时保留成功数与首个错误，已发生的游戏动作不会在停用时撤销。

M23 参考 `Rpg.cs` 的 CollectEffectItems、1210–1277、1289–1311 行。先快照背包，合并静态物品定义，按非零 itemId 去重且优先使用持有定义。已持有物品均参与，未持有物品仅补 inventoryEffects 非空的定义。跳过非正 maxStack。按 ID 用 GetItemCount 求差，只调用 AddItem 补齐差额，核对返回的新增数量和最终数量，保留游戏自身的堆叠、事件和数量上限逻辑。没有直接写堆叠字段。hits 包括原本已满且回读合格的种类，消息另列新增与跳过数。

旧树 `RpgInventoryManager.cs` 338 行起的 AddItem 会移除同一非空 replaceGroupKey 的其他物品。因此优先保留已持有成员，空组只补符合条件且 ID 最小的一种。若同组已有多种，预检报告冲突以免补量时删除物品。

## 常驻选项

M21 依据 `Rpg.cs` 395–446、522–560 行及旧分支 `features/mods.rs` 2450 行起的互斥挂点。优先选择主入口。Runtime 无 ByRef 类型，按唯一三参和 int 返回解析，再由 target 校验实际 ABI。保留原方法及所有参数，在 After 对任一分支的原返回值饱和加上 0 至 999999，零保持不变。主入口缺失、ABI 不受支持或安装失败时才尝试附加攻击入口，并在回执标明原因。两者不会同时加值，歧义、冲突或恢复未完直接报错。停用先将加值清零，再卸载。

M22 对应 `Rpg.cs` 1164–1186 行。每次配置枚举已加载的共享定义，按对象去重，用 `ctx.write` 记录每个字段的首次原值和最后写入值，回读验证 1 至 99999999 的覆盖值。所有共用定义的单位均受影响。已记录且值未变的定义不重写。若同时开 M21，游戏先读取覆盖后的定义，再沿原有逻辑结算和加值。部分写入失败、关闭、暂停或停止时用 `ctx.restore` 恢复。外部修改不会被强行覆盖，冲突项保留待重试。重载后全新创建的定义需下一次配置才能纳入账本。

M24 依据 `Rpg.cs` 894–948 行、`Trainer.cs` 1370–1374 行和旧树 `RpgPlayerManager.cs` 782、6186–6193、9989–10002 行。百分比 10 至 2000 除以 100 得到 float。管理器已存在时立即设置，否则等待进入 RPG。每次 Process 前以实例槽 0 校验管理器和倍率，新管理器或倍率偏离时才重新设置并回读。回调只尝试获取本模块的锁，忙时留到下一帧。关闭先停用并卸载，当前管理器仍为最后写入者时恢复并核对 1.0。已被释放的旧层管理器不再调用。与 M02 独立，不访问 Time.timeScale，实际位移还受游戏原有速度上限影响。

## 运行时依赖和回执

M22 和 M23 在现有单例上调用 GetAllAny，替代参考实现中按布局遍历字典的做法。使用 `Type.GetType / GetMethod`、`Array.CreateInstance / SetValue`、`RuntimeMethodInfo.MakeGenericMethod` 和 `MethodBase.Invoke` 传入具体 Type 数组（1279735、1279572、1352657、1352639、1430723、1427895）。泛型列表字段仅在字段绑定返回 abi_unsupported 时改用同名托管字段反射。每次最多检查 256 个管理器、128 个档案、1024 个背包堆叠和 4096 条静态定义。共享字段账本总容量沿用框架限制。

错误由框架写入 Receipt.error。解析保留 `class_not_found`、`method_not_found`、`field_not_found` 及歧义、结构和 ABI 错误。参数越界为 `invalid_argument`，空目标或空定义为 `feature_failed`，类型错误为 `instance_type` 或 `field_type`，超限为 `state_limit`。运行时、方法调用和挂钩错误沿用 `runtime_unavailable`、`invoke_failed`、`hook_failed`、`hook_conflict` 等原码。读写冲突为 `state_conflict`，停止时仍未恢复为 `restore_incomplete`。

离线验证覆盖模拟 Runtime 和测试进程内的 Win64 独占函数。实机仍需确认泛型反射元数据及定义覆盖范围、绑定层的线程调度和对象寿命、攻击入口是否内联、换层重建与移动限速、背包事件与互斥组、生命界面刷新及暂停恢复。
