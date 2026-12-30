# 16 最终报告：游戏增强交付总览（P6 整合与收尾）

2026-12-31 · Neo 0.6.0 · `E:\desktop\work\LCTA_ToolboxNeo`

本报告汇总「游戏增强」从调研到收尾的最终状态，供交付审阅。**全程未启动游戏、未挂接真实游戏进程、未向真实服务器发送数据、未修改游戏安装目录与参考目录、未提交 git。** 本文所有“真实已实现/真实已接入”均指**已有从页面到原生 API 调用/回调/导出挂钩的代码路径与离线测试**，**不等同于游戏内生效或实机验收**；真机验收步骤见 [08-ingame-checklist.md](08-ingame-checklist.md)，逐项证据与未验证项见 [06](06-implementation.md)、[07](07-security-coverage.md)、[11-p3-real-report](11-p3-real-report.md)、[12](12-p4-report.md)、[13](13-mapping-report.md)、[15](15-final-review.md)。本轮（P6）只改文档与清理过程文件，未改源码、测试、构建脚本或产物。

## 1. 结论摘要

1. **页面与框架**：主窗口新增「游戏增强」（侧栏固定页 9），页面含 增强（显示偏好卡片）/ 修改 / 安全 三块，以及「游戏显示与只读信息」「本地工具」「功能目录」；真实会话出现「修改」面板与「安全设置」卡片，离线演练为工具箱自有子进程，浏览器预览为模拟值。协议库、原生 DLL（离线 `NeoGame_StartV1` + 真实 `NeoGame_AttachV1`）、桌面端监督/注入/急停热键、混淆适配均已落地并有离线测试。
2. **增强**：02 矩阵 12 项中 9 项真实已实现（未实机）、2 项部分（E10/E11）、1 项未实现（E07）；05 自实现增强 7 项中 2 项已实现（A23/B15）、5 项部分。
3. **修改**：M01–M25 中 18 项“真实已接入（未实机验收）”且当前页面有控件、7 项部分（M06/M07/M16/M18/M23 有界面但实现分支不全；**M03 原生已接入但当前页面无控件**（`mods.json` 未列字段，仅离线演练有样例）；**M25 当前构建类型缺失未生效且页面无控件**）；无因“不启动游戏”而整项未实现的修改项。自实现修改 35 条中 33 条对应真实路径（B01/A05/B07/B11 经合并项继承部分限制）、A14 仅组合等价、B13(=M25) 未生效、A13/A35 不在最终清单；X03/X05 保持未实现。
4. **安全**：X01（重做输入统计）与 X02 六域（输入统计、战报、结算、关卡结算、RPG 存档、其它）真实已接入并默认全关；面板安全 S06/S07/S09/S10/S11 与实机自检自动停用已实现/部分实现。覆盖基线 71 行：**已覆盖 0 / 部分 49 / 未覆盖 4 / 无适用字段 18**，**不宣称完整覆盖或账号安全**。
5. **验证**：`./build.ps1 -Check` 与 `./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe` 通过（2026-12-30 本机执行，详见 §5）；Rust 共 204 passed / 14 ignored / 0 failed，Playwright 82 passed；最终 EXE SHA-256 `B756B07E0FAD9547BB49A7AD17D4502CBE0EDA9AE9BD4FBE19DB26B8EC6A2420`。
6. **清理**：`docs/game-enhancement/codex-out/`（24 文件，7,551,288 B）与 `dispatch/`（21 文件，92,371 B）共 45 文件 7,643,659 B 已移出仓库文档目录，归档到 `target/dispatch-archive/`（`target/` 被 `.gitignore` 忽略）；仓库内不再保留过程日志与提示词大文件。

## 2. 页面与框架交付状态

| 层 | 状态 | 内容与依据 |
| --- | --- | --- |
| 页面（Vue 3） | 真实已实现（Playwright 验证，未在桌面 WebView2 手工逐项操作） | `frontend/game-enhancement/`：`GameEnhancementPage.vue`（状态/环境/紧急关闭/真实许可/增强偏好/修改/安全/功能目录）、`DisplayModules.vue`、`LocalTools.vue`、`ModsPanel.vue`、`PracticePanel.vue`、`SecurityPanel.vue`、`bridge.ts`/`useGameEnhancement.ts`/`mods.ts`/`security.ts`/`practice.ts`/`preview.ts`；`App.vue` 导航页 9 与标题栏急停；`tests/game-enhancement.spec.ts`、`game-practice.spec.ts`、`ui.spec.ts` 巡检 |
| 共享协议与解析（`crates/game-enhancement`） | 真实已实现（离线测试） | `lib.rs`（帧协议/选项/快照/变更确认）、`mods.rs`、`security.rs`、`sanitize.rs`、`display.rs`、`practice.rs`、`pe.rs`、`resolve.rs`（234 个规范 `il2cpp_*` 导出、配对/规范摘要、已审计构建、缓存校验）、`attach.rs`、`pipe.rs`、`mapping.rs`（别名/结构提示校验）；数据 `catalog.json`/`practice.json`/`mods.json`/`security.json`/`aliases.json`/`structural.json`/`il2cpp-api-names.txt`；32 单测 + 15 解析集成 |
| 原生 DLL（`native/game-enhancement`） | 真实已接入（离线合成测试；未实机验证） | `NeoGame_StartV1` 离线演练主机；`NeoGame_AttachV1` 真实宿主（导出绑定校验、init 观测与就绪闸门、x64 detour/trampoline 注册表、成员解析含别名/结构定位、有界状态读写与恢复账本、事件能力表、命名管道控制线程/心跳/租约/独立急停事件）；`features/{precise,camera,gifts,frames,inspect,rpg,mods,security,access,mod}.rs`；66 单测 |
| 桌面端（`src-tauri/src/game_enhancement`） | 真实已接入（离线测试）；真实装载只在 `ping.exe` 上验证到 `AttachV1` 返回 `gameassembly_missing` | `session.rs`/`host.rs`（离线演练）、`real.rs`（显式许可、受限远程装载、监督线程、状态文件、自动暂停）、`inject.rs`（进程身份、远程 `LoadLibraryW`/调用 `AttachV1`）、`hotkey.rs`（全局急停热键独立线程）、`mod.rs`（命令、风险策略、审计、急停）；`game_enhancement::` 相关测试含在 `lcta-neo` 60 passed 中 |
| 启动器联动 | 真实已接入（未实机） | `src-tauri/src/launcher.rs` 在非 fixture 启动后按真实许可启动监督线程，`child.wait()` 后收尾；未许可不触碰游戏进程 |
| 构建与嵌入 | 真实已实现（本机通过） | `build.ps1`、`native/game-enhancement/build.ps1`、`src-tauri/build.rs`（校验 DLL、导出名、嵌入）；单 EXE 内嵌宿主；`tools/smoke.ps1` 离线四模式断言 |
| 混淆/版本适配 | 真实已接入（静态对照 + 合成测试；未实机） | 精确规范名 → GA 绑定别名（仅摘要匹配）→ 结构不变量定位（类级唯一候选，方法级唯一签名）→ fail-closed；字段级改名 fail-closed；4 处当前构建签名修复（`ChangeHp` 10 参、`SetSpeed` 3 参、`GetComponentInParent` 二参、E08 不依赖 vSync getter） |

## 3. 各分区实现状态表

状态口径：`真实已实现/真实已接入`＝有代码路径与离线测试（未实机验收）；`部分`＝主路径已接入但存在未覆盖分支或当前构建未生效；`未实现`＝无代码路径或仅占位/拒绝。原因见“依据/限制”列。

### 3.1 增强（E01–E12 矩阵 + 05 自实现增强）

| 编号 | 功能 | 状态 | 依据 / 限制 |
| --- | --- | --- | --- |
| E01 | 精准胜率 | 真实已实现 | `UITextMaker.GetSuccessRateToText` 返回后格式化 0–1 为一位小数；保留原值回退；不改拼点结果 |
| E02 | 减弱震动 | 真实已实现 | 三类 `CamShake`（普通/细节/旋转）按 0–100% 比例调整，100% 原状；不跳过原函数 |
| E03 | 锁定技能缩放 | 真实已实现（限定角色特写） | `BattleCamManager.Zoom` 用当前战斗/拼点默认值覆盖角色独立特写；绕开该函数的独立时间轴未覆盖 |
| E04 | 技能缩放比例 | 真实已实现（同 E03 范围） | 0–150%（初值 60%），100% 恒等；与 E03 互斥 |
| E05 | 合成饰品悬停 | 真实已实现（详情在 Neo 面板） | `UISlot` 指针事件、按等级取本地化说明、5 秒过期；不调用原生提示框以避免焦点跳动；子类覆盖待实测 |
| E06 | 商店饰品悬停 | 真实已实现（详情在 Neo 面板） | 由 `UIButton` 向父级取商品槽，过滤非饰品与已售；不触发购买 |
| E07 | 战斗界面分组显隐 | **未实现** | 缺五组渲染节点、点击区域、销毁重建与还原证据；页面开关禁用、宿主拒绝 |
| E08 | Auto 帧率解限 | 真实已实现（降级） | 仅自动档写 `Application.targetFrameRate=-1` 并恢复自有值；当前构建无 `QualitySettings.get_vSyncCount`，垂直同步不读不写（开启 vSync 时可能仍被限制）；`fps_conflict`/`restore_incomplete` 如实回报 |
| E09 | 战斗单位查看 | 真实已实现（选中单位） | 进入单位详情读取实例/阵营/HP/SP 与采样年龄，可导出 `neo-unit.json`；关闭/换场/6 秒清理；非全员轮询 |
| E10 | RPG 地图标注 | **部分** | 可见交互特效 + Renderer 与父类型筛选五类点位；缺无特效地面掉落物、完整 NPC 子类与多相机可见性证据 |
| E11 | RPG 小地图 | **部分** | 仅玩家与可见标记相对位置（约 650 ms 失效），TileMap 全图但无可靠可见地形/已探索格判据，未画楼层几何 |
| E12 | 启动器主题 | 真实已实现 | Neo 自有松林配色（本地预览/离页撤销），不写游戏或第三方目录 |
| A15 | 战况回合/状态 | **部分** | 回合与独立功能状态；未确认完整进出战斗事件，未读修改类倍率/无敌 |
| A16 | 实时单位卡片 | **部分** | E09 选中详情另读护盾与原始速度；未实现多单位持续刷新 |
| A22 | 按单位查看状态 | **部分** | 按所属单位/名称汇总层数与回合，最多 32 项；同名合并，详情外刷新/清除/翻页未核实 |
| A23 | 状态词条检索 | 真实已实现 | 运行时枚举 `BUFF_UNIQUE_KEYWORD`（ASCII 不区分大小写，≤32 字符，≤60 条），Esc 失焦；未附旧词表 |
| A26 | 持有物明细 | **部分** | 仅显示背包 `InventoryUIScrollItem.SetData` 浏览过的数字条目（≤128）；未读取完整背包；不重复镜之种余额 |
| B14 | 探索状态读数 | **部分** | RPG HUD 当前角色生命与精神；未核实攻击定义/背包统计只读入口，不生成物品变更统计 |
| B15 | 图式周进度估算 | 真实已实现（手动输入） | 按剩余量/参考收益向上取整，零收益不推算；不读账号 |

### 3.2 修改（M01–M25 + 05 自实现修改）

| 编号 / 合并来源 | 功能 | 状态 | 依据 / 限制 |
| --- | --- | --- | --- |
| M01 | 剧情自动跳过 | 真实已接入 | Hook `GlobalGameManager.SetFrameRateOnSceneLoaded`，Story 场景后后台 `SendInput` ESC→320 ms→Enter（2 秒节流）；分支跳过/输入统计未实测 |
| M02 / A08 | 全局变速 | 真实已接入 | `UnityEngine.Time` 全局时间 0.5×–10×，记录原值/写入值，冲突 `time_conflict`；全局时间可能影响服务器时间校验 |
| M03 | 麻痹胜率修正 | **部分（原生已接入；当前页面无控件）** | `features/mods.rs` 有 `BattleActionModel.GetExpectedCalculation`/`GetParryingCalculation` 的 Hook（返回后加 −20..20 差量）；但 `data/mods.json` 未列该字段，修改面板不渲染开关，无法从页面启停（仅离线演练含 M03 样例；协议 `Mods.paralyzeFix` 仍可经控制文件/旧快照传入）；未实机 |
| M24 / B12 | RPG 探索移速 | 真实已接入 | `RpgPlayerManager.SetDebugSpeedMultiplier` 10%–2000%，关闭恢复 100%；换层/重建需重新应用 |
| M04 / A03 | 己方伤害倍率 | 真实已接入 | `BattleUnitModel.ChangeHp`（10 参，旧 9 参回退）改写我方对敌扣血入参 1%–100000%；不覆盖 `InstantDeath`/直接写字段/护盾外伤害 |
| M05 / A04 | 己方承伤倍率 | 真实已接入 | 同一 `ChangeHp` 对敌方→我方扣血按 0%–100000% 缩放；M07 优先；友伤/反伤路径未覆盖 |
| M06 / B01 | 伤害结算层 | **部分** | 生命结算层 0/1 复用 M04/M05；护甲层（2）明确回执 `damage_layer_unsupported`，未实现不静默 |
| M07 / A05 | 我方生命保护 | **部分** | `ChangeHp` 钳回当前值 + `Die` 前置短路；脚本直接置死、`InstantDeath` 等路径未覆盖 |
| M08 | 己方全体回血 | 真实已接入 | 动作 `HealAll`：在场我方逐个 `ChangeHp(maxHp)` 并回读；治疗回调/溢出护盾未验证 |
| M09 / B02 | SP 消耗保护 | 真实已接入 | `ChangeMp` 拦截下降、保留回复；特殊上限/清零路径未覆盖 |
| M10 / B03 | 指定理智 | 真实已接入 | 动作 `SetSp`：选中/我方全体/实例 ID，−45..45；受 M09/A12 钩子叠加 |
| M11 / B04 | 拼点加值 | 真实已接入 | `GetParryingResultAdder`/`GetExpectedParryingResultAdder` 仅我方加 −1000..1000；技能自带修正未核实 |
| M12 / B05 | 硬币威力加值 | 真实已接入 | `GetCoinScaleAdder`/`GetExpectedCoinScaleAdder` 仅我方加值；特殊币/饰品叠加顺序未验证 |
| M13 | 敌方单次削血 | 真实已接入 | 动作 `EnemyHp` 设 `pending_kill`，首个命中敌方改写 `newHp`，仅消费一次；非 `ChangeHp` 伤害不覆盖 |
| M14 / A06 | 后续伤害必杀 | 真实已接入 | 我方造成伤害时敌方 `newHp=0`；M13 优先；首领锁血/阶段保护可能阻止死亡 |
| M15 / B06 | 敌方登场即死 | 真实已接入 | Hook `OnAddUnit` 返回后对敌方 `InstantDeath`；登场时序/增援队列未实测 |
| M16 / B07 | 光之树苗不消耗 | **部分** | `GetRemainedCount` 返回 2 且 `CanUseAbility` 返回真；已消耗列表/后续扣除未清理，仍可能受原逻辑限制 |
| M17 | 指定树苗次数 | 真实已接入 | 动作 `SetDante` 写 `_sRemainedCount` 的 ObscuredInt 三段 0–99；需先捕获管理器；未同步 UI 缓存 |
| M18 | 胜率自动战斗 | **部分** | `OnRoundStart_Before` 触发后 `AutoSelectByWinRate` + `StageController.CompleteCommand`；当前导出无 `BeginBattle`，属近似链 |
| M19 / B09 | RPG 全队恢复 | 真实已接入 | 动作 `RpgRestore` 逐角色 `RestoreToFull`；需 RPG 管理器存活 |
| M20 / B08 | RPG 指定生命 | 真实已接入 | 动作 `RpgSetHp` `SetMaxHpDirect`+`SetCurrentHpDirect` 1–99,999,999；跨层/存档持久化未验证 |
| M21 | RPG 攻击加成 | 真实已接入 | 静态 Hook `ResolveTargetAttackPower` 返回值 +value，失败回退 `GetAdditionalAttackPowerAdd`；是否覆盖全部攻击路径未实测 |
| M22 / B10 | RPG 攻击覆盖 | 真实已接入 | 同一静态 Hook 直接覆盖返回值（再叠加 M21），不改共享定义；二次修正顺序未核实 |
| M23 / B11 | RPG 物品叠满 | **部分** | 仅把已持有物品堆叠补到 `maxStack`，不新增未持有物品；与存档一致性未验证 |
| M25 / B13 | 全部皮肤解锁 | **部分（当前构建未生效）** | 曾接 Hook `UserUISkinData.HasUISkin` 返回 1；12-24 导出无该类型，实际回执 `class_not_found`；当前页面无入口（`mods.json` 未列），演练拒绝；按未实现/未生效验收 |
| A07 | 当场清敌 | 真实已接入 | 对存活敌人逐个 `Die`；不代表通关 |
| A10 | 单位生命调整 | 真实已接入 | 动作 `UnitHp` 按上限 1%–100% 设当前生命；低血被动/死亡单位未处理 |
| A11 | 硬币正反面 | 真实已接入 | Float Hook `RollOnEvent`/`RollOnBattle` 后写 `_result`（导出偏移 0x34）并改返回值；**作用于所有硬币（含敌方）**；偏移变更会错写/被字段校验拒绝 |
| A12 | 理智锁满 | 真实已接入 | Hook `ChangeMp` 改写为 `GetMaxMp`；覆盖 M09；特殊单位上限由 `GetMaxMp` 决定 |
| A14 | 倍率组合预设 | **部分** | 仅 `M04+M05(+M07)` 组合等价（1/1、5/0、50/0、999/0），无一键预设入口 |
| A17 | 单体与全体回满 | 真实已接入 | 动作 `FullRestore` 目标 选中/我方/全体（含敌）/实例，HP+SP 回满；死亡单位不复活 |
| A18 | 护盾 | 真实已接入 | 动作 `AddShield`（1–9999，初值 100）；上限/持续时间由游戏裁剪 |
| A19 | 单位加速 | 真实已接入 | 动作 `AddSpeed` 原始速度 +(−10..10) 后 `SetSpeed`（3 参，旧 2 参回退）；行动条重排未验证 |
| A20 | 解除混乱 | 真实已接入 | 动作 `CureStagger` 调 `RecoverAllBreakSections()`；不改混乱阈值 |
| A21 | 单体击杀 | 真实已接入 | 动作 `KillTarget` 调 `Die`；关键单位脚本/锁血未验证 |
| A24 | 添加状态 | 真实已接入 | 动作 `AddBuff` 调 `TryAddBuff_Giver`（ByRef）；枚举名须存在，out 未回读 |
| A25 | 清理状态 | 真实已接入 | 动作 `RemoveBuff`/`ClearBuffs`；清空同时移除增益 |
| A27 | 本地物品调整 | 真实已接入 | 动作 `SetItem` 写 `Item._num`（`Manual` 策略）；仅本地内存，不同步服务器 |
| A28 | 本地狂气显示值 | 真实已接入 | 动作 `SetLunacy` 写物品 3 的 `Item._num`；仅显示数值，不代表真实余额 |
| A29 | 自动提交与延迟 | 真实已接入 | `OnRoundStart_Before` 记时，界面每帧回调在 0–5000 ms 后 `CompleteCommand`（每轮一次）；依赖 UI 回调存活 |
| A30 | 自动指定目标 | 真实已接入 | 自动提交链中遍历 `SinActionModel_Player` 写 `_CHECK_TARGET` 指向首个存活敌人；部位/嘲讽不支持 |
| A31 | 手动提交 | 真实已接入 | 动作 `Submit` 调 `StageController.CompleteCommand()`；非战斗阶段可能被游戏忽略/抛错 |
| X03 / X05 | 伪造战果/日志、游客登录 | **未实现** | 不生成可提交战果/请求、不接管登录；X03 仅战报内容净化（见 §3.3） |
| A13 / A35 | E.G.O 资源页、旧版倍率位置 | **未实现** | 05 未计入/已废弃，语义无依据，无入口 |

### 3.3 安全（S01–S11、X01/X02 六域、实机自检）

| 编号 / 项 | 功能 | 状态 | 依据 / 限制 |
| --- | --- | --- | --- |
| S01 | 环境检查 | 真实已实现（离线/只读） | 页面“检查环境”核对内嵌摘要与安装状态、目录/框架痕迹（仅存在性）；不启动会话/不注入 |
| S02 | 启动等待 | 真实已接入（未实机） | 观测 `il2cpp_init`/`il2cpp_init_utf16` 最外层返回后才允许调用 `il2cpp_*`；超时 `init_unobserved` 跳过本次会话，不阻断游戏 |
| S03 | 版本与能力检查 | 真实已接入（未实机） | PE32+ 解析、234 规范导出直通/有序 LEA 映射、已审计构建表；未知构建 `Unknown` 拒绝；能力缺失逐项回执 |
| S04 | 冲突隔离 | 真实已接入（未实机） | detour 注册表第三方占用/未知字节检测（`hook_conflict`/`hook_already_installed`）、同址多订阅者、逆序回滚仅本宿主 |
| S05 | 总停用和恢复 | 真实已接入（未实机） | 关闭单项/恢复默认/全部停用/急停卸载订阅并按所有权/账本还原；`restore_incomplete`/`time_conflict` 明确回执；DLL 停用后保留透传不卸载 |
| S06 | 风险环境降级 | **部分** | 真机且检测 PortableLethe/BepInEx 目录痕迹 → `blocked` 并拒绝修改项（审计 `risk_blocked`）；仅痕迹/无痕迹 → `caution`；只按目录名判断，联网状态不可观测（`online_unverified`） |
| S07 | 全局急停热键 | 真实已接入（未实机桌面验证） | Rust 独立线程 `RegisterHotKey(Ctrl+Alt+Backspace)` + 消息循环，触发直接调用 `emergency_stop_any`（绕过 Tauri 队列与控制文件）；冲突 1409→`hotkey_conflict`；持久化 `hotkey.json` 默认启用；每用户全局、仅主窗口进程生效 |
| S08 | 配置草稿与生效状态 | 真实已实现 | 偏好草稿/已保存/应用分离，安全/修改变更需确认；旧会话与旧修订回执隔离；浏览器测试覆盖 |
| S09 | 本地诊断与隐私 | 真实已接入 | 审计仅允许固定小写令牌白名单（安全路径），不写账号/令牌/原始按键/请求正文；`SecurityStatus` 仅模式/就绪/有界计数/域标志；未做全仓库日志脱敏审计（既有日志保持原样） |
| S10 | 数据影响提示 | 真实已接入（仅提示） | 按当前启用修改项显示覆盖基线与状态；不采集载荷；仅 `blocked` 阻断，提示不阻断 |
| S11 | 输入状态诊断 | **部分** | 仅面板快捷键已响应/已忽略/原因分类；不观测游戏输入、不替代 X01 |
| X01 | 输入来源统计一致性（重做输入反检测） | 真实已接入（未实机） | 按导出名挂钩 `CommonLib.dll` 9 个导出并一次性安装/失败全组回滚；`FloatRet` 新 ABI；自动=真实计数透传、合成/比例/拦截位归 0；手动=同一 1 秒窗口单调有界快照，比例由计数派生，`RawInput_Reset/Start` 重置；关闭恢复入口字节 |
| X02-in | 出网净化·输入统计 | 真实已接入（未实机） | `MirrorDungeonInputAnalytics..ctor` 后净化 7 数值字段（合成归零、非负、duration 有限、比例重算） |
| X02-battle | 出网净化·战报 | 真实已接入（未实机，P7 重做） | `ReqPacket_SubAccountLog..ctor` before 改写 `args[2]` 日志实参为净化后的 `BattleLogSet` JSON（`v=0`、HP/SP/等级/buff/库存/单次伤害有界、按玩家累计伤害缩放 ≤99999，输出 `BattleReport` 同源），**不再跳过上传**；原构造器与五条命令照常发送；解析失败保留原日志上传并回执 `battle_log_json`/`battle_log_shape`；门控 `mods_touched` 不回落 |
| X02-settle | 出网净化·结算 | 真实已接入（未实机） | `ExitMirrorDungeonMapNode`（17 参，类名 `NBDFGIDHPEN`）与 `UpdateMirrorDungeonMapNode/Units` ctor 后净化 clearTurn/usedDanteAbilityCount/statistics(同源)/battlePassParameters/任务条件(80001)/异常日志/EGO 库存/礼物/单位列表/节点/内嵌 analytics；依赖别名或结构定位，失败 fail-closed |
| X02-stage | 出网净化·关卡结算 | 真实已接入（未实机） | `ExitStageBattle`/`ExitStoryDungeonMapNode`/`ExitRailwayDungeonNode` ctor 后净化 turn/clearTurn/统计/任务条件/树苗日志/单位/EGO 库存/礼物/节点 |
| X02-rpg | 出网净化·RPG 存档 | 真实已接入（未实机） | `RpgSaveInjector.SendAsync(packet)` before 读 `args[2]`（UniTask 16 字节隐藏返回指针假设）净化 items/player/egoStocks/fieldDrops/npcKills 行（count≤9999、mp −45..45 保留 `int.MinValue`、attributeType 0..12、killed 0..99） |
| X02-other | 出网净化·其它 | 真实已接入（未实机） | `platform` 去 `-modded` 归一 windows/proton；本会话启用过修改项时短路 `SpeedHackHandler.SendReportIfNotReported`（仅抑制该上报，不抑制战报） |
| 实机自检 | 异常自动停用（`panel_check`） | 真实已接入（未实机） | Active 阶段任一已启用模块回执带错 → 发送一次 Pause、写 `notice=auto_pause_receipt_error`、审计 `auto_pause`；新 Apply/Pause 清 notice；Pause 失败保留 notice 不重复发送 |
| 覆盖基线 | 修改项 → 出网字段 → 净化项 | 部分 49 / 未覆盖 4 / 无适用字段 18 / 已覆盖 0（71 行） | 未覆盖 4 行为 M25、B13、A27、A28；R1–R13 残留见 [07 §5.1](07-security-coverage.md)；**不宣称完整覆盖** |
| X04 / X06 | 全量抓包后台贡献、全量探针/文本追踪 | 未实现（排除） | 不收集正文、不接上传、不做通用追踪；仅保留 S09 白名单与 S03 最小诊断 |

### 3.4 自实现（05 清单 59 条）

| 05 分类 | 条目 | 最终状态 |
| --- | --- | --- |
| 增强（7） | A15、A16、A22、A23、A26、B14、B15 | 7 条均接入（A23/B15 已实现；A15/A16/A22/A26/B14 部分，见 §3.1）；全部未实机 |
| 修改（35） | A03–A08、A10–A12、A14、A17–A21、A24–A25、A27–A31（22 条）；B01–B13（13 条） | 33 条对应真实路径（映射到 §3.2 合并项；其中 B01、A05、B07、B11 经 M06/M07/M16/M23 继承“部分”限制）；A14 仅组合等价（部分）；B13(=M25) 当前构建未生效且页面无控件；无整项未实现 |
| 安全（8） | A09、A32、A34、B17、B18、B19、B20、B21 | A09（环境检查）、A32（仅 UI 锁定）、A34（恢复默认）、B17（热键提示/全局状态）、B18（全部停用）、B19（真实许可+模式限制）、B21（会话核对，仅提示）真实已接入/已实现；**B20 旧变速组件冲突处理未单独实现**，仅由 S04 入口冲突检测与 M02 `time_conflict` 部分覆盖 |
| 其它（9） | A01、A02、A33、B16、B22、B23、B24、B25、B26 | A01 面板导航、A02 响应式布局、A33 偏好持久化、B16 松林主题（=E12）、B24 版本/协议表（仅显示）真实已实现；**B22 重新读取配置未单独实现**（由轮询/检查环境覆盖）；**B23 独立安装/更新器未实现**（组件随 EXE 内嵌、无第三方安装器）；**B25 RPG 存档导出未实现**（无接口证据，页面注明）；**B26 Steam 重启未实现**（不自行拉起游戏，提示用启动器） |
| 其它（未计入清单） | A13、A35 | 未实现（05 未计入/已废弃） |

## 4. 已知限制

1. **全部未实机验证**：真实 `LimbusCompany.exe` 的远程装载/`NeoGame_AttachV1` 成功附着、命名管道握手、心跳/租约、急停确认、初始化时序、真实成员解析与重载、hook ABI（含内联/虚方法/栈参数/浮点返回）、对象读写边界、事件顺序与恢复均只在假 API/合成成员/`ping.exe`/进程内测试中验证。
2. **构建耦合**：当前别名表（29 条，GA `b3ceb74b…`）与结构提示（20 条）只对 12-24 构建做过只读核验；游戏更新后别名自动失效，仅带字段/构造器不变量的类可结构定位，字段级改名 fail-closed（`field_not_found`），新受影响符号需维护 `structural.json`/`aliases.json`。`A11` 硬币偏移 0x34、`ChangeHp` 10 参/`SetSpeed` 3 参等依赖当前导出；`M25` 依赖的 `UserUISkinData` 当前缺失；`M18` 依赖的 `BeginBattle` 未出现在导出，改用 `CompleteCommand` 近似。
3. **恢复与卸载**：只按所有权/恢复账本还原；游戏或其它插件覆写同一值、对象销毁、线程竞争、异常退出时可能只得到 `restore_incomplete`/`time_conflict`，不能视为完整回滚；`InstantDeath`/脚本强制死亡不受 `M07` 保护。DLL 停用后不卸载、保留常驻透传。
4. **注入失败面**：远程 `LoadLibraryW` 后若 `AttachV1` 返回错误或超时，DLL 可能仍驻留目标进程；宿主不重试、不卸载已加载 DLL；超时路径有一次性的小量远程内存不释放。受保护进程/安全软件可能拒绝 `OpenProcess`/`CreateThread`/`WriteProcessMemory`/远程 `LoadLibraryW`（写入状态文件错误码，不阻断游戏启动）。
5. **安全覆盖不完整**：覆盖基线无“已覆盖”行；服务端判定不可见（R1/R2/R9/R11/R12）、轨迹级一致性不伪造（R3/R4）、实体明细（R5/R6/R7）、RPG 战斗字段无出网行（R8）、皮肤/本地资源（R10/R11）、其它同步包（R13）未挂钩。`X02-battle` 由 `mods_touched` 门控且依赖 `_isSaveLog`/`SendLog` 调用点假设；`X02-rpg` 依赖 UniTask 隐藏返回指针下 packet 位于 `args[2]`；`platform` 归一与跳过 SpeedHack 上报不等于服务器不可观测。**不声明账号安全、反封禁或“已净化”。**
6. **控制文件协作**：主窗口与启动器通过 `real-control.json`/`real-session.json` 协作；若启动器写入后异常退出，可能出现最后一次请求未确认或状态停留在 `active=true`；急停事件为独立通道，不依赖控制文件。
7. **UI 与安全边界**：`A32` 防误触锁定只是面板 UI 防护，不拦截游戏键鼠；`S06` 只按目录名识别加载器痕迹，不能证明无隐藏加载器，联网状态不可靠观测；全局热键每用户全局、只在主窗口进程生效，未在真实桌面验证与其它热键工具共存。
8. **验证边界**：Playwright 使用本机 `NEO_CHROME`（`chromium_headless_shell-1243`）与开发/生产预览，采用浏览器桥模拟 Tauri 状态，未在桌面 WebView2 中手工逐项操作；`tools/smoke.ps1` 只覆盖离线演练与内嵌 DLL 路径，不代表真实注入；未运行被标记 ignored 的测试、真实安装、签名发布检查与远端 CI。构建存在既有未使用代码警告（如 `native`/`lcta-neo` 各若干），不影响通过。
9. **构建产物时钟**：本机系统时间为 2026-12-30/31（文档日期沿用）；EXE 复现依赖同一工具链与锁文件（`--locked`），未做可复现构建校验。

## 5. 验证记录（P6 收尾执行）

在仓库根目录以 PowerShell 执行（`NEO_CHROME` 指向 `%LOCALAPPDATA%\ms-playwright\chromium_headless_shell-1243\chrome-headless-shell-win64\chrome-headless-shell.exe`）；未启动游戏。

| 命令 | 结果 |
| --- | --- |
| `./build.ps1 -Check` | **通过（exit 0）**：`npm run build`（`vue-tsc --noEmit` + Vite，`✓ built in 5.33s`）→ 原生 DLL 构建（`neo_game_native.dll`，SHA-256 `EA42287A…`）→ `cargo test --workspace --release --locked --features lcta-neo/game-enhancement-embedded` → `npm test`（Playwright）→ release 构建并复制到 `release/LCTA_ToolboxNeo.exe`，末尾输出 EXE SHA-256。日志 `target/p6-build-check.log` |
| Rust 测试统计 | `lcta-neo` 60 passed / 12 ignored；`neo-engine` 18 / 2 ignored；`neo-game-enhancement` 32；解析集成 `tests/resolver.rs` 15；`neo-game-native` 66；`neo-translation` 13；其余 crate 0 项；**合计 204 passed / 14 ignored / 0 failed** |
| Playwright | `82 passed (1.7m)`（workers=1，含 `tests/game-enhancement.spec.ts`、`game-practice.spec.ts`、`ui.spec.ts` 导航巡检等） |
| `./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe` | **通过**：`self-test`（`ok valid version` / `True True 0.6.0`）、`--ui-smoke`、`--launcher-smoke`、`--game-enhancement-smoke` 全部正常；离线宿主回执 `stopped=true`、`restored=true`、`abi=1`、`events>=4`；输出 `Runtime smoke passed`。日志 `target/p6-smoke.log` |
| 清理 | `docs/game-enhancement/codex-out/`（24 文件 7,551,288 B）与 `docs/game-enhancement/dispatch/`（21 文件 92,371 B）→ `target/dispatch-archive/`；`git status` 无意外大文件（仓库文档目录剩余 00–15、README、08 清单、16 报告；`target` 被忽略） |

## 6. 产物与哈希

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `release/LCTA_ToolboxNeo.exe` | 26,152,448 | `B756B07E0FAD9547BB49A7AD17D4502CBE0EDA9AE9BD4FBE19DB26B8EC6A2420` |
| `target/x86_64-pc-windows-msvc/release/neo_game_native.dll`（已嵌入 EXE） | 1,655,296 | `EA42287AB89936D3419D0B870EEBBBBCCDDC93916118C3534CD0A1B6CC2EFC2F` |
| `target/p6-build-check.log` / `target/p6-smoke.log` | 63,223 / 207 | 忽略目录中的验证日志（`*.log` 不入库） |
| `target/dispatch-archive/{codex-out,dispatch}/` | 45 文件，7,643,659 | 过程归档（`target/` 忽略，不入库、不分发） |

文档产物：`docs/game-enhancement/README.md`（索引）、`docs/game-enhancement/08-ingame-checklist.md`（游戏内验收清单）、`docs/game-enhancement/16-final-report.md`（本报告）、`README.md`（游戏增强章节）。源码、测试、构建脚本与既有产物在本轮未改动。

## 7. 风险提示

1. **账号与合规风险**：修改类与出网净化/伪造直接改变运行中的游戏状态及发送到服务器的数据；虽默认全关且逐项确认，但可能触发服务端风控、回滚、封禁或数据异常；`A27/A28` 仅改本地缓存，与真实资产/余额不一致；本工具不做反检测承诺，**不保证账号安全**。
2. **稳定性风险**：全局时间缩放、强制死亡/清敌、状态与单位改写、钩子冲突或第三方插件共存可能造成卡关、流程中断、崩溃或进度异常；`M02`/`M18`/`A11` 等为高风险项；错误码出现时应立即停用并记录（见 08）。
3. **数据完整性风险**：`X02` 六域为本地字段有界/同源与部分抑制，**不是完整净化**；覆盖矩阵保留“部分 49 / 未覆盖 4”，服务端规则不可见；`platform` 归一、输入统计覆盖、SpeedHack 上报抑制属于对抗性行为，需用户自行评估合规后果。
4. **更新兼容风险**：游戏更新更换混淆名/导出/签名后，别名与结构锚点可能失效，部分功能 fail-closed 或不可用；需按 [08 §1.1](08-ingame-checklist.md) 记录新构建并维护锚点表；未知构建默认拒绝注入，不会强行加载。
5. **分发与许可**：游戏、参考目录内容与第三方映射/反编译材料不进入运行包（仅 `crates/game-enhancement/data/` 内嵌自研数据表与 `il2cpp-api-names.txt` 规范名列表）；发行前需按仓库 README 复核第三方依赖与内容许可。`target/dispatch-archive/` 含过程日志（可能含本机路径/参考目录摘要），已被 `.gitignore` 排除，发布前不要打包或提交。

## 8. 未验证清单摘要

完整清单见 [08-ingame-checklist.md](08-ingame-checklist.md)（§0 记录模板、§1 真机前检查、§6 汇总）与各阶段报告未勾选项。核心包括：真实进程装载/附着/握手/急停确认；`il2cpp_init` 时序与就绪闸门；真实成员解析/重载/别名与结构定位命中/扫描耗时；hook ABI、内联、重入、线程与恢复；各功能实际生效范围与副作用；`CommonLib.dll` 9 导出与输入统计时序；`ReqPacket_SubAccountLog..ctor`/`ExitMirrorDungeonMapNode..ctor`/`ExitStageBattle`/`ExitStoryDungeonMapNode`/`ExitRailwayDungeonNode`/`RpgSaveInjector.SendAsync` 的真实签名、字段与净化效果；服务器对净化后数据的判定；全局急停热键的桌面行为；实机自检自动停用在各阶段的行为；更新后混淆名变化与结构定位失败的回执表现。**以上均保持未勾选，未计入“已通过”。**

## 9. 待用户确认 / 后续事项

- [ ] 在有游戏环境的隔离测试账号上按 [08-ingame-checklist.md](08-ingame-checklist.md) 执行真机验收，回填证据与是否通过；优先验证 §1 前置检查与低风险增强项，再按单个修改项开启，最后验证 X02 六域与服务端行为。
- [ ] 若合入发布：确认 CHANGELOG/版本号、是否更新 `docs/verification.md` 与 `docs/design.md`；`target/dispatch-archive/` 中过程材料是否保留（已在忽略目录）。
- [ ] 决定 M03 / M25 的界面归属：`data/mods.json` 当前未列这两个字段（原生/协议仍有 `paralyzeFix`/`unlockSkins`，离线演练含 M03 样例），06/11 号报告写“真实已接入”但页面无可启停控件；如需要界面开关需另补字段与风险说明，如不需要应在后续文档中明确标注为不可从页面启用（本轮不改源码）。
- [ ] 游戏更新后重新核验 GA 摘要与别名/结构提示表（见 13 号报告与 08 §1.1）。
