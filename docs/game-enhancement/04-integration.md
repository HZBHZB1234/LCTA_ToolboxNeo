# 游戏增强接入 Neo 的实施设计

> **P1 接入现状**　页面、演练命令、原生构建与冒烟已接入。演练由主窗口显式启动，不改写 `-launcher` 路径。下面的接口表和测试矩阵是设计目标，已交付的接口、验收范围及差异以 [06 实现说明](06-implementation.md) 和 [完成报告](07-p1-report.md) 为准。

P0-2 · 2026-12-30 · 以当前工作树中的 Neo 0.6.0 为准

本篇对照[需求汇总](00-requirements.md)和[运行时架构](03-architecture.md)。下文的“现有”均指本轮读到的文件，新增路径、命令、功能开关和测试均为后续实施建议。本轮没有变更现有源码、构建或发布流程。

## 1. 接入点一览

| 现有位置 | 已核实的行为 | 接入决定 |
| --- | --- | --- |
| `frontend/main.ts:8–16`、`App.vue:56–85,500–543` | 按窗口标签启动 `Launcher` 或 `App`。主窗口用数组和数字页码，`#mirror` 打开 5，镜之种独占 `KeepAlive` | 主窗口增加“游戏增强”页 9。展示顺序独立于页码，保留现有深链、旧页码及窗口入口 |
| `frontend/bridge.ts:218–298`、`App.vue:259–393` | `request` 将 `execute` 串行化，`ready` 例外。`act` 处理确认、偏好刷盘和任务轮询 | 启动仍走 `act('launch')`。状态、单项应用和急停走独立类型化命令 |
| `frontend/preferences.ts`、`src-tauri/src/settings.rs`、`main.rs:437–448` | 保存白名单设置。`style`、`spacing`、`highlight` 会影响文本副本和 `pending-style.json`，游戏锁忙时推迟处理 | 游戏增强使用单独偏好与版本号，不占用 `enhance` 动作、不触发汉化重装 |
| `src-tauri/src/main.rs:585–674,676–769` | `App.running` 只允许一个前台 Job。GUI 与游戏分别用 `database/gui.lock`、`database/game.lock` | 新建专有 Tauri 状态，避免在 `App` 加字段导致另一套 Builder 必须持有相同对象 |
| `src-tauri/src/launcher.rs:62–123,125–206` | 主进程另起本 EXE 加 `-launcher`。带窗口与无窗口最终共用 `launcher::run`，从准备到 `child.wait()` 结束一直持有游戏锁 | 在 `run` 接会话管理器，独立服务线程监管游戏。主窗口只做客户端 |
| `src-tauri/src/storage.rs:43–120`、`crates/engine/src/storage.rs:3–24,59` | 用户根来自 `APPDATA`。通用 `Config` 属于共享引擎。`save/write` 在同目录写临时文件、同步并替换 | 沿用用户根与原子保存，专属类型放在游戏增强模块，保持引擎及 CLI 接口不变 |
| `build.ps1`、`src-tauri/build.rs`、`tauri.conf.json`、`update.rs`、`tools/smoke.ps1` | 单 EXE、`bundle.active=false`、前端来自 `../dist`。更新校验并替换一份 EXE，冒烟也只复制 EXE | Windows x64 原生 DLL 在构建时嵌入，运行时按摘要释放到用户缓存 |

## 2. 主窗口和状态模型

### 2.1 页码和页面加载

1. 在 `frontend/App.vue` 的 `nav` 尾部追加 `游戏增强` 和独立的 lucide 图标，固定页码 9。侧栏用独立的可见页码序列 `[0, 1, 2, 3, 4, 5, 9, 6, 7]` 取 `nav[id]`。循环中的点击、选中、忙碌点、`small` 和弹性间隔都以 **id** 判断。保留 0/4 的组标题、6 之前的间隔、7 在 8 时高亮以及隐藏的工具页 8。面包屑继续读 `nav[page][0]`。
2. 沿用 `go(id)` 的供应商编辑锁、弹窗重置和主区域滚动复位。首页快捷入口、`go(6/7/8)`、`#mirror` 与 `--mirror-background` 不移位。首批无需引入 router 或修改 `frontend/main.ts` 的开发预览。
3. 在现有 `main v-if="s && form"` 下，`.content` 内加入 `GameEnhancementPage.vue`，条件为 `page === 9`。与 `Enhance.vue`、`LaunchSettings.vue` 同级。保留镜之种页的独立 `KeepAlive` 与 `page !== 5` 包装条件。新页用普通 `v-if`，会话状态由 `App` 级组合函数持有，离页只释放页面资源。
4. 标题栏刷新分流到页 5 的 `mirrorPage.refresh()`、页 9 的 `gameEnhancement.refresh()` 或原来的 `refresh()`。页面刷新只读取状态，不执行启动、重扫、重新应用。主窗口需要始终可用的急停入口放在 `TitleBar` 的现有插槽，独立于 `busy`、`act` 和页面是否挂载。保持右侧三个 46 像素窗口按钮及 `src-tauri/src/titlebar.rs` 的命中区域不变。
5. 需要启动时由新页发 `launch` 事件，父级继续调用 `act('launch')`。游戏目录未设置时引导到 `go(7)`。游戏增强的偏好写入完成后才能启动，原有 `flush()` 仍负责通用偏好。首页、启动器页和新页的启动操作都经过同一保存检查。独立 Steam 启动读取最后一次已提交版本。

### 2.2 页面职责与控件

| 分区 | 页面负责呈现 | 交互约束 |
| --- | --- | --- |
| 增强 | 仅影响表现的能力、依赖状态、预览或当前结果 | 简单开关、有限枚举或单个有界数值。明确区分“下次加载”和“本次生效” |
| 修改 | 行为影响、作用范围、冲突、恢复方式、依赖的安全项与出网覆盖结论 | 默认关闭，仅本次会话。确认风险后才可申请。事件、联网条件或覆盖证据不足时显示具体原因 |
| 安全 | 输入来源统计一致性修正、出网数据净化与规范化、面板自检与降级、紧急关闭 | 可选开关默认关闭，无会话可手动预检。急停始终可达，本局锁定。未知结果不能显示为安全 |

按[架构第 4.4 节](03-architecture.md)分别提供 `inputStats`、`outboundNormalization` 和 `panelSelfCheck`。面板列出构建、框架、就绪阶段、冲突、心跳和异常锁定。关闭安全项前展示会连带停用的修改。发生故障时直接停用并说明恢复结果，无须等待用户操作。关闭持续自检不关闭强制校验、降级或急停。

复用 `style.css` 的 `--bg`、`--card`、`--line`、`--fg`、`--muted`、`--gutter`、`--page-width` 和 `:root[data-mode="light"]`，以及 `workflow.css` 中的 `.flow-page`、`.flow-row`、`.flow-block`、`.flow-grid`、`.flow-note`。沿用 `.card`、带可见标签的原生 `input.switch`、`select` 和主次按钮。按功能目的分组，用摘要、分组卡片和按需展开的参数减少连续同形列表。只约定交互和语义，列数、顺序、图形与具体排版交给实现阶段。

复用 `Modal.vue` 和 `layers.ts` 的焦点管理、Escape、关闭及 `inert` 行为。子页按现有组件约定上报 `modal` 给 `managing`、`notify` 给 `toast`，离页后恢复标记。弹窗、更新遮罩或原生窗口遮住入口时仍保留启动器独立急停路径。状态变化提供可读文字和辅助技术提示，禁用原因不能只靠颜色或悬停提示。

### 2.3 单一状态来源

`frontend/game-enhancement/useGameEnhancement.ts` 由 `App.vue` 创建一次。Rust 提供真实快照，Vue 只保留未提交草稿、待确认请求和展示状态。以下字段名与[架构第 6 节](03-architecture.md)共用。

| 状态 | 主要字段 | 更新规则 |
| --- | --- | --- |
| 已保存意图 | `schema, configRevision, loadOnLaunch, preferences, installationId` | 保存成功才换版本。仅作为下次启动初值，当前连接由 `sessionId` 决定 |
| 连接与阶段 | `connection, phase, sessionId, epoch, seq, revision, heartbeatAgeMs` | GUI 用 `disconnected / connecting / connected / stale` 描述传输。无会话显示 `idle`，外部游戏标为 `unmanaged`。连接断开不等同游戏退出 |
| 兼容性 | `build, compatibility, capabilities, stopLatched, lastError` | 分别表达磁盘预检、实际加载、初始化和事件覆盖。`supported / pending / unsupported / conflict` 等状态带稳定原因码 |
| 单项 | `id, category, requested, effective, params, appliedParams, reason, lastEventAt` | 期望、实际和事件是否出现分别显示。`Accepted` 显示“应用中”，`Applied` 才更新生效态，冲突保留原值 |
| 单项安全与恢复 | `requiredSafety, coverage, restoreStatus` | 依赖用功能 ID 表示。覆盖分“待核实 / 未覆盖 / 已覆盖 / 无影响”，恢复分“无需恢复 / 待恢复 / 已恢复 / 未完整恢复”。仅在证据充分时标记“无影响” |
| 界面临时量 | `draft, pendingRequestId, pendingRevision, activeSection, dialog` | 参数在本地校验、合并连续调整。每个功能至多一个在途写入。急停清除草稿和待发队列，迟到结果不能重新开启功能 |

会话显示顺序为 `preflight → loading → binding → waitingInit → ready → active`。部分能力受限显示 `degraded`，停止经过 `stopping` 进入 `inert`，游戏结束为 `exited`。即使局部降级也要显示每项实际状态。GUI 附带选择的游戏目录发生变化时，旧会话仍绑定原身份，只准查状态和关停，新目录预检结果不能覆盖旧会话。覆盖结论由宿主按当前构建及已复核的功能清单给出。界面分别显示覆盖结论和开关生效态，刷新状态不得覆盖用户草稿。

主窗口挂载后先订阅仅发给 `main` 的 `game-enhancement://state`，再取初始快照，避免订阅空窗。事件处理核对会话、代次和序号，换会话以当前 Rust 客户端确认的完整快照为准。旧会话事件直接丢弃。序号缺口、重新激活或断线恢复触发一次合并查询。切页不会重复订阅，窗口卸载时撤销监听、取消延时器，异步注册晚于卸载完成也要立即注销。浏览器 mock 可用显式模拟事件，真实 Tauri 监听依赖 `appWindow`。初次无会话时仅做轻量发现，不能阻塞现有 `snapshot → ready` 和更新自检。

## 3. Tauri 与 Rust 接口

### 3.1 命令表

在 `src-tauri/src/main.rs` 声明 `mod game_enhancement`，主窗口 Builder 独立 `manage` 一个 `GameEnhancementClient`，参照 `mirror::desktop::setup` 启动独立工作线程，在现有 `tauri::generate_handler!` 追加以下命令。每个命令都校验调用窗口为 `main`，从受管状态取得用户根和当前目标。`launcher::window` 的 handler 继续只暴露 `launch_session, task`。

| Tauri 命令 | 参数与职责 | 返回及附加限制 |
| --- | --- | --- |
| `game_enhancement_state` | 无参数。读取已保存意图、会话快照、安装与安全状态 | 返回完整视图。无游戏、无 DLL、未接管均为正常可显示状态，不自动加载 |
| `game_enhancement_preflight` | `refreshCache`。在后台只读检查当前磁盘安装、架构、构建和解析结果 | 返回兼容性、各阶段计数、原因和短摘要。重算只影响 Neo 自有缓存，不能强制通过校验 |
| `game_enhancement_save` | `installationId, expectedConfigRevision, patch`。白名单持久化下次加载偏好及允许的参数 | 返回已保存值和新 `configRevision`。切换目录或版本不符拒绝。不能保存修改或可选安全项的启用态 |
| `game_enhancement_apply` | `sessionId, epoch, requestId, expectedRevision, changes`。显式启用、关闭或调整当前会话的功能，含可选安全项 | 复核依赖后返回拒绝或受理。最终结果用同一请求 ID 和快照确认。未加载时提示下次经启动器启动 |
| `game_enhancement_pause` | `sessionId, epoch, requestId`。撤销所有正在生效的功能及待处理写入 | 返回清理状态，完成恢复检查并安全排空后回到 `ready`。后续用 `apply` 显式重新选择 |
| `game_enhancement_stop` | `sessionId`。优先置位已验证会话停止事件，再通知启动器 | 幂等。无须等普通任务、配置提交或旧 revision。区分已请求、已确认、无法确认和会话已结束 |
| `game_enhancement_clear_safety` | `installationId`。查看上次异常后显式解除下次启动锁定 | 需取得 `game.lock` 且确认无游戏。不得解除活动会话急停，不恢复修改，不删除故障摘要 |

前端在 `frontend/bridge.ts` 旁增加 `game-enhancement/bridge.ts`，封装直接的 `invoke<T>` 和定向事件监听，借鉴现有 `fontFaces` 及镜之种专用命令。无须扩展 `Action`、`titles` 或复用 `task(cancel)`。旧 `request` 的 `foreground` Promise 队列和 Rust `App.running` 可能被翻译等长任务占用。新命令使用专用有界请求队列与响应通道，急停不排在该队列内。

传输使用明确类型和 camelCase 字段，枚举与范围由 Rust 及 DLL 双重校验。错误统一返回 `code, stage, featureId?, retryable, message`，调用失败时 UI 也能读取最终状态。`message` 由固定原因码生成。排除可执行路径、PID、任意内存地址、脚本、原始输入、原始网络数据和凭据。使用 `src-tauri/capabilities/preferences.json` 已授予主窗口的事件监听与退订权限，不开放通用 shell、文件系统或进程插件。保持现有 CSP。

### 3.2 进程、启动与退出

`launcher::spawn()` 返回的是启动器 PID。游戏身份来自 `launcher::run` 中 `game.spawn()` 返回的实际子进程。两个 Neo 进程不能通过 Tauri `State`、静态变量或一个 WebView 共享实时状态。

| 时点 | 在现有流程中做什么 |
| --- | --- |
| 进入启动器 | 保留 `main.rs` 的 `-launcher %command%` 分支、`progress_window` 选择和 `launch_session` 的一次性参数消费。无窗口模式也能使用同一 Rust 会话管理器，不依赖 Vue 已启动 |
| `launcher.rs:69–96` | 保留 `lock_game`、`lang`、Steam 传入路径规范化比较、`packages::available`、`prepare`、额外参数、工作目录、`SteamAppId=1973530` 和 `j.check()`。只在真实启动且明确开启时，准备已校验的增强计划、停止对象与监听端。失败转普通启动 |
| `launcher.rs:97–106` | 取得子进程并登记 PID、创建时间、目标身份。继续按原约定报告“游戏运行中”和 100%，不把该进度当作 DLL 成功。会话线程独立处理加载、握手、心跳、控制与摘要，原线程保留 `child.wait()` 和游戏锁 |
| 游戏运行时 | 主 GUI 发现或重连这个启动器进程，查状态和急停不再申请 `game.lock`。`Launcher.vue` 仍每 200 ms 查 `task`。进度窗关闭在准备时取消、运行中隐藏。隐藏不销毁服务线程 |
| 游戏退出、等待报错或取消 | 使用作用域清理保证所有退出路径置停、撤票据、终止续租、限时收尾并归档结果。正常退出清除未清理标记。保留 `logs/session.json`、退出码处理、`crash_logs` 和现有诊断包逻辑。增强失败不篡改游戏退出码 |
| 主 GUI 隐藏、关闭或重启 | `preferences.ts` 仍先刷盘、等待部署，再调用 `mirror_hide` 或销毁窗口。隐藏到托盘保留控制连接，窗口失去交互前先暂停需确认的修改，再停用可选安全项。真正断开时启动器也执行同样的停用流程并按租约策略监管。页面离开不触发卸载 |
| Steam 直接启动、没有主 GUI | 启动器可独立执行已确认的显示偏好，急停快捷键可用才允许无人值守。稍后打开 Neo 能读回当前状态。绕过 Neo 启动器的游戏只显示未接管 |

`packages::game_running()` 和 `mirror::steam::processes()` 依据进程名判断运行情况，只适合作为阻止并发操作的提示。保持镜之种 `notify_game`、暂停托管、`--mirror-steam` 子进程与托盘逻辑不变，游戏增强不接触其账号或认证。`--self-test`、`--ui-smoke`、`--launcher-smoke`、`--launcher-fixture`、`--apply-signed-release` 和镜之种专用子进程都不能触发真实加载。

启动器在 `prepare` 之后复核本次计划与磁盘身份，在 `spawn` 前再检查一次取消标志。游戏增强只读游戏目录，不利用既有汉化部署步骤写入额外文件。`child.wait()` 返回前若工作线程异常，启动器仍须等待游戏并报告原退出结果。游戏结束后主动撤销管道发现端点，主窗口保留带时间的最终摘要，禁止凭 `logs/session.json` 重建控制权限。

### 3.3 配置和并发

沿用 `%APPDATA%\LCTA_ToolboxNeo` 下的 [架构第 6.3 节文件表](03-architecture.md)。新模块按需建目录，复用 `neo_engine::save/write` 的同目录原子替换。`storage::config` 读取已提交的游戏位置，编辑中的路径先交 `usePreferences.flush()`。避免把整个 `Config` 传给 DLL 或工作线程。

- GUI 是偏好唯一写者。读取当前版、验证补丁、比较 `configRevision`、原子保存应串行完成。设置保存失败保留旧版并显示失败。多个控件的草稿由单个写队列合并，避免关窗时丢失最后一次提交。
- 启动器是活动会话和异常记录写者。`game.lock` 保护游戏生命周期、更新与清除异常锁定。缓存用每键独立互斥和原子发布。不能持锁等待管道回复，心跳和停止不能被磁盘扫描阻塞。
- `main.rs` 的 `clear_cache` 目前只枚举下载、汉化、解包、资源包和部分下载目录。原生缓存仅由专属清理器处理。`launcher::diagnostics` 目前使用固定文件清单及大小限制。首版只纳入脱敏摘要，排除映射、管道消息及安全记录原件。
- 启动器按[架构第 6.3 节](03-architecture.md)限量记录开关变更、拒绝、故障、降级和恢复结果。日志、审计、错误详情、冒烟记录与导出诊断均不得写入账号、令牌、原始输入或请求正文。只从允许字段生成摘要，排除现场对象、原始异常和处理前后的字段值。

### 3.4 从功能目录到运行时

| 环节 | 责任与交付物 |
| --- | --- |
| 功能目录 | 每项登记稳定 ID、来源、分类、参数、依赖、事件、冲突、`stateAccess` 和 `reportImpact`。战斗数值、资源、单位状态和时间缩放逐项注明作用对象、线程、读写范围与恢复策略。对外仅暴露功能选项和状态 |
| 加载与解析 | 启动器校验构建并提供导出名绑定计划，游戏成员由宿主解析。宿主经唯一入口 `NeoGame_StartV1` 绑定 `il2cpp_*`，由 `HookRegistry` 注册初始化观测。满足就绪条件后，宿主才按类型和完整签名解析游戏方法的 `methodPointer` 与字段。预检成功不能替代运行时验证 |
| 注册与分发 | C API 入口、游戏方法原生入口及核验过关联关系的输入统计库导出统一由 `HookRegistry` 安装、共享和恢复。游戏上报构造与发送归入游戏方法。分发器提供有类型的事件和限定范围的状态访问，模块不持有入口地址 |
| 启停与故障 | `Apply` 的变更项仅包含功能 ID、目标开关状态与有界参数。宿主在提交前复核会话、代次、写权限及覆盖依赖。缺少必要安全项时拒绝修改，不自动开启依赖项。关闭或失效时先停关联写入，再按所有权恢复和退订。一次快照报告全部受影响功能，急停走独立路径 |

**参考材料的用途**　来源与证据范围见[参考实现与证据](01-source-analysis.md)第 2.3、4 节。

- 输入统计参考 LCTA 历史提交 `235750d`、`fdb28f1` 和移除记录 `8c2797c`。重新设计事件归属、统计一致性和异常恢复。将旧版“轮询覆盖用户选择”列为界面回归用例。
- 出网净化参考 `LimbusDecompile/SeedOfMirror-server` 的伪造逻辑与 `LimbusDecompile/mods` 相关模组，梳理统计与状态字段之间的约束及异常样例。以合成数据验证必要字段的规范化，不引入整包替换、参考项目运行时或网络代理。
- [自实现功能调研](05-self-features.md)中的控制面板候选和 B 站「巴士的终点站」视频分析所得功能按行为去重，排除与镜之种重叠部分。同一行为共用功能 ID 和事件订阅，涉及状态修改的纳入第 5.5 节。视频证据未补齐的候选保持待核实，不另设加载器、直接调用命令或专用钩子。

## 4. 原生构建、分发与更新

### 4.1 打包决定

**选 Rust `cdylib` 和编译时字节嵌入，成品仍为 `release/LCTA_ToolboxNeo.exe`。** 在同一 Rust 工具链下共享协议和参数校验，FFI、Windows 加载与 hook 后端集中隔离。DLL 不链接 Tauri、WebView、数据库、网络客户端或镜之种。hook 后端必须具有明确的 Windows x64 ABI 支持、可审计许可证和按入口独立撤销能力，优先静态链接，禁止进程级清钩。原生边界固定 C ABI 和版本化结构，禁止 Rust 内部对象跨 DLL 边界。

| 方案 | 好处 | 成本及结论 |
| --- | --- | --- |
| 内嵌 DLL，按内容释放 | 延续单 EXE、原签名清单、离线使用和整包回滚。EXE 与宿主版本同步 | 增加体积和一次磁盘写入，需要处理缓存锁、校验与安全软件拦截。首选 |
| 外置 DLL 或独立 sidecar | 单独调试、替换和定位文件较方便 | 当前更新器只校验一个二进制，冒烟只复制 EXE，外置需要多文件签名、原子升级和回滚。Tauri `externalBin` 面向可执行子程序，也不能直接解决 DLL 装载。保留作开发夹具 |
| 依赖游戏目录代理或现有模组加载 | 已装框架的环境可能省去引导 | 无框架首装不可用，易产生同名文件和版本冲突，与游戏目录只读目标不符 |

### 4.2 构建顺序

1. 根 `Cargo.toml` 现有成员为 `crates/engine`、`crates/cli`、`src-tauri`、`crates/translation`。建议增加协议库 `crates/game-enhancement`（包名 `neo-game-enhancement`）和 `native/game-enhancement`（包名 `neo-game-native`，库名 `neo_game_native`）。后者提供 Windows `cdylib`，核心逻辑可在库测试中独立运行。平台相关依赖按 `cfg(windows)` 隔离，两个游戏增强包都不成为 CLI 的依赖。
2. 保持 `rust-toolchain.toml` 中的 1.100.1、x64 MSVC 和现有 release 配置。复用工作区 `serde`、`serde_json`、`sha2`、`anyhow`、`tempfile`，明确 PE 读取、指令解码和 native hook 依赖的固定版本、许可证和传递依赖。`src-tauri/Cargo.toml` 已用 `windows-sys 0.61`，按所选实现补齐本机管道、身份与同步所需 feature。实现阶段同步更新 `Cargo.lock`，日常构建继续用 `--locked`。
3. 在 `build.ps1` 现有 `npm ci` 条件分支和 `npm run build` 后、`-Check` 的工作区测试**之前**，先执行 `cargo build --locked --release -p neo-game-native --target x86_64-pc-windows-msvc`。根目录取 `CARGO_TARGET_DIR` 或 `target`，显式目标的 DLL 位于 `<target>/x86_64-pc-windows-msvc/release/neo_game_native.dll`。桌面 EXE 仍走无显式 target 的现有路径。两种输出目录不能混用，非 x64 MSVC 桌面构建应报错。
4. 由脚本传递绝对路径 `NEO_GAME_NATIVE_DLL` 和显式桌面 feature `game-enhancement-embedded`，在 `finally` 恢复原环境。`src-tauri/build.rs` 保留 `tauri_build::build()`，对环境变量、DLL、兼容记录声明重建依赖。核验目标架构、文件大小、导出 `NeoGame_StartV1`、版本与依赖后，复制到 `OUT_DIR`，生成大小、SHA-256、宿主 ABI、协议及兼容记录版本。桌面 Rust 用 `include_bytes!` 内嵌，不经过前端 `dist` 或 Tauri bundler。禁止在 `build.rs` 内递归调用 Cargo。
5. `-Check` 对工作区测试启用 `--features lcta-neo/game-enhancement-embedded`，继续执行 `npm test`。正式桌面构建为 `cargo build --locked --release -p lcta-neo --features game-enhancement-embedded`，沿用复制及哈希步骤。脚本启用嵌入时，缺件、过期版本或架构不符即构建失败。开发者直接测试未启用 feature 的壳时返回 `native_unavailable`，发布冒烟必须拒绝该壳。
6. `.github/workflows/windows.yml` 已安装 Node 24、固定 Rust 和 Chromium，运行 `./build.ps1 -Check` 并上传一份 EXE。增加单文件冒烟与原生测试结果检查。若 CI 无可用交互桌面，保留无界面测试，把 WebView 冒烟列为 Windows 桌面发版前必测。`engine.yml` 继续只编译原有跨平台工具链，Linux CLI 无需原生制品。

### 4.3 释放、缓存和签名

首次明确加载时，启动器在 `cache/game-enhancement/native/<sha256>/` 内以当前用户权限创建临时文件，写入并同步后原子发布。检查目录、文件身份和重解析点，拒绝指向受管根外的目标。每次复用都验证完整摘要、长度、机器类型和 ABI。校验后保留禁止替换的读句柄至加载确认，复核实际加载模块身份。缓存损坏只允许用本 EXE 重建一次，文件被占、拒绝写入或保护软件阻止时跳过本次增强。禁止改写游戏目录、EXE 同级目录和第三方目录。

版本升级写新摘要目录。旧文件在持有 `game.lock`、无活跃引用且确认目录归属后再回收。留给当前和回退版本的缓存不得被通用清理误删。禁止从缓存发现并加载未由本 EXE 指定的 DLL。新版本偏好 schema 不能由旧程序静默回写。

- `src-tauri/src/update.rs:14–49` 对外层 manifest 使用 `deny_unknown_fields`，检查 Ed25519 签名、产品、`windows-x86_64`、HTTPS、长度和 SHA-256。保持格式，新增的 DLL 元数据只嵌在 EXE 中。最终 EXE 必须不超过 256 MiB。
- 若使用 Authenticode，先完成 DLL 的签名，再嵌入并完成 EXE 的签名，最后对**最终字节**运行 `tools/sign-release.ps1` 生成 `latest.json`。该脚本签的是更新清单，与 Windows 文件签名是两件事。生成清单后不能再改 EXE。
- 沿用 `update::schedule/apply` 的锁、`next.exe`、`previous.exe` 和临时 `APPDATA` 下 `--ui-smoke` 回滚检查。在该检查报 `ready` 前验证嵌入资源摘要和 ABI，不连接真实进程。校验失败不得写 `ui-ready.json`。更新时若游戏锁被占用，等游戏退出再安装。
- 发布前核对 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 的产品版本及锁文件，另记宿主 ABI、协议、基准和兼容记录版本。Neo 根许可证为 MIT，FL 根许可证为 CC BY-NC-SA 4.0。独立实现并复核第三方代码、名称基准、原生库和再分发条款，不复制 FL 源码、游戏二进制、映射、反编译树或训练器组件。

## 5. 测试与验收

### 5.1 离线自动化

| 层级与路径 | 方法 | 必须断言的结果 |
| --- | --- | --- |
| 协议和解析 `crates/game-enhancement/tests/` | 合成 PE、合成基准和固定时钟。覆盖标准导出、改名、部分同名、数量相等的重排、重复引用、节边界、伪指令、转发、共享地址、只换 UP、损坏缓存 | 结果可重复。等长重排不能仅凭计数通过。别名按入口归属和 ABI 处理。未知构建不调用，缓存不能提升可信度 |
| 原生单测 `native/game-enhancement/src/` | 假导出表、假 hook 后端和可控线程。逐阶段制造失败、重入、并发退订、队列溢出、关闭时在途回调、同一地址多个订阅者、外部入口变化 | 初始化仅一次，原函数每次恰好一次，逆序回滚仅涉及本宿主。未就绪主动调用计数为零，急停后不再分发，不能证明安全时保持常驻 |
| 成员与事件源 | 假类型树覆盖同名重载、共享实现、空入口、字段类型错误、关联库版本不符，以及直接调用没有经过 `il2cpp_runtime_invoke` 的情形 | 初始化前不查成员。方法可独立产生事件，字段只授予声明的访问权。同址只安装一次，多源不重复计数，歧义或冲突只隔离受影响项 |
| 状态访问与恢复 | 模拟战斗换代、对象销毁、越界写入、错线程、原值非默认、第三方改写、部分提交失败及写入中急停 | 无越权读写，过期对象不再访问。仅逆序恢复同代且仍归己的值，无法恢复时明确报告，停用不会再次执行已结算操作 |
| 安全与覆盖 | 合成输入统计和上报状态，覆盖重复与缺失、未登记字段、构造与发送证据不一致、依赖关闭、异常和规则版本变化 | 只处理必要统计或状态字段，未列字段不变。异常不提交部分结果，受影响的修改不能继续写入。缺行或过期证据不能通过最终复核 |
| 隐私与审计 | 用可搜索的合成标记代替账号、令牌、原始输入和请求正文，触发启停、拒绝、异常、降级与回滚 | 审计动作、原因和恢复结果齐全。日志、错误详情、诊断包、冒烟输出均无标记，不写入原始字段值 |
| Windows 原生集成 `native/game-enhancement/tests/` | 自有 x64 测试宿主和合成运行时，在隔离子进程中走真实 DLL 加载、启动入口、管道和停止。模拟框架引导阻塞、晚加载、宿主崩溃与启动器失联 | 机器类型或 ABI 不符拒绝。超时不试探调用、不二次加载。进程能正常退出，重连不重复注册。测试不依赖安装游戏 |
| Rust 会话与存储 `src-tauri/src/game_enhancement/tests.rs` | 仿 `acceptance.rs::fixture` 用临时根、假进程身份、模拟 IPC。测试两个 GUI 请求竞态、PID 复用、目录改变、断帧、超长帧、错误身份、旧序号、重复请求、心跳超时、急停后迟到成功 | 过期状态不覆盖新状态。其他窗口不能调用。持有游戏锁、前台任务或普通队列满时仍可急停。坏偏好保留原件。异常锁定阻止下一次自动加载 |
| 桌面回归 `src-tauri/src/{acceptance.rs,launcher.rs,update.rs}` | 覆盖启动器有窗与无窗共用流程、原生包缺失、禁用、启动失败、诊断脱敏、缓存替换与签名回退 | 游戏退出码、现有设置白名单、文本增强延后、Steam 参数、镜之种托管与签名更新行为不变。真实安装测试单列并默认忽略 |

集成测试若需要已构建的 DLL，构建脚本先准备并通过绝对路径传给夹具。`cargo test` 只编译测试目标时不能假定磁盘上存在最新的 cdylib。测试宿主和假运行时不进入正式 EXE，禁止在产品命令行开放任意 DLL 或目标选择。

### 5.2 Playwright

新增 `tests/game-enhancement.spec.ts`，仿 `tests/mirror.spec.ts` 的 `page.addInitScript` 和 `window.__TAURI_INTERNALS__.invoke`，按 `tests/titlebar.spec.ts` 模拟监听、退订和窗口标签。模拟器记录收到的命令及顺序，允许推送指定会话的状态。无需游戏或真实 DLL。

- 在 `tests/ui.spec.ts` 的导航巡检加入“游戏增强”和合法状态 mock。检查 1160×770、880×610 下的可见标题、三分区、滚动、侧栏、深浅主题、减少动画和键盘焦点。确认文本增强仍为页 3，镜之种仍可切回，任务中心、设置、隐藏工具页及启动器独立窗口正常。
- 覆盖无目录、未接管、无框架、框架等待、未知游戏版本、单项冲突和部分可用。点击刷新不加载宿主。调整游戏增强不触发 `execute('enhance')`、汉化包重建或供应商设置覆盖。
- 验证确认取消零写入，`Accepted` 不能提前亮为已生效，拒绝显示原因，参数越界不能提交。模拟乱序 ACK、旧会话迟到、重复切页、重启后偏好保留而修改关闭、刷新与消息竞态。
- 验证三个可选安全开关默认关闭，轮询不覆盖草稿，重连不重放写入。模拟覆盖不全、必要安全项关闭和恢复不完整，确认关联修改禁用且原因可见。单独关闭持续自检时，强制降级和独立急停仍可用。
- 让前台 `execute` 和普通控制请求长时间未返回，确认急停仍先发、未确认时持续告警，迟到的 `Applied` 无法解除锁定。切页、关窗、托盘隐藏与再连接均无重复监听。
- `playwright.config.ts` 现为单 worker、每例 35 秒、`127.0.0.1:4178` 严格端口。默认 Vite 开发服务，`NEO_TEST_DIST=1` 切换构建产物预览，`NEO_CHROME` 可指定浏览器。长等待用模拟时钟。保留原 `preferences`、`providers`、`titlebar`、`mirror`、`workflows` 和 `ui` 用例，按需给已有 mock 补齐新命令。

### 5.3 单 EXE 冒烟与发布复核

沿用 `tools/smoke.ps1` 的临时目录、隔离 `APPDATA`、只复制 EXE、每模式 30 秒超时、检查退出码和根目录仅有 EXE 与 `profile` 的约束。三种既有模式仍分别验证 `logs/self-test.json`、`logs/ui-ready.json` 和 `logs/session.json`。原 `--launcher-smoke` 启动 `--launcher-fixture`，绝不能进入真实游戏分支。

增加 `--game-enhancement-smoke`，在 `main.rs::start` 的 GUI 单实例锁之前分流，并纳入 `main` 的非交互错误处理。只在隔离用户根验证内嵌 DLL、释放与复用、缓存损坏重建、合成握手和急停，写 `logs/game-enhancement-smoke.json`。断言嵌入版本匹配、急停已确认、真实游戏加载次数为零、无同级 DLL。真实 DLL 回调和崩溃测试由原生夹具单独覆盖。

以下为**实施后**的 Windows 验收命令，本轮未运行构建或测试。

| 阶段 | 命令或检查 |
| --- | --- |
| 构建与全量回归 | `./build.ps1 -Check`，包括 `vue-tsc --noEmit`、Vite、工作区 release 测试、Playwright 和嵌入版 EXE |
| 前端产物复测 | 在已有 `dist` 的独立测试进程设 `NEO_TEST_DIST=1`，运行 `npm test -- tests/game-enhancement.spec.ts tests/ui.spec.ts` |
| 单文件验收 | `./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe`，检查四种模式及隔离目录 |
| 已签名产物 | `NEO_SIGNED` 指向同时包含最终 EXE 和 `latest.json` 的目录，运行 `cargo test --release --locked -p lcta-neo release_signature -- --ignored`，确认选中并通过该测试 |

### 5.4 后续实机验收，当前未执行

使用全新会话逐项记录两端版本、就绪证据、可用能力、事件次数、停用结果、崩溃与第三方功能是否正常。无框架与共存环境应分别准备，不通过修改当前游戏目录模拟。

| 场景 | 通过条件 |
| --- | --- |
| 无 PortableLethe / BepInEx，空缓存，分别从 Neo 和 Steam 启动 | 映射不依赖外部文件，能观察到实际初始化完成。相同游戏版本二次启动缓存重验成功，主 GUI 迟开也能连接 |
| PortableLethe 选择页停留至少 90 秒、取消、重启、原版及加载模组模式 | 就绪前主动 IL2CPP 调用与线程附着均为零。旧会话信号失效。就绪后非冲突能力正常，缺少可靠信号则明确跳过 |
| 仅 BepInEx、其他 hook 先装和后装、同址冲突 | 框架照常工作，无共享协议时冲突项禁用，其他项生效。停用后第三方继续运行 |
| 进入战斗、切波、跨回合、重放、断线重连、退出 | 对照可见行为逐源计数，核验两类原生入口的覆盖与去重。缺失或重复不能宣称支持。只记录汇总结果 |
| 状态写入与安全项联动 | 逐项核对作用对象、线程、开关、停用恢复及失效降级。按第 5.5 节记录覆盖证据，禁止用真实请求正文作验收附件 |
| 主窗口重开、启动器丢失、急停、游戏异常退出、更新失败 | 断线策略、会话锁定和回退符合架构。下一次可在增强关闭下正常运行。游戏和其他插件文件无 Neo 增强产生的修改 |

### 5.5 修改功能与出网净化的最终复核

以[需求第 5 节](00-requirements.md)为验收条件。收尾时从**完整功能目录**枚举全部修改项，逐项对照[功能矩阵](02-feature-matrix.md)和[自实现功能调研](05-self-features.md)的来源编号。默认关闭和组合启用的修改也须纳入。按“修改功能 → 可能影响的上报字段 → 对应净化项 → 是否覆盖”逐一核对。下表为待填模板，示例类别不能代替逐功能、逐字段的验证记录。

| 修改功能（稳定 ID） | 可能影响的上报字段 | 对应净化项 | 是否覆盖 | 构建、规则版本与验证证据 |
| --- | --- | --- | --- | --- |
| 战斗数值修改（按功能拆分） | 待核实数值及派生统计 | 待关联 | 待核实 | 待验证 |
| 资源修改（按功能拆分） | 待核实资源状态及变化统计 | 待关联 | 待核实 | 待验证 |
| 单位状态修改（按功能拆分） | 待核实单位状态及汇总统计 | 待关联 | 待核实 | 待验证 |
| 时间缩放（按功能拆分） | 待核实时长及时间相关统计 | 待关联 | 待核实 | 待验证 |

1. 对照 `stateAccess` 与 `reportImpact`，逐项列出直接影响和间接派生字段。一个功能影响多个字段或多个上报场景时分行记录，多个功能影响同一字段时补组合验证。只记字段标识和用例编号，不附原始值或请求。
2. 逐行核对上报构造、发送两处证据与必要字段清单，补齐正常、异常回滚、停用后残留影响和依赖失效用例。输入统计一致性检查不能替代出网复核。证据齐全且用例通过才记“已覆盖”。确定存在缺口记“未覆盖”，信息不足记“待核实”，证明没有影响才记“无影响”。
3. 从功能目录反查缺行，从字段清单反查缺失的净化项。仅当**所有修改功能均已登记、所有受影响字段均已覆盖、无影响项均有依据**时通过最终复核。缺行、未覆盖或待核实都阻止对应修改启用，不能宣称整体覆盖。构建、功能行为、字段契约或净化规则变更后，受影响的结论失效并重新验证。

## 6. 建议目录和首批文件

以下按落地顺序列出建议路径。花括号表示同一目录下的多个文件。优先交付无游戏可验收的页面、状态与模拟宿主，再接入受控原生加载。

| 批次 | 路径 | 责任 |
| --- | --- | --- |
| A · 新增 | `crates/game-enhancement/Cargo.toml`、`crates/game-enhancement/src/{lib.rs,protocol.rs,model.rs,catalog.rs}` | 共享消息、版本、功能来源、状态访问与上报影响声明、参数边界和错误码，保持与 Tauri 无关 |
| A · 新增 | `frontend/game-enhancement/{GameEnhancementPage.vue,FeatureControl.vue,bridge.ts,types.ts,useGameEnhancement.ts}` | 页面、公共控件、命令、消息类型和状态合并。专有样式先放组件内 |
| A · 新增 | `src-tauri/src/game_enhancement/{mod.rs,commands.rs,client.rs,store.rs,tests.rs}` | Tauri 命令、会话客户端、偏好与安全记录、离线模拟 |
| A · 修改 | `frontend/App.vue`、`frontend/preferences.ts`、`src-tauri/src/main.rs`、`src-tauri/Cargo.toml`、`Cargo.toml`、`Cargo.lock` | 导航和标题栏、关闭前等待独立保存、主窗口注册、工作区成员 |
| A · 测试 | `tests/game-enhancement.spec.ts`、`tests/ui.spec.ts`、`crates/game-enhancement/tests/protocol.rs` | 先固定契约、状态流和页面回归 |
| B · 新增 | `crates/game-enhancement/src/{identity.rs,resolver.rs,compatibility.rs}`、`crates/game-enhancement/data/{api-contract.json,builds.json}`、`crates/game-enhancement/tests/resolver.rs` | 只读 PE 与有序基准、已复核构建、合成样本。未审定时支持表可为空 |
| B · 新增 | `src-tauri/src/game_enhancement/{session.rs,ipc.rs,preflight.rs,payload.rs,loader.rs,smoke.rs}` | 启动器会话、双管道与急停、独立预检、嵌入包、限定加载适配器及隔离冒烟 |
| B · 新增 | `native/game-enhancement/Cargo.toml`、`native/game-enhancement/src/{lib.rs,entry.rs,bindings.rs,members.rs,readiness.rs,hooks.rs,events.rs,state.rs,features.rs,safety.rs,control.rs}` | 唯一入口、两阶段绑定、就绪判定、统一注册与分发、有界状态访问、安全依赖与控制线程 |
| B · 测试 | `native/game-enhancement/tests/{host.rs,coexistence.rs,state.rs,coverage.rs}`、`native/game-enhancement/tests/support/mod.rs` | 自有测试宿主和模拟框架，成员解析、读写恢复、安全覆盖、冲突与退出回归 |
| B · 修改 | `src-tauri/src/launcher.rs`、`src-tauri/src/main.rs`、`src-tauri/build.rs`、`build.ps1`、`tools/smoke.ps1`、`.github/workflows/windows.yml` 及工作区清单和锁文件 | 两种启动方式、嵌入检查、隔离自检、打包和发布门槛 |

`frontend/Enhance.vue`、`src-tauri/src/enhancements.rs`、`settings.rs` 的文本增强链、`crates/engine/src/storage.rs` 的共享配置和 `mirror/` 保持原职责。只有通用能力确有缺口时再改相应模块。第一批完成的判据为页面能准确显示模拟会话、操作能收到可核对的状态、急停独立可达、原有功能通过回归。正式启用须具备运行时就绪、共存和事件覆盖证据。修改类还须满足第 5.5 节的逐项复核条件。
