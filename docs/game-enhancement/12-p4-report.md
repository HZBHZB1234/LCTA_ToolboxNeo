# P4 「安全」类功能落地报告

2026-12-31 · Neo 0.6.0 · `E:\desktop\work\LCTA_ToolboxNeo`

## 1. 范围与结论

按 `docs/game-enhancement/dispatch/p4-sub.md` 实现「安全」类功能，覆盖三项：

1. **输入来源统计一致性修正（重做输入反检测，X01）**：不照搬旧实现；在现有 `HookRegistry`/导出解析/状态框架内按 `CommonLib.dll` 导出名挂钩 9 个导出，提供关闭（默认）/自动/手动三种模式，统一窗口、比例由计数派生、安装/卸载全组原子回滚、冲突检测与状态回读。
2. **出网数据净化/伪造（X02）**：按游戏上报构造路径挂钩 `MirrorDungeonInputAnalytics..ctor`、`BattleLogger_V2.SendLog`、`ReqPacket_ExitMirrorDungeonMapNode..ctor`、`SpeedHackHandler.SendReportIfNotReported`，按“输入统计 / 战报 / 结算 / 其它”四域开关，默认全部关闭；产出 [07-security-coverage.md](07-security-coverage.md) 覆盖基线。
3. **面板安全**：Rust 侧 `RegisterHotKey` 全局急停热键（独立线程、默认启用、可配置、冲突提示、优先于普通命令）；风险环境降级（S06）与数据影响提示（S10）；实机自检与异常自动停用；诊断隐私白名单（S09）；面板快捷键诊断（S11）。

**没有启动游戏，没有挂接真实游戏进程，没有向真实服务器发送任何数据，没有修改游戏安装目录或参考目录，没有提交 Git。** 所有“真实已接入”仅表示已实现真实 API/导出/挂钩路径并有离线合成测试，**不等同于实机验收**。覆盖基线中没有“完整覆盖”结论：仅 X02 战报域的“跳过发送”为单一明确入口，其余均为部分覆盖或未覆盖，详见 07。

## 2. 改动文件

- 共享运行时 `crates/game-enhancement/`
  - 新增 `src/security.rs`：`Security`/`InputStats`/`Outbound` 选项（默认全关、边界校验）、`synthetic_ratio`、`manual_counter`/`manual_snapshot`（确定性、单调、有界）、`sanitize_analytics`/`sanitize_clear_turn`/`sanitize_dante_count` 纯策略、`safe_audit_token`/`audit_token` 日志白名单与单测。
  - 新增 `data/security.json`：四域定义 + 修改类覆盖基线（M01–M25、A/B、X 共 71 行），与 07 文档同步；共享测试校验覆盖全部修改项。
  - 修改 `src/lib.rs`：`Options.security`（serde 默认全关）、`valid`/`has_security`、`Change::allowed` 安全项变更需确认（恢复默认不需要）；`src/display.rs`：`SecurityStatus` 与 `Feedback.security`。
- 原生 DLL `native/game-enhancement/`
  - 修改 `src/hooks.rs`：`MAX_ARGS` 12→20（安全转发 18 机器参数的 `ReqPacket_ExitMirrorDungeonMapNode..ctor`），新增 `HookAbi::FloatRet` + `floatret_slot` 适配器（CommonLib 比例 getter 返回 xmm0 float32，原函数只调用一次）、`subscribe_export`/`subscribe_named`（按模块导出名解析并复用冲突/还原/槽位机制）、`HookError::Export` 稳定错误码；新增 float 返回、命名导出、18 参数转发单测。
  - 修改 `src/win.rs`：`module_export`（`GetModuleHandleW`+`GetProcAddress`+镜像校验+可执行校验）。
  - 新增 `src/features/security.rs`：`SecStore`/`InputRuntime`（窗口状态机）、`InputHook`（9 导出订阅）、`OutboundHook`（4 角色）、`configure_input`（解析→一次性安装→失败全组回滚；关闭时恢复入口字节）、`configure`（按域绑定并记录回执；`mods_touched` 追踪）及单测。
  - 修改 `src/features/mod.rs`：接入 `SecStore`，`configure` 调用安全模块并保证关闭后有清理路径；失败回执 `security_panic`。
  - 修改 `src/real.rs`：`Options` 测试字面量补 `security`。
  - 修改 `src/features/mods.rs`：ABI 测试边界从 12 改为 `MAX_ARGS=20`。
- 桌面端 `src-tauri/`
  - 新增 `src/game_enhancement/hotkey.rs`：`HotkeyConfig` 持久化（`database/game-enhancement/hotkey.json`，默认启用）、`HotkeyStatus`、独立线程 `RegisterHotKey(Ctrl+Alt+Backspace)` + `GetMessageW` 循环、冲突错误映射（1409→`hotkey_conflict`）、运行时开关、单测。
  - 修改 `src/game_enhancement/mod.rs`：`View.risk`/`View.hotkey`、`risk_policy`、`traces_for`、`audit` 令牌格式校验 + `audit_security`/`audit_security_change`、真实会话 S06 拒绝 `blocked` 环境下的修改项、`start_panel_hotkey`、`emergency_stop_any`、命令 `game_enhancement_hotkey`、离线会话拒绝非默认 `security`、单测。
  - 修改 `src/game_enhancement/real.rs`：`RealStatusFile.security`/`notice`、`RealView.notice`、`Feedback.security` 回传、`auto_pause_reason` 与监管线程自动 Pause、单测。
  - 修改 `src/main.rs`：启动时调用 `start_panel_hotkey` 并注册 `game_enhancement_hotkey`。
  - 修改 `src-tauri/Cargo.toml`：`windows-sys` 增加 `Win32_UI_Input_KeyboardAndMouse`（`RegisterHotKey`/`UnregisterHotKey`）。
- 前端 `frontend/game-enhancement/`
  - 新增 `SecurityPanel.vue`（安全区：X01 输入统计模式/手动参数/回读、X02 四域开关/回执/提示、S06 风险横幅、S07 全局热键状态与开关、S09 隐私说明、S10 影响提示、S11 面板快捷键计数、确认弹窗与恢复默认）。
  - 新增 `security.ts`（与原生同形的选项规范化/校验/差异/覆盖基线读取）。
  - 修改 `GameEnhancementPage.vue`：引入安全面板、`riskBlocked` 联合锁定修改区、快捷键事件接入 S11 计数、移除原“均未接入”占位。
  - 修改 `useGameEnhancement.ts`：`shortcuts` 状态/`noteShortcut`、`setHotkey`。
  - 修改 `bridge.ts`：类型补充 `security`/`Risk`/`HotkeyStatus`/`Feedback.security`，`defaults()` 含默认安全项。
  - 修改 `preview.ts`：浏览器预览提供默认 `risk`/`hotkey`。
- 测试 `tests/game-enhancement.spec.ts`：夹具支持 `hotkey` 命令与安全选项；新增 3 个用例（安全设置/回执/恢复默认、风险环境+全局热键+快捷键诊断、离线拒绝安全参数）。
- 文档：`docs/game-enhancement/06-implementation.md`（新增第 9 节、更新摘要与 X 行）、`docs/game-enhancement/07-security-coverage.md`（新增）、本报告。

未修改：游戏安装目录、参考目录（`E:\desktop\work\LimbusDecompile`、`E:\desktop\work\LCTA-Limbus-company-transfer-auto` 仅只读）、与本任务无关的既有工作区改动；未提交 Git。

## 3. 旧输入反检测实现的问题与重做改进

只读分析对象：`LCTA-Limbus-company-transfer-auto` 的 `8c2797c^:hooks/rawinput_hook.c`、`webutils/function_input_bypass.py`、`tests/test_input_bypass.py`（未复制代码）。主要问题：

1. **固定常量/恒定伪报**：自动模式合成计数与比例恒 0、真实计数完全不处理；手动模式为固定常量（volatility=0）或每 1 秒乘随机因子（可下降，与累计计数器矛盾）；随机种子固定。
2. **计数与比例不一致**：比例被独立钳到 `<0.9`（`RH_RATIO_CLAMP`），而计数换算的比例可能大于该值；`RawInput_Reset/Start` 清零计数器后 hook 仍返回自定义值；拦截位被无条件 0。
3. **手动模式篡改真实计数**：自动模式为保留真实值需动态卸载真实 getter，手动模式又覆盖真实计数，真实输入不再如实。
4. **动态装/卸窗口与竞态**：300ms watcher 按模式逐个 patch/unpatch 14 字节绝对跳转，游戏可能读到只装了一半的 hook 集合；部分 patch 失败不回收已装项。
5. **无冲突检测/恢复校验/越界风险**：不检查入口是否被第三方占用，不校验 14 字节是否越过仅 13 字节的导出函数（`RawInput_GetMouseReal` 等 RVA 0x12a0/0x1300 长 13 字节），直接覆盖；恢复时不校验字节归属。
6. **覆盖不完整与延迟**：不处理 `RawInput_Reset`/`RawInput_Start`/`RawInput_IsRunning`/`Stop`；轮询导致开关延迟；未确认 CommonLib 缺失/后加载。
7. **参数边界不足**：Python 端计数解析宽泛、抖动/比值约束只在前端，无共享校验。
8. **测试不足**：旧测试只覆盖 Python 侧配置解析与共享内存结构，不覆盖 getter 一致性/窗口/模式切换/钩子冲突。

新实现逐条改进（证据见 `crates/game-enhancement/src/security.rs:176-263` 与 `native/game-enhancement/src/features/security.rs:32-44,305-389,688-842`）：

| 问题 | 新设计 |
|---|---|
| 固定常量/无变化 | 手动模式由窗口+非固定种子+单调有界增量生成（`manual_counter`），每窗口累计上升且不超过抖动上限；关闭/自动模式有明确语义，不伪装变化 |
| getter 互相矛盾 | 四个计数与两个比例都从同一个 1 秒窗口快照派生；比例始终 `synth/(real+synth)`，不再独立钳制；拦截位与窗口重置语义统一 |
| 真实计数被改 | 自动模式 4 个计数中真实 getter **只订阅不重写**（原函数透传），仅合成计数/比例/拦截位返回 0 |
| 动态装卸竞态 | 启用时先解析全部 9 个导出，再一次性订阅；任一失败立即退订并卸载已装项；auto↔manual 切换只更新内存策略，不碰入口字节；关闭时逆序卸载并校验 |
| 无冲突检测 | 复用 `HookRegistry` 的五字节 detour + trampoline + 23 字节序言/占用检测；第三方 jmp/INT3/未知字节返回 `hook_conflict`/`hook_already_installed`；卸载冲突返回 `restore_incomplete` |
| 覆盖不完整 | 额外挂钩 `RawInput_Reset`/`RawInput_Start` 重置手动快照；7 个 getter 全量一致；导出缺失返回 `module_not_loaded`/`export_not_found` 回执而不是静默 |
| 边界/校验 | 共享 crate 与原生双重校验：mode 0/1/2、计数 0–1e9、jitter 0–50；比例 0–1 且由计数推导 |
| 可观测诊断 | 回执 `X01`（hits/error）、`Feedback.security` 回读模式/就绪/手动快照四计数；不记录原始按键 |
| 可恢复 | 关闭/停用/急停时 `configure` 卸载 9 个 detour 并恢复原入口字节；若失败明确回执，不宣称已还原 |
| 新增 ABI 能力 | 发现 CommonLib 比例 getter 返回 xmm0 f32（反汇编 `divss`），`HookRegistry` 新增 `FloatRet` 适配器，原函数恰好执行一次，支持还原与 reentrant 透传 |

## 4. 出网净化路径与开关

游戏侧依据（只读反编译与参考文档）：`MirrorDungeonInputAnalytics.cs:21-78`（ctor 读取 6 getter + IsProton + 完整性检查，写 8 字段）；`ReqPacket_ExitMirrorDungeonMapNode.cs:15-29,39,396-402`（节点结束请求内嵌 `inputAnalytics`，构造器 17 参数）；`BattleLogger_V2.cs:244-260`（`SendLog` 仅在 `_isSaveLog` 时上传，`StageController.EndStage` 触发）；`SpeedHackHandler.cs:284-310`（`SendReportIfNotReported` 延迟构造 `ReqPacket_ReportSpeedHack`）。字段口径参考 `SeedOfMirror-server/server/src/engine/mirror/battle_sim.py:700-775`（比例精确等于 `synthetic/(synthetic+real)`，不额外 round）与 `docs/BATTLE_LOG.md`。未加载/执行 CommonLib，仅只读其导出表与反汇编确认签名。

实现（`native/game-enhancement/src/features/security.rs:476-681,844-1010`）：

- `outbound.input`：挂 `Server.MirrorDungeonInputAnalytics..ctor`（2 参数），返回后读取 8 字段，`duration` 有限非负、计数非负、合成计数归零、比例按最终计数重算；写回使用 `RestorePolicy::Irreversible`，对象是瞬态上报对象，不做 stop 回写。
- `outbound.battleReport`：挂 `Logger.Battle.BattleLogger_V2.SendLog`（0 声明参数）；本会话曾启用任一修改项（`SecStore.mods_touched`）时 `before` 返回 `Some(0)` 跳过原函数，不改写日志内容。
- `outbound.settlement`：挂 `Server.ReqPacket_ExitMirrorDungeonMapNode..ctor`（17 参数，`MAX_ARGS=20` 安全转发）；返回后把 `clearTurn` 钳到 0–9999、`usedDanteAbilityCount` 钳到 0–999，并净化其 `inputAnalytics` 子对象（字段偏移通过 `MemberResolver` 解析，不硬编码）；构造器失败/字段缺失返回 `class_not_found`/`field_not_found` 等回执。
- `outbound.other`：同一 analytics 钩子在 `other` 域开启时把 `platform` 的 `-modded` 后缀剥离并归一到 `windows`/`proton`（伪造标记，界面明确提示）；修改过状态时短路 `Security.SpeedHackHandler.SendReportIfNotReported`。
- 默认全关；`Options.security` 变更需 `confirmed=true`；离线演练拒绝非默认安全参数；各域单独回执（`X02-in`/`X02-battle`/`X02-settle`/`X02-other`），失败互不影响。

## 5. 面板安全

- **S07 全局急停热键**：`src-tauri/src/game_enhancement/hotkey.rs`。应用 setup 时启动独立线程创建消息队列并 `RegisterHotKey(NULL, id, Ctrl+Alt+Backspace|NOREPEAT)`，`GetMessageW` 循环接收 `WM_HOTKEY`；触发时直接调用 `emergency_stop_any`（同步停止离线会话或写真实会话独立停止事件，绕过 Tauri 任务队列与控制文件），先于任何普通命令。注册失败 1409 → `hotkey_conflict` 并在 `View.hotkey`/面板显示冲突；开关持久化 `hotkey.json` 默认启用，`game_enhancement_hotkey` 命令可运行时注册/注销。面板内原 `Ctrl+S`/`Ctrl+Shift+S`/`Ctrl+Alt+退格` 保留。
- **S06 风险环境降级**：`risk_policy(traces, real_live)`：真机会话且目录有 PortableLethe/BepInEx 痕迹 → `blocked`，`change_session` 拒绝任何非默认修改项并写 `risk_blocked` 审计；只有痕迹（无真机）或真机无痕迹 → `caution` 提示。网络状态无法可靠观测，不假定离线（`online_unverified`）。真实会话启动不会被阻断，输入统计/出网净化仍可用。
- **S10 数据影响提示**：`security.json` 覆盖基线与面板安全区联动，按当前启用的修改项显示对应覆盖行与状态（部分/未覆盖）；`blocked` 时修改面板锁定并显示原因。
- **实机自检与异常自动停用**：`security.panel_check` 开启时，监管线程在 Active 阶段若发现任一已启用模块（修改或安全项）回执带错误，发送一次 Pause（恢复默认），写 `notice=auto_pause_receipt_error`、审计 `auto_pause`；新 Apply/Pause 清除 notice；`auto_pause_reason` 纯函数单测覆盖。`GameEnhancementPage` 的离线“面板自检”语义保持不变。
- **S09 隐私白名单**：`audit` 仅接受小写标识符令牌，`audit_security` 进一步要求令牌在共享 crate 固定白名单内；安全审计只写时间戳+令牌，不写账号、令牌、原始按键、请求正文；`SecurityStatus` 只含模式/就绪标志/有界计数/域标志。单测验证非法字段不会落盘。
- **S11 面板快捷键诊断**：前端 `shortcuts` 仅统计已响应/已忽略次数与原因分类（未聚焦、对话框、会话不可编辑、自检未开/输入框聚焦等），不记录原始按键；面板安全区展示。

## 6. 覆盖基线摘要

详见 [07-security-coverage.md](07-security-coverage.md) 与 `crates/game-enhancement/data/security.json`。

- 逐项列出 M01–M25、A03–A34、B01–B24、X01–X03 共 71 行（部分 47 行、未覆盖 16 行、无适用字段 8 行）。
- **已覆盖（本地路径）**：X02-battle 的“跳过 `SendLog` 发送”入口本身明确；其余均无“完整覆盖”声明。
- **部分覆盖**：所有战斗/时间/资源/控制类修改项（X01 使输入统计读数一致；X02-battle 跳过战报上传；X02-settle 钳制两个 meta 字段并净化内嵌输入统计；X02-other 处理 platform 与速度报告）。原因：修改的真实后果落在结算 `statistics`、单位列表、奖励/进度等内部模型字段，缺少游戏内验证时无法安全伪造“可信数值”，跳过整包会破坏正常进度。
- **未覆盖**：RPG 系 M19–M24/B08–B12、A27/A28、M25/B13、X03（不伪造战果）；结算统计/奖励字段未覆盖。
- **无适用字段**：A32/A33/A34/B17–B24 等仅面板/本地配置项。

## 7. 命令与结果

> 验证环境：Windows x64 MSVC，Node，Playwright `NEO_CHROME` 指向本机 `chromium_headless_shell-1243`；未启动游戏。

| 命令 | 结果 |
|---|---|
| `cargo test --offline --release -p neo-game-enhancement --lib` | 通过：25 项（含 `security::tests` 6 项：默认与边界、比例无魔法钳制、手动快照单调有界一致、analytics 规范化、覆盖 JSON 完整性、审计令牌白名单） |
| `cargo test --offline --release -p neo-game-native --target x86_64-pc-windows-msvc` | 通过：59 项（含新增 `float_return_adapter_overrides_and_restores`、`named_export_subscribe_validates_lookup_and_conflicts`、`wide_argument_forwarding_keeps_all_stack_slots`、`features::security::tests` 3 项；原 56 项保持，ABI 边界测试改为 20/21） |
| `cargo test --offline --release -p lcta-neo --features game-enhancement-embedded -- game_enhancement::` | 通过：19 项（含 hotkey 配置/错误映射、risk_policy、审计令牌过滤、离线拒绝安全参数、`auto_pause_reason`） |
| `cargo test --workspace --release --locked --features lcta-neo/game-enhancement-embedded` | 通过：lcta-neo 60 passed / 12 ignored（含 `game_enhancement::` 19 项）、neo-engine 18 / 2 ignored、neo-game-enhancement 25 + resolver 15、neo-game-native 59、neo-translation 13，其余 0；无失败（`target/p4-build-check.log`） |
| `npm run build` | 通过（`vue-tsc --noEmit` + Vite 生产构建） |
| `npm test`（Playwright 全部 spec，经 `./build.ps1 -Check`，`NEO_CHROME`） | 通过：82 passed（2.8m），含 `game-enhancement.spec.ts` 20 项（新增 3 个安全用例）与其余既有 spec；见 `target/p4-build-check.log` |
| `./build.ps1 -Check` | 通过；构建原生 DLL、运行工作区测试与 Playwright、打包 `release/LCTA_ToolboxNeo.exe` |
| `./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe` | 通过：`Runtime smoke passed`，输出 `True True 0.6.0`；只覆盖离线演练路径 |

补充：DLL 由 `build.ps1` 重新构建后被新 EXE 嵌入（`release/LCTA_ToolboxNeo.exe` SHA-256 `F077260FA5DF0288FC8F7862ACC30D9849C9E2EE3078CBFAF978E493D3786A05`）；未运行任何真实游戏装载。完整日志见 `target/p4-build-check.log`。

## 8. 未验证项与风险

1. **未启动游戏**：`CommonLib.dll` 导出挂钩命中、9 导出同时安装/还原、`RawInput_Reset/Start` 调用时机、第三方钩子共存与冲突回执均未实机验证。
2. **游戏方法签名与调用点**：`MirrorDungeonInputAnalytics..ctor`（2 参数）、`ReqPacket_ExitMirrorDungeonMapNode..ctor`（17 参数 + this）、`BattleLogger_V2.SendLog`、`SpeedHackHandler.SendReportIfNotReported` 的实机签名、字段偏移（来源于 `r4_final_1229` 反编译）、虚方法/内联差异未验证；任何 `class_not_found`/`method_not_found`/`field_not_found`/`module_not_loaded`/`export_not_found` 回执都表示该项未生效。
3. **服务器判定不可见**：输入统计归一、战报跳过、结算钳制、`platform` 归一都可能被服务器或第三方以不同方式观测；覆盖基线中的“部分”不代表账号安全，不声称完整覆盖。
4. **伪造与合规风险**：手动输入覆盖真实计数、`platform` 去除 `-modded`、跳过战报发送均属于对抗性行为，默认关闭并要求确认；使用风险由使用者承担。
5. **S07**：全局热键的注册/冲突/开关/触发急停未在真实桌面验证；`RegisterHotKey(NULL, ...)` 依赖线程消息循环，若被安全软件拦截会显示注册失败；热键为每用户全局设置。
6. **S06**：只按目录名识别加载器痕迹，不能证明无隐藏加载器；联网状态无法可靠观测；`blocked` 判断未在真实多插件环境验证。
7. **实机自检**：`auto_pause_receipt_error` 仅在监管线程收到回执错误后的控制循环中触发，未验证大厅/战斗/断线时序；若 Pause 请求失败，notice 保留且不会重复发送。
8. **X01 不改变游戏逻辑**：只修正统计/上报读数，不隐藏修改类功能造成的战斗/进度异常，也不保证服务器/反作弊不会判定异常。
9. **日志白名单仅覆盖新增安全路径**：既有离线/真实会话审计日志保持在只写固定动作令牌的范围内，本轮未对其做全仓库脱敏审计。

## 9. 约束遵守

- 未启动游戏、未加载/执行 `CommonLib.dll` 或 `GameAssembly.dll`（仅只读 PE 导出表与反汇编参考）。
- 未修改游戏安装目录、`LimbusDecompile`、`LCTA-Limbus-company-transfer-auto` 参考目录；输入反检测旧实现仅作只读分析。
- 未提交 Git；未回退或覆盖与本任务无关的工作区改动。
