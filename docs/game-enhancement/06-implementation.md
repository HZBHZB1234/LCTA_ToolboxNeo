# 游戏增强实现说明

**P3 离线演练和实机阻塞见第 7 节及 [P3 报告](11-p3-report.md)；P3 实机修改的接入、逐项影响面和未验证项见第 8 节及 [P3 实机报告](11-p3-real-report.md)；P4（P3 实机修改后的「安全」类功能：输入统计一致性、出网净化、面板安全）见第 9 节、[P4 报告](12-p4-report.md) 与 [覆盖基线](07-security-coverage.md)。** 第 1–5 节记录 P1、P1b 交付时的状态。P2 的真实许可入口、显示回调和按项回执见第 6 节及 [P2 完成报告](10-p2-report.md)。历史章节中的目录数量、速度范围和“尚无前端开关”等描述仅适用于当时版本。

## P1 与 P1b 基线

适用版本为 Neo 0.6.0，目标为 Windows x64 MSVC。相关材料包括 [需求](00-requirements.md)、[运行时提案](03-architecture.md)、[接入提案](04-integration.md) 与 [本轮完成报告](07-p1-report.md)。

**可验证的范围是工具箱自有的离线演练。** 桌面端可以查看游戏进程提示、安装文件和框架目录。单独点击“开始离线演练”，才会创建测试用子进程。实际加载的 DLL 使用内置模拟函数。游戏进程未连接，游戏安装目录不接收任何增强文件。演练不改变游戏、输入、统计或网络通信。

## 1. 从页面开始

1. 打开主窗口的“游戏增强”。“检查环境”会核对本程序内嵌组件摘要并重新读状态。标题栏刷新只重读状态。这两个动作都不会启动演练或游戏。目录不完整时可以前往设置。
2. “增强”可试改显示精度和震动幅度。点“保存偏好”写本地文件，点“应用到演练”只改变本次模拟配置。示例百分比是界面样例。未保存的草稿可跨页保留，关窗后丢弃。
3. 点击“开始离线演练”。看到“演练就绪”后可手动应用显示偏好、开启“面板自检”。此时“修改”区可确认切换模拟速度。这个参数只写入模拟状态，不改变时钟。关闭自检时若需要复位，弹窗会同时说明两项变化。
4. “全部停用”将本次演练选项恢复为默认值，宿主仍在。点击“紧急关闭”锁定会话并结束演练子进程。确认前显示等待状态，超时后可重试。离开页面后标题栏保留急停按钮。关闭主窗口时请求停用，并等待已发起的偏好保存。
5. “功能目录”可按编号、名称、分类或自实现来源查找。目录共收录 02 的 S01–S11、E01–E12、M01–M25、X01–X06，以及 05 的 A01–A35。共 89 条**来源记录**，有同义项和待定项。A01、A02、A33 按面板表现归到增强，A13、A35 作为待定及历史记录归到修改。自实现是来源筛选，可跨三个分区。05 未核实的视频没有虚构条目。目录本身没有执行权限。

### 浏览器预览

在仓库根目录运行 `npm run dev`。使用 Vite 输出的本机地址，通常为 `http://127.0.0.1:5173`，附加下列后缀。浏览器模拟不写桌面配置，刷新浏览器会重置模拟状态。

| 后缀 | 预期显示 |
| --- | --- |
| `/#game-enhancement` | 游戏未运行 |
| `/?state=unmanaged#game-enhancement` | 未注入 |
| `/?state=injected#game-enhancement` | 已注入，并标明“浏览器模拟” |
| `/?state=fault#game-enhancement` | 异常 |

开发模拟器只在 Vite 开发环境、指定哈希且没有 Tauri 桥时导入。正式桌面端不会根据 URL 声称已注入。生产构建的浏览器回归由 Playwright 提供测试桥。

## 2. 模块与通信

```text
App.vue 页 9 ── 独立 Tauri 命令 ── 主窗口 Client
                                      ├─ 检查文件、进程名、读写显示偏好
                                      └─ Session 监管线程
                                             │ 私有标准输入 / 输出管道
                                   本 EXE --game-enhancement-host
                                             │ 进程内 C ABI
                                   neo_game_native.dll
                                             └─ 模拟注册表、事件总线、配置状态
```

- `crates/game-enhancement` 定义版本、帧、快照、参数及 C ABI。控制协议每帧由四字节小端长度和 UTF-8 JSON 构成，正文限制 1–65536 字节。拒绝未知字段、跨会话消息、错误 ABI、序号跳变和旧写入。每次演练使用新的 UUID。帧序号和生效配置版本是两个独立的 32 位计数。
- `native/game-enhancement` 是 Rust cdylib。唯一导出入口 `NeoGame_StartV1` 按值接收结构长度、ABI 与离线实例号，返回可选的同步分发函数。不会传递 Rust 对象或跨边界释放堆内存。入口和分发函数都隔离 Rust panic。同一实例重复初始化可复用，停用后拒绝再次启用。
- `runtime.rs` 用两个内置回调和两份合成名称契约验证初始化与事件顺序。未知版本、重排、混合、重复、缺项都拒绝。这里没有读取真实导出表。注册失败逆序释放已登记项。原回调只执行一次，随后分发就绪、模拟节拍、配置提交、停止等事件。自检发现模拟入口不再归本宿主时关闭分发，放弃恢复他人持有的槽。没有注册游戏 hook。
- `src-tauri/src/game_enhancement/host.rs` 在自有子进程内校验文件并加载 DLL。只接受有效 Hello 开始会话。读端断开或 3 秒未收到新帧时进入停止路径。分发同步返回，DLL 未创建常驻线程。退出前撤回本地订阅，再由宿主释放库句柄。
- `session.rs` 管理独立子进程和回执。握手最多等待 8 秒，普通回执和急停最多各等待 2 秒，空闲时约每秒续租。普通待发队列容量为 1。急停直接把会话设为 stopping，监管线程在等待普通回执期间每 20 毫秒检查一次，跳过排队任务。停止帧仍使用同一条私有管道。收不到确认时标为异常，只回收本次创建的演练子进程。不会结束游戏进程。
- `frontend/game-enhancement/useGameEnhancement.ts` 在 App 作用域维护草稿、偏好、最终回执和急停标记。演练期间每 500 毫秒查询内存快照，不重复扫描进程。安装与进程提示在进入页面或手动刷新时更新。旧会话、旧序号、急停后的迟到成功不得重新点亮控件。导航页码沿用 0–8，镜之种仍为 5，新增页为 9。

### 实际命令

所有命令以 `game_enhancement_` 开头，仅主窗口可调用。命令不接受外部进程、DLL 路径或地址。前端参数采用 camelCase。失败显示中文错误。普通应用命令等待最终快照，独立于 `execute` 和文本增强任务。

| 后缀 | 输入 | 结果 |
| --- | --- | --- |
| `state` | 无 | 文件存在性、进程名提示、框架痕迹、嵌入标志、独立偏好与会话快照 |
| `preflight` | 无 | 另核对内嵌 DLL 的 SHA-256 |
| `session` | 无 | 只读当前演练快照或空值 |
| `save` | installationId、expectedConfigRevision、display | 仅保存 precise 布尔值和 shake 0–100 的整数 |
| `preview` | 无 | 新演练初始快照，忙时拒绝重复启动 |
| `apply` | change 含 sessionId、expectedRevision、options、confirmed | 原子应用整组演练选项。pace 仅接受 1–3，提高或切换非默认档需要确认和自检 |
| `pause` | sessionId、expectedRevision | 恢复默认演练选项 |
| `stop` | sessionId | 立即标记停止，后续查询 inert 或 fault |

### 与 03、04 的差异

P1 没有在启动器或第三方进程创建会话，也未提供实机绑定、进程注入、实机拦截、联网数据处理或反检测能力。PortableLethe 与 BepInEx 的目录只作为安装痕迹。无框架与共存环境的实机兼容性均未验证。无需 PortableLethe 映射、外部插件或游戏样本即可运行全部演练。

本轮在保留上述离线演练与浏览器预览的前提下，新增了**显式同意后的真实宿主基础设施**（不改动离线路径的默认行为）：

- `crates/game-enhancement` 解析本机 `GameAssembly.dll` / `UnityPlayer.dll` 的 PE32+ 导出与引用，按 234 个规范名生成有序 LEA 映射，并只对本机已审计的构建摘要标记为可调用；未知构建保持 `Unknown` 并拒绝真实加载。
- `native/game-enhancement` 新增 `NeoGame_AttachV1` 入口、导出绑定校验、初始化观测钩子与就绪闸门、真实 x64 detour/trampoline 注册表、成员解析、带恢复记录的有界状态读写、事件能力表和命名管道/独立急停事件控制线程；`NeoGame_StartV1` 与模拟运行时保留。
- 桌面端新增受限远程加载（仅针对本次启动的 `LimbusCompany.exe` 的进程身份，校验 PID、创建时间、规范镜像路径）、`CreateRemoteThread` 调用 `LoadLibraryW` 与 `NeoGame_AttachV1`、命名管道监督、心跳/租约、独立急停事件和状态文件。真实加载默认关闭，仅在用户通过 `game_enhancement_real_consent(enabled=true)` 明确启用后由启动器尝试；未启用时不会打开游戏进程。

仍不包含具体游戏功能（未注册任何真实游戏事件功能、未改写游戏数据或联网/反检测能力）。真实路径的实机验收均未完成，见第 5 节。控制面仍以工具箱自有子进程的继承管道服务离线演练；真实会话另外使用 DLL 侧的命名管道和独立急停事件，页面用状态文件轮询展示。没有系统热键、跨重启接管、自动加载、清除下次启动锁定的命令或持久化游戏会话。

## 3. 原生构建与发布检查

在 Windows x64 的仓库根目录使用 PowerShell，安装 MSVC C++ 构建工具、Windows SDK、仓库指定的 Rust 工具链和 Node。仓库有锁文件，原生组件没有新增外部 hook 库。

```powershell
./native/game-enhancement/build.ps1 -Check
npm run build
./build.ps1 -Check
./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe
```

原生脚本执行 `cargo build --locked --release -p neo-game-native --target x86_64-pc-windows-msvc`。产物位于 `<target>/x86_64-pc-windows-msvc/release/neo_game_native.dll`。默认根为 `target`，可经 `CARGO_TARGET_DIR` 更改。单独运行原生脚本不会更新桌面程序。

根脚本在前端构建之后、工作区测试之前编译 DLL，临时设置绝对路径 `NEO_GAME_NATIVE_DLL`。构建脚本检查文件大小、PE32+、AMD64、DLL 标记和 V1 入口名称字节，计算 SHA-256，复制到 OUT_DIR。名称字节检查不能证明导出或 ABI 可用，冒烟负责真实加载与握手。启用 `game-enhancement-embedded` 后，最终只分发一份 EXE。直接构建未启用此 feature 的开发壳时，页面会标注演练组件不可用。

```powershell
cargo test --workspace --release --locked
npm test -- tests/game-enhancement.spec.ts tests/ui.spec.ts
$env:NEO_TEST_DIST = '1'
try { npm test -- tests/game-enhancement.spec.ts tests/ui.spec.ts }
finally { Remove-Item Env:NEO_TEST_DIST }
```

若 Playwright 没有匹配的浏览器，可通过 `NEO_CHROME` 指定已安装 Chromium 的可执行文件。开发环境专用预览测试在 dist 模式下自动跳过。原生单测、桌面单测和 Playwright 均不要求运行游戏。

## 4. 调试与故障定位

用户数据根沿用 `%APPDATA%\LCTA_ToolboxNeo`。在临时数据根下运行冒烟，可避免影响日常偏好。

| 相对路径 | 用途 |
| --- | --- |
| `database/game-enhancement/<installationId>/preferences.json` | 按已提交游戏目录的规范化文本摘要分开保存。schema 为 1。使用同目录临时文件原子替换。损坏、未知版本、旧修订均保留原文件 |
| `cache/game-enhancement/native/<sha256>/neo_game_native.dll` | 每次加载前按嵌入字节复核，检查重解析点，保持只读共享句柄。损坏时只重建一次 |
| `logs/game-enhancement/offline.log` | 时间和动作摘要。超过 64 KiB 后轮转到 previous.log。无控制帧、路径、令牌或业务字段 |
| `database/game-enhancement/<installationId>/real-consent.json` | 按安装区分、默认关闭的真实会话许可。schema 为 1；损坏文件保留且不视为已启用 |
| `database/game-enhancement/real-control.json` | 主窗口到启动器监督线程的瞬时控制文件（应用/暂停/停止请求），读取后即删除 |
| `logs/game-enhancement/real-session.json` | 真实会话状态文件（阶段、修订、事件计数、错误码与最近一次控制请求结果）。无 PID、路径或业务字段 |
| `cache/game-enhancement/exports/` | 真实导出解析缓存；仅写入已审计且支持的构建，加载时校验摘要与映射结构 |
| `logs/game-enhancement-smoke.json` | 单文件冒烟的 abi、events、restored、stopped（仍只描述离线演练） |
| `logs/test-error.txt` | 桌面非交互冒烟失败时的错误提示 |

定位连接故障先查嵌入标志、缓存校验和离线日志，再用 `./tools/smoke.ps1` 复测。该脚本只复制 EXE，原有启动器冒烟仍走 fixture。新模式在专用临时目录验证缓存损坏重建，在独立子进程验证加载、应用、过期写入、暂停及急停。若界面显示急停未确认，不能据此认定恢复成功。

真实会话的排查以 `logs/game-enhancement/real-session.json` 的 `phase`、`error`、`stage` 和 `attachCode` 为主：`native_unavailable` 表示构建未嵌入宿主；`build_unknown`/导出解析失败表示没有可信映射；`identity_*` 表示进程身份校验失败；`load_library_*`/`attach_rejected` 表示远程装载阶段失败；`handshake_*`/`heartbeat_*`/`lease_expired` 表示管道与租约阶段失败。`init_unobserved` 表示在超时内未观测到 `il2cpp_init` 返回，此时宿主不会调用 `il2cpp_*`。真实许可默认关闭，可在设置或命令层用 `game_enhancement_real_consent` 切换；本轮前端未添加对应开关。

若调整模拟接口，先在共享库和 DLL 双端同步变更 ABI 及参数校验，再补充名称契约的正反例和会话回归。重新构建完整 EXE，用新摘要目录加载，并检查旧版本或损坏包不会被误用。没有游戏版本适配记录，也没有针对游戏更新的自动解析回退。

## 5. 真实宿主基础设施与实机未验证清单

2026-12-30 的[接入阻塞报告](08-native-host-report.md)记录了当时的范围。本轮已补齐下列可离线验证的基础设施；**未启动游戏，未修改游戏安装目录或参考目录，未提交 Git**。因此实机验收仍然全部待定，`logs/game-enhancement-smoke.json` 中的 `ready`、`events`、`restored` 仍只描述工具箱自有子进程与模拟状态。

已实现并有合成/进程内测试覆盖：

- PE32+ 解析、234 个规范名的标准直通/有序 LEA 映射、配对与规范摘要、本机已审计构建记录、拒绝未知构建、缓存写入与损坏/变更校验。
- `NeoGame_AttachV1` 参数与 ABI 校验、`GetProcAddress` 导出/可执行/非转发校验、init 钩子与就绪闸门（观测到返回前不调用 `il2cpp_*`）、模拟 API 下的零调用与超时用例、真实 detour/trampoline 注册表（安装、恢复、冲突/未知字节、重入、多订阅、并发、panic 隔离）、成员精确匹配与混淆适配（构建绑定别名快速路径 + 结构定位主回退，见第 10 节与 [13 号报告](13-mapping-report.md)）、状态读写/恢复注册表、事件能力表（未证事件保持 `unsupported`）。
- 原生侧控制线程的命名管道握手、快照、应用/暂停/停止、心跳、租约过期、独立急停事件（使用假 API 与控制线程测试）；桌面侧进程身份校验、受限远程装载（真实子进程 ping.exe 验证 LoadLibraryW 成功、`NeoGame_AttachV1` 因无 GameAssembly 返回 `gameassembly_missing`）、状态/许可/控制文件测试与无游戏文件时的监督失败路径。

以下事项仍未验证，清单保持未勾选：

- [ ] **真实游戏进程加载与会话隔离**　对真实 `LimbusCompany.exe` 的挂起/恢复、远程 `LoadLibraryW`、`NeoGame_AttachV1` 调用、命名管道握手、心跳、租约、急停确认、失联与正常退出。当前只在 `ping.exe` 这类非游戏进程验证了远程装载到 `AttachV1` 返回错误码的路径，未验证游戏进程内成功附着。
- [ ] **初始化时序**　真实 `il2cpp_init` / `il2cpp_init_utf16` 的调用时机、重入、返回失败、启动页停留、取消与重启，以及 `shutdown` 钩子。就绪闸门只在假 API 函数上验证了“返回前零调用”，不能证明真实引擎的初始化阶段划分。
- [ ] **构建与运行时**　本机样本（GA/UP 摘要与映射）只完成了离线解析验证；其他游戏版本、更新后的导出变化、真实加载模块的内存映像与磁盘文件一致性、成员解析/重载/线程附加、真实对象的读写边界均未验证。未知构建按设计拒绝，未提供自动回退。
- [ ] **共存与停用**　无框架、PortableLethe、BepInEx 各环境中的真实冲突处理、在途回调、停用、恢复与进程退出。钩子冲突检测只在合成字节上验证。
- [ ] **事件覆盖**　除初始化返回、就绪探测、配置提交、停止等宿主自有事件外，场景、战斗、回合等事件没有真实来源，保持 `unsupported`；没有真实游戏事件顺序、重复或缺失数据。
- [ ] **拦截 ABI 与状态访问范围**　当前 detour 只支持 Win64 下最多 4 个整数/指针参数且返回整数/void 的函数，浮点/结构体/栈参数未支持也未验证真实函数签名；状态访问只在合成内存缓冲区上验证。
- [ ] **界面与真实控制链路**　后端 `View` 已带 `real` 与 `realEnabled` 字段并保留离线快照，但前端尚未暴露真实许可开关，也未在真实游戏上验证经控制文件的应用/暂停及经状态文件的刷新；打包 EXE 的冒烟仍只覆盖离线路径。

## 6. P2 功能进度与限制

2026-12-30 · 0.6.0 · 编译和离线测试范围。下表的“已实现”指有从面板到实际回调的代码，或功能本身完全属于 Neo。没有一项经过游戏内验收。“部分实现”列明未完成的行为。02 矩阵共有 12 个增强编号，另按 05 最终清单补列 7 个来源编号，同义功能共用事件。

### 使用和回读

1. 嵌入版主窗口的“游戏增强”可勾选“允许下次加载”，按游戏目录保存，默认关闭。需经现有启动器建立新会话。撤销许可不会立刻结束已连接会话。没有可信构建、没有观察到初始化返回或没有运行时能力时，保留拒绝或等待状态。
2. E01、E02 沿用显示偏好草稿，保存和应用分别操作。震动开关在 0% 和 100% 间切换，滑块可细调。其它游戏显示开关直接提交本次会话，默认全关。缩放锁和百分比互斥。演练只接受原两项显示设置和原演练自检、速度参数。真实链路拒绝演练变速和自检。
3. 配置回执与实际命中分开。每次应用重新登记当前组合，错误码和命中数按修订重新计数。某项失败仅移除它的新订阅，其他项仍可使用。查看“功能日志”及各项提示。失去入口、程序集、域、签名、字段、线程或显示事件时不要推断已生效。颜色、文本和地图以原窗口显示为准。
4. “全部停用”清空参数和只读数据，游戏仍由启动器监管。“紧急关闭”停用本次宿主，P1b 保留常驻透传。更改安装目录后只准停用旧会话。E12、B15 为页面本地功能，可直接使用，离开页面撤销外观预览。
5. 桌面端轮询间隔 500 ms，宿主心跳约 800 ms。主窗口只消费配对会话和序号的快照。快速移过的悬停可能看不到。真实会话日志含选项、功能编号、命中数和固定错误码。面板显示数据单独放在用户数据根的 `cache/game-enhancement/live-panel.json`，正常停用或无内容时删除，意外中止可能留有上一帧。活动状态超过 5.5 秒无更新拒绝显示。导出单位为用户点击触发的本地 JSON 下载。

### 矩阵逐项

| 编号 | 状态 | 入口、默认值与实现边界 | 离线测试与仍需核对的事项 |
|---|---|---|---|
| E01 精准胜率 | 已实现 | UITextMaker.GetSuccessRateToText 原调用后格式化 0–1 到一位小数，异常输入沿用原文本 | e01_bounds_and_original、浮点回调端到端。待测翻译覆盖、溢出与动态文本刷新 |
| E02 减弱震动 | 已实现 | 三个 CamShake 入口只在原调用期间按比例调整 strength，默认 100% | e02_scope_and_third_party 测还原和第三方接管。待逐一测普通、细节、旋转及演出时序 |
| E03 锁定技能缩放 | 已实现（限定角色特写） | BattleCamManager.Zoom 内用当前战斗或拼点默认值，覆盖角色独立特写，保留焦点和平移 | e03_lock 和页面互斥测试。未覆盖绕开该函数的独立时间轴 |
| E04 比例缩放 | 已实现（同 E03 范围） | 0–150%，启用初值 60%，100% 恒等，处理直接 FOV 和变焦值 | e04_amplitude，待测 V1、V2、过渡混合、锁定切换及场景重入 |
| E05 合成悬停 | 已实现（Neo 面板） | UISlot 指针事件，合成基类含 Owned、Table、Combinable，另读 Confirm。按等级取本地化说明，失败显示缺失；5 秒过期 | e05_empty_and_level。待测各子类是否走基类回调、复用空槽及升级文案 |
| E06 商店悬停 | 已实现（Neo 面板） | 由 UIButton 向父级取商品槽，过滤非饰品与已售。无购买调用，不要求先开合成页 | e06_sold_and_expiry。待测首进、售罄、换页和退出；悬停中途刷新仍可能短时显示旧值 |
| E07 战斗界面分组显隐 | **未实现** | 未证实操作、状态、拼点、总伤害、边框五组的渲染节点和点击边界。整组透明仍可接收点击，禁用物体会改变操作。控件禁用，宿主拒绝 | 合成回调测试验证拒绝不影响 E01。需逐组渲染归属、重建事件、交互和恢复证据 |
| E08 Auto 帧率解限 | 已实现（降级：仅帧率目标） | FixedUpdate 最快每 250 ms 核对场景、设置档位 2 和当前目标值；当前 12-24 构建 `QualitySettings` 只有 `vSyncCount` setter、无 getter，故只保存/恢复 `Application.targetFrameRate`（`-1` 解限），垂直同步保持原状不猜测恢复值；与游戏/其他插件冲突时返回 `fps_conflict` | e08_index_not_rate、e08_release_only_owned_rate。垂直同步开启时可能仍被 cap（文档化降级）。手动档、切场及冲突待测。引擎不再回调时可能无法还原 |
| E09 单位查看 | 已实现（选中单位） | 进入单位详情读取实例、阵营、生命与理智，标注采样年龄，支持导出，关闭、换场或 6 秒清理 | e09_a16_visible_card_expires 和前端导出链接。未做全体轮询，待测未知阵营和 WebView 下载 |
| E10 RPG 标注 | 部分实现 | 可见交互特效结合 Renderer 与父物体类型，宝箱、出入口、机关与标识、其他、NPC 五类筛选；Neo 面板显示坐标 | e10_categories。未覆盖无特效的地面物品和完整 NPC 子类；需实测多相机可见性、刷新及楼层边界 |
| E11 RPG 小地图 | 部分实现 | 只绘玩家与可见标记的相对位置，标记约 650 ms 失效，退出 HUD 清空 | e11_bounds_and_b14_exit。TileMapDataRuntime 可访问全图，尚无可靠可见地形或已探索格判据，未画楼层几何。需核对坐标轴和楼层切换 |
| E12 Neo 外观 | 已实现 | 自有松林配色，跟随深浅模式，取消或离页撤销，不写游戏或第三方目录 | Playwright 主题开关和离页回退，待测桌面外观 |

### 05 自实现增强来源

| 编号 | 状态与证据 | 未完成部分或验证条件 |
|---|---|---|
| A15 | 部分实现。BattleUIRoot.UpdateTurnCount 回合和独立功能状态，a15_a26_scene_clear | 未确认完整进出战斗事件，未读取修改类倍率、无敌等状态 |
| A16 | 部分实现。E09 的选中详情另读护盾和原始速度，e09_a16_visible_card_expires | 未实现多单位持续更新，需要可见单位生命周期和刷新凭据 |
| A22 | 部分实现。按 BuffInfo 所属单位、名称汇总当前详情层数和回合，a22_change_owner | 同名合并，最多 32 项，尚未核实详情以外刷新、清除与翻页 |
| A23 | 已实现。运行时枚举 BUFF_UNIQUE_KEYWORD，ASCII 名称不区分大小写，查询最多 32 字符，最多 60 条，Esc 失焦，a23_ascii | 需核对新版枚举命名和检索结果，未附带旧词表 |
| A26 | 部分实现。InventoryUIScrollItem.SetData 的 ID 和已显示数字，最多 128 件，a15_a26_scene_clear | 仅浏览过的条目。未验证完整背包、关闭后重入和本地化数量格式，未重复镜之种余额功能 |
| B14 | 部分实现。RPG HUD 读取当前角色生命和精神，e11_bounds_and_b14_exit | 未核实背包、攻击定义统计的只读关联来源，未生成物品变更计数。需可见数值与来源样本 |
| B15 | 已实现手动估算。周进度、上限、参考收益，按剩余量除以参考值向上取整；Playwright 含零收益 | 不读取账号。488/1000、参考 230 得 3 局，视频约 2 局并不能覆盖剩余 512 |

### 共用限制

- 测试只覆盖离线逻辑、假 API、进程内测试函数和浏览器桥。未验证真实成员名、重命名映射、ABI、虚方法/内联、参考导出树与本机样本一致性。宿主仍可能因错过初始化、入口不对齐或冲突而未连接。没有自动重试或强制接管。
- 不依赖 PortableLethe 或 BepInEx。仍待无框架、仅 BepInEx、PortableLethe 各模式、已有同类插件的启动、重复绑定、急停和退出验收。对齐比较交换不等于在途线程已排空。域变化、原调用异常中断、第三方接管、场景销毁时不能保证完整恢复。E08 单次等待恢复最多 450 ms，停止路径会再复查，出现 restore_incomplete 时不得视作已恢复。
- E01 返回的文本在游戏下次刷新后才变化。E02–E04 恢复的是调用期间的字段，已经开始的表现可能继续。E05–E06 选择外部展示是因为 EgoGiftTooltip.Open 会设置 EventSystem 选中对象。未验证任何真实对局差异、网络上报覆盖或账号安全。

## 10 P1c 混淆适配与当前构建签名修复（未实机验收）

2026-12-31 · 详见 [13 混淆适配与签名修复报告](13-mapping-report.md)，分析依据 [14 局部混淆分析](14-obfuscation-analysis.md)

**本轮按 `dispatch/p1c-impl.md` 与用户补充实现；未启动游戏，未修改游戏/参考目录，未提交 Git。** 全部结果以 12-24 metadata 静态对照与假 API 测试为依据。

### 设计要点

- **不读外部映射**：`DeobfuscationMap.csv.gz` 与 PortableLethe `mapping-v1` 左列是 interop 占位名，不是原生名；运行时只使用内嵌数据，不依赖 BepInEx/PortableLethe。
- **结构化定位为主路径**：`MemberResolver` 精确规范名失败后，先尝试构建绑定别名表（仅当 `RealSession` 传入的 GA SHA-256 匹配时，快速路径），再尝试 `data/structural.json` 的结构提示：在目标程序集镜像内枚举类，按字段名/类型 + `.ctor` 参数个数/类型序列匹配，唯一候选才采用并缓存；2 候选 `class_ambiguous`（列候选）、0 候选 `class_not_found`（candidates=0）、缺可选 API `structural_unavailable`。
- **方法级结构回退**：类已解析、规范名完全不存在且提供返回类型时，按“参数个数+参数类型+返回类型”在类内唯一匹配；同名异签直接 `method_not_found`，不误绑；≥2 候选 `method_ambiguous`（列候选名）。
- **别名表仅快速路径**：`crates/game-enhancement/data/aliases.json` 当前 1 条 `Server.ReqPacket_ExitMirrorDungeonMapNode → ""|NBDFGIDHPEN`，按 GA 摘要绑定；GA 不匹配/无 GA/条目缺失自动回退结构定位，删除该表不影响当前唯一受影响类的解析。诊断接口 `MemberResolver::alias_status()` / `mapping_diagnostic()` 与 `RealSession::mapping_diagnostic()` 只输出计数、前 8 位摘要和匹配标志，不含完整摘要或别名内容。
- **字段级**：当前不做字段结构回退（字段名是唯一稳定标识），字段改名 fail-closed 为 `field_not_found`。

### 当前构建签名修复

| 项 | 修复 |
|---|---|
| `BattleUnitModel.ChangeHp` | 调用与 Hook 规格更新为 10 参（第 10 个 `ignoreOnChangeHpAbility=false`）；优先当前签名，解析失败时回退旧 9 参并在 `ModStatus.note` 记 `legacy_signature:ChangeHp`；调用回退只在方法解析失败时发生，不会因运行时异常重复调用 |
| `BattleUnitModel.SetSpeed` | 调用更新为 3 参（`checkMinMax=false, isFixed=false`）；旧 2 参回退并记 `legacy_signature:SetSpeed` |
| `QualitySettings.get_vSyncCount` | 当前构建无 getter：E08 不再绑定/读取/写 `vSyncCount`，只拥有并恢复 `Application.targetFrameRate`；垂直同步保持原状（开启时可能仍被 cap，文档化降级），`restore_plan` 只判断 `targetFrameRate == -1` |
| `Component.GetComponentInParent` | `Access::parent` 与 E06 预检查改用当前 `(Type, bool)` 重载（`includeInactive=false`），共用于 E06/E10/E11 的 parent 路径 |

### 测试与验证

- 共享库 `mapping` 单测覆盖内嵌表校验、别名状态脱敏、坏表拒绝（schema/GA/条数/重复键/非法名/未知字段）、弱锚点/重复提示/未知模式拒绝。
- 原生 `members` 测试覆盖：合成别名命中/GA 不符/条目缺失/无表；结构类定位唯一/歧义列候选/0 候选/缺 API；结构方法唯一/歧义/同名异签 fail-closed/无返回类型禁用；真实签名方法表（ChangeHp 10 参成功 9 参失败、SetSpeed 3 参成功 2 参失败、GetComponentInParent 二参成功一参失败、QualitySettings 仅 set_vSyncCount）。
- `features/mods.rs`、`features/access.rs`、`features/frames.rs` 补签名规格与 E08 恢复计划单测；原有测试保持通过。
- 命令结果与未验证项见 [13 号报告](13-mapping-report.md) §6–§7；未启动游戏，真实 IL2CPP 调用、X02-settle 命中、帧率降级、旧签名回退与结构扫描耗时均未实机验证。

## 7. P3 修改类进度与已知限制

2026-12-30 · 0.6.0 · [P3 完成与阻塞报告](11-p3-report.md)

**实机修改已接入但未实机验收。** 当前交付同时保留 P3 离线演练并新增真实原生修改路径（详见第 8 节与 [P3 实机报告](11-p3-real-report.md)）。25 个 M 编号与 05 最终清单的 22 个 A、13 个 B 修改来源共 60 个编号，合并同义来源后 42 项。41 项有演练，包括一组时间控制和 40 个开关；M25 / B13 在演练中仍不可用，真实路径已接入但对当前导出缺失的 `UserUISkinData` 会明确报错。本表“仅演练”为历史 P3 状态；本轮改为“真实已接入（未实机验收）”表示已实现真实 API 调用/回调并有离线测试，**没有任何一项经过游戏内验收**。下表样例范围描述仍指离线演练；真实实现入口、影响状态与上报字段对照见 `11-p3-real-report.md`。无论调研优先级如何，逐项列出。另列 4 个 X 修改编号及 2 条历史候选。

### 使用与恢复

1. 进入“游戏增强”，点击“开始离线演练”，再开启“面板自检”。无需允许下次加载。修改区显示速度和虚拟时间，八组样例按需切换。每项默认关闭。风险说明指向实际玩法可能产生的影响。各组使用独立初始样例，只有明确标出的组合才一起计算。
2. 点击开关，在对话框选择目标或数值并确认。取消不发请求。按钮显示最后确认的值。更改开关会从基线重新推演，单次操作在每次推演中执行一次。关掉某项后，界面按其余已确认配置重新计算。清除全部选项用“全部停用”，自检和速度同时复位。关闭自检也会清空选项。
3. 修改页前台支持 Ctrl+S 切换模拟原速和自定义档，切入非原速需确认。Ctrl+Shift+S 聚焦倍率输入。Ctrl+Alt+退格请求急停，弹窗中同样有效。普通设速热键忽略编辑框、弹窗和按键重复。离页释放监听，保留原有标题栏急停。急停后本次演练锁定。没有系统级热键或游戏窗口按键监听。
4. 演练只持有内存样例。退出子进程或关闭面板自检会丢弃修改，没有游戏数据可还原。不能将演练恢复理解为回滚真实战斗、存档、账户或已发出的请求。

### 代码和验证口径

- 目录增加 B01–B13，共 102 条来源记录。演练范围另由 `crates/game-enhancement/data/practice.json` 限定。每条包含唯一编号、来源别名、风险说明及适用的整数范围和选项。P1 的 `Change.trial` 为可选单项编辑，`choice = null` 撤销该项。必须是同一演练会话、相同修订、已开启自检。启用或调值还需明确确认。拒绝一项保留其他配置。
- 由桌面端演练监督线程校验子进程配置回执，成功后才更新 `Snapshot.practice`。心跳有新的模拟事件时推进一秒乘以倍率，配置回执不计时。选项变化后重置当前样例起点。浏览器开发预览按 500 毫秒轮询模拟。时钟是离散样例，不是墙钟，连续配置可能推迟心跳。
- 固定样例在 `frontend/game-enhancement/practice.ts` 计算。没有实际游戏数据输入。会话异常清除演练状态。实机会话拒收演练编辑，两个实机快照构造处均无演练状态。未扩展原生调用约定，未增加注入、游戏 API、网络、身份或持久化功能。
- 每个演练编号在 `tests/game-practice.spec.ts` 有独立参数及效果断言，M02 另有共享库时钟测试和页面热键用例。M25、X 和历史候选检查拒绝。页面用例覆盖关闭、取消、参数草稿、失效、切页和停用。嵌入版冒烟使用工具箱自己的子进程。
- 最后一列只列可能受影响的业务状态。**全部真实上报字段、发送行为及覆盖情况均未核实**，没有采集或变更报文，也不提供用于隐藏异常的字段清单。演练不会产生游戏上报。

### 功能进度表

| 编号与行为 | 状态 | 离线演练样例范围（真实限制见 11 报告） | 潜在状态影响（未核实） |
|---|---|---|---|
| M01 剧情自动跳过 | 真实已接入（未实机验收） | 演练：普通剧情只跳一次，分支和已离场样例不跳；真实路径见 11 报告 | 剧情选择、推进顺序 |
| M02 / A08 全局变速 | 真实已接入（未实机验收） | 演练：1、2、3、5、10 倍预设和 1–10 整数输入；真实：Unity Time 0.5×–10×，见 11 报告 | 时长、行动节奏、演出与冷却 |
| M03 麻痹胜率修正 | 真实已接入（未实机验收） | 演练：两项样例预测加同一增量，未麻痹时保持原值；真实：预测计算返回后加增量，见 11 报告 | 预测、选招及后续决策 |
| M04 / A03 己方伤害倍率 | 真实已接入（未实机验收） | 仅限一次普通攻击，200% 时输出 16 → 36。未模拟持续伤害及部位 | 伤害、敌方生命、死亡和回合 |
| M05 / A04 承伤倍率 | 真实已接入（未实机验收） | 承伤独立计算，50% 时 10 → 4。未模拟友伤和反伤 | 己方生命、受击触发 |
| M06 / B01 伤害结算层 | 真实已接入（未实机验收） | 护甲前与生命结算二选一。倍率只作用一次。未证实技能专用层 | 减免、伤害和扣血 |
| M07 / A05 生命保护 | 真实已接入（未实机验收） | 普通扣血降为 0，优先于承伤倍率。未模拟脚本死亡 | 生命、退场、阶段推进 |
| M08 己方全体回血 | 真实已接入（未实机验收） | 仅恢复两名在场队友。未验证失效实例或治疗回调 | 治疗和存活状态 |
| M09 / B02 SP 消耗保护 | 真实已接入（未实机验收） | 只保护下降，覆盖正降、跨零、负值回复。未模拟恐慌 | 理智轨迹、消耗和恐慌 |
| M10 / B03 指定 SP | 真实已接入（未实机验收） | 甲、乙或我方全体，一次设为 −45 至 45。未处理特殊上限 | 理智、行动可用性 |
| M11 / B04 拼点加值 | 真实已接入（未实机验收） | 同步改变样例预测和判定。未覆盖技能修正或平局规则 | 拼点胜负和后续行动 |
| M12 / B05 硬币威力 | 真实已接入（未实机验收） | 硬币威力加值，正面时影响样例拼点和伤害。已测负值，未模拟特殊硬币 | 币值、拼点及伤害 |
| M13 敌方单次削血 | 真实已接入（未实机验收） | 敌甲或敌乙下一击设剩余生命，0 为清空。第二击按其他选项计算。无直接改血 | 生命、阶段和击杀 |
| M14 / A06 后续伤害必杀 | 真实已接入（未实机验收） | 仅在受击时清空。指定单次效果优先。未模拟首领锁血 | 受击、退场和波次 |
| M15 / B06 登场即死 | 真实已接入（未实机验收） | 仅作用于下一波登场样例。未核实实际时序和增援队列 | 登场、波次与胜负 |
| M16 / B07 树苗不消耗 | 真实已接入（未实机验收） | 有余量时使用一次，余量保持。0 次拒绝。无持久资源操作 | 能力使用和剩余次数 |
| M17 指定树苗次数 | 真实已接入（未实机验收） | 0–99 次为样例边界。未核实实际储存及上限 | 资源数、进度一致性 |
| M18 胜率自动战斗 | 真实已接入（未实机验收） | 三张固定分数的卡选择最高者，一轮只提交一次。参考启动链未证实，未运行连续战斗 | 选择、行动顺序、回合 |
| M19 / B09 RPG 全队恢复 | 真实已接入（未实机验收） | 按各自上限恢复两名探索角色。未核实真实队伍生命周期 | 探索生命、补给和进度 |
| M20 / B08 RPG 指定生命 | 真实已接入（未实机验收） | 同步设置当前生命和上限。未验证跨层保存 | 探索生命上限和现值 |
| M21 RPG 攻击加成 | 真实已接入（未实机验收） | 在样例基础值上只追加一次。未核实饰品叠加顺序 | 探索攻击、击杀和进度 |
| M22 / B10 RPG 攻击覆盖 | 真实已接入（未实机验收） | 覆盖样例基础攻击后再加 M21。未更改共享定义 | 攻击类型、伤害和探索平衡 |
| M23 / B11 RPG 饰品补齐 | 真实已接入（未实机验收） | 固定两种饰品补缺、叠满，保留补给。没有完整物品表和存档验证 | 探索物品种类与数量 |
| M24 / B12 RPG 探索移速 | 真实已接入（未实机验收） | 按 10%–1000% 计算示例位移，与 M02 叠加。未模拟碰撞、楼层与重建 | 移动距离和事件顺序 |
| M25 / B13 全部皮肤解锁 | 部分实现（未实机验收） | 真实路径 Hook `UserUISkinData.HasUISkin`，但当前导出未找到该类型，会明确回执 `class_not_found`；演练仍拒绝该编号 | 外观选择和权益一致性 |
| A07 当场清敌 | 真实已接入（未实机验收） | 只清当前两个敌人，不影响下一波。不能推断通关 | 在场单位、波次和胜负 |
| A10 单位生命调整 | 真实已接入（未实机验收） | 按 1%–100% 设置单个队友。未模拟死亡和复活 | 生命比例和阈值效果 |
| A11 硬币正反面 | 真实已接入（未实机验收） | 仅固定一枚己方样例硬币。敌我分组和真实随机规则未核实 | 硬币结果和判定 |
| A12 理智锁满 | 真实已接入（未实机验收） | 消耗前后均保持 45，优先于一次指定。未核实特殊单位 | 理智上限和消耗 |
| A14 倍率组合预设 | 真实已接入（未实机验收） | 1/1、5/0、50/0、999/0，后三项含保护。独立倍率覆盖预设倍率，保护仍优先 | 双方伤害、存活和回合 |
| A17 单体与全体回满 | 真实已接入（未实机验收） | 生命和理智一起回满。可选单个队友或含敌方的在场全体，区别于 M08 | 治疗、理智和存活状态 |
| A18 护盾 | 真实已接入（未实机验收） | 单个示例队友加 100，未模拟护盾耗尽或持续时间 | 吸收量和受伤情况 |
| A19 单位加速 | 真实已接入（未实机验收） | 选中队友速度加 3。未模拟行动条重排 | 速度与行动顺序 |
| A20 解混乱 | 真实已接入（未实机验收） | 重置选中队友的混乱标志，未含实际区段逻辑 | 行动资格和状态 |
| A21 单体击杀 | 真实已接入（未实机验收） | 只移除一个敌方样例。未覆盖关键单位死亡脚本 | 目标退场与阶段 |
| A24 添加状态 | 真实已接入（未实机验收） | 仅有强化、防御两个词条及固定一轮时长，可选下轮强化。未验证完整词表和生效轮 | 状态层数、持续轮次 |
| A25 清理状态 | 真实已接入（未实机验收） | 移除甲的防御、清空甲或清空敌方。未模拟机制状态 | 状态集合与衍生效果 |
| A27 本地物品调整 | 真实已接入（未实机验收） | 只有道具甲、乙。支持指定、快捷增量、设值及清零样例，未读取物品 ID 或账户 | 库存数量和本地显示 |
| A28 本地狂气显示值 | 真实已接入（未实机验收） | 将展示样例切换到 999999。没有余额读取或消费能力 | 本机读数与真实余额差异 |
| A29 自动提交与延迟 | 真实已接入（未实机验收） | 演练延迟 0–5000 毫秒，默认 300，达到条件时显示一次提交。受心跳粒度限制 | 决策时长和指挥确认 |
| A30 自动选敌 | 真实已接入（未实机验收） | 自动提交时取首个存活敌人。单独开启等待自动提交，未核实部位或嘲讽 | 目标选择和行动结果 |
| A31 手动提交 | 真实已接入（未实机验收） | 本轮手动优先，忽略自动选敌，最多提交一次。没有游戏操作 | 提交次数和行动顺序 |

### 其他编号

| 编号 | 状态和原因 | 风险范围 |
|---|---|---|
| X01 输入反检测 | 见第 9 节：真实已接入（重做输入统计一致性，未实机验收）；离线演练仍拒绝非默认安全参数 | 输入统计完整性 |
| X02 出网上报改写 | 见第 9 节：真实已接入按域净化/跳过（未实机验收，默认关闭）；覆盖基线见 07；演练拒绝 | 数据完整性 |
| X03 伪造战斗结果或日志 | 未实现。不生成可提交的战报、结果或请求；战报域仅跳过发送，不伪造数值 | 结算与进度可信度 |
| X05 游客登录与账号管理 | 未实现。身份切换不属于本阶段的 Trainer 行为，演练拒绝 | 身份和会话归属 |
| A13 E.G.O 资源页 | 未实现。05 最终清单未计，原始计划未明确查看、补充还是锁定 | 资源用途待定 |
| A35 旧版倍率位置切换 | 未实现。05 列为废弃，真实两层语义无依据。样例对照另见 M06 | 伤害结算 |

### 实机未验证项

- [ ] 每项实际生效范围、版本差异、触发时点、切换场景后状态及单项恢复。实际功能缺失，当前不能按待测通过处理。
- [ ] 无加载器、仅 BepInEx、PortableLethe 各模式，以及已有同类插件时的冲突、停用、卸载与退出。
- [ ] 真实输入、游戏时间、持久进度和网络行为。本轮没有启动游戏或验证账号风险，不能据此宣称联网安全。

## 8. P3 实机修改接入（未实机验收）

2026-12-30 · 0.6.0 · 详见 [P3 实机报告](11-p3-real-report.md)

**本轮把 M01–M25 与自实现修改项接入真实原生路径，但未启动游戏，全部未经游戏内验收。** 第 7 节表格的“真实已接入（未实机验收）”统一表示：已有从页面到原生 API 调用/回调的代码及离线测试，不等同于实际生效。

### 已接入内容

- 协议与边界：`Options.mods`（`crates/game-enhancement/src/mods.rs`）逐项校验范围，缺省全关；启用或修改需 `confirmed=true`，恢复默认无需确认；离线演练拒绝任何非默认 `mods`。`Feedback.mods` 回传时间倍率读回、选中单位、我方/敌方计数与最近动作摘要，`Receipt.value` 可携带动作结果值。
- 原生扩展：`HookRegistry` 支持最多 12 个参数、浮点参数适配、入参改写、短路原调用与返回值改写；`Access` 新增按签名校验的私有/静态方法 Hook 与 ByRef 调用；`ModStore` 管理时间倍率所有权、待触发的 M13、选中单位、Dante 管理器与一次性动作去重。每个修改项/分组独立报错（`abi_unsupported`、`class_not_found`、`method_not_found`、`field_not_found`、`time_conflict`、`restore_incomplete` 等），不静默成功。
- 界面：真实会话新增“修改”面板，按分类显示开关/数值/选层与一次性动作；变更确认框列出差异；回执页显示命中、值、错误码、读回与最近动作。顶部“全部停用”或“恢复默认”触发恢复；`A32` 防误触锁定只锁修改区；真实热键 `Ctrl+S`（1×/2× 切换，开启需确认）、`Ctrl+Shift+S`、`Ctrl+Alt+Backspace` 急停。`B21` 会话核对、`B24` 版本/协议表计数在本地工具区显示，`B25`（RPG 存档导出）与 `B26`（Steam 重启）因缺少接口证据保持未实现，页面如实标注。
- 测试：原生新增多参改写/短路/返回值改写与浮点适配单测、伤害/SP 决策表、时间所有权与场景判定、ABI 拒绝用例；共享库新增 `Mods`/`Action` 边界、重复执行与回执编号测试；Playwright 新增真实修改面板分组确认、动作执行与自动清空、恢复默认、防误触、热键与回执读回用例。

### 仍未验证（保持未勾选）

- [ ] 真实游戏进程内各 Hook 是否命中（方法签名、参数寄存器/栈布局、虚方法/内联、静态与实例差异、重入与线程）。
- [ ] 各修改项的实际生效范围、数值语义与恢复：`ChangeHp` 是否覆盖所有伤害路径、`A11` 硬币字段偏移、`M03` 预测增量、`M18` 无 `BeginBattle` 的近似链、`M25` 缺失的 `UserUISkinData`、`A29/A30` 的界面每帧与目标字段。
- [ ] 冲突与异常：其它插件/游戏自身改写同一值（`time_conflict`）、对象销毁、异常退出与 `restore_incomplete` 场景下的真实恢复。
- [ ] 任何网络上报/持久化影响：`A27/A28` 仅本地缓存；其余字段影响面均为推测，未采集或修改报文。

### 风险提示

修改类会直接改变运行中的战斗、资源、探索与全局时间，可能影响结算、进度、账号一致性与上报；默认全部关闭，单项开启前有风险说明与确认，关闭时按所有权/恢复账本还原，但无法保证游戏或其他插件已覆盖写入时的回滚，也不提供反检测或隐藏异常能力。
## 9. P4 「安全」类功能（未实机验收）

2026-12-31 · 0.6.0 · 详见 [P4 报告](12-p4-report.md) 与 [覆盖基线](07-security-coverage.md)

**本轮按 `docs/game-enhancement/dispatch/p4-sub.md` 实现「安全」类功能；未启动游戏，全部未经真实游戏/真实服务器验证。** 所有安全项默认关闭；真实会话中启用或修改任意安全项需要确认（恢复默认不需要）；离线演练拒绝任何非默认 `security` 参数。

> 注：本节是 P4 当时状态的记录。X02 的最终口径（战报改为净化/伪造内容后照常上传、结算/关卡结算/RPG 新域、六域开关）以 §10 与 [07-security-coverage.md](07-security-coverage.md)、[15-final-review.md](15-final-review.md) 为准；下表中 `battleReport`“跳过发送”、`X03`“未实现（设计不伪造）”已被 P7 取代。

### 功能进度表

| 编号 / 项 | 状态 | 实现与入口 | 未验证与限制 |
|---|---|---|---|
| X01 输入来源统计一致性（重做输入反检测） | 真实已接入（未实机验收），默认关闭 | `Options.security.input`：`mode` 0 关闭 / 1 自动 / 2 手动，手动计数 0–1e9、抖动 0–50%。原生按模块导出名解析 `CommonLib.dll` 9 个导出（4 计数 + 2 比例 + `IsInterceptionDetected` + `RawInput_Reset`/`Start`）并一次性安装，任一失败全组回滚；`HookRegistry` 新增 `FloatRet` ABI（比例 getter 返回 xmm0 float32）与 `subscribe_export`/`subscribe_named`；自动模式真实 getter 透传原函数、合成/比例/拦截位归 0；手动模式同一 1 秒窗口四计数取单调有界快照、比例由计数派生、Reset/Start 重置快照；关闭时恢复入口字节。回执 `X01` + `Feedback.security` 回读 | 未在真实游戏验证 getter 命中、窗口边界、`RawInput_Reset` 调用时机与第三方共存；`module_not_loaded`/`export_not_found`/`hook_conflict`/`hook_already_installed`/`restore_incomplete` 等回执表示未生效/未还原；不改变游戏逻辑对按键的消费，不保证服务器判定 |
| X02 出网数据净化/伪造 | 真实已接入（未实机验收），默认全部关闭，按域开关 | `Options.security.outbound`：`input`（`MirrorDungeonInputAnalytics..ctor` 后修正 7 个数值字段）、`battleReport`（修改过状态时短路 `BattleLogger_V2.SendLog`，跳过发送不伪造）、`settlement`（`ReqPacket_ExitMirrorDungeonMapNode..ctor` 后钳制 `clearTurn`/`usedDanteAbilityCount` 并净化内嵌 `inputAnalytics`；`MAX_ARGS` 扩到 20 以安全转发 18 个机器参数；该类的整类改名由构建绑定别名快速路径或结构锚点唯一匹配处理，见 13 号报告）、`other`（`platform` 去除 `-modded` 归一为 windows/proton；修改过状态时短路 `SpeedHackHandler.SendReportIfNotReported`）。回执 `X02-in`/`X02-battle`/`X02-settle`/`X02-other` | 结算统计/单位列表/奖励、RPG 路径未覆盖；`platform` 归一与跳过发送不等于服务器不可观测；`battleReport` 依赖 `_isSaveLog` 与 `SendLog` 调用点假设；当前 12-24 签名已用 dump 对照修正（ChangeHp 10 参、SetSpeed 3 参、GetComponentInParent 二参、E08 不用 vSync getter），实机签名/内联差异仍会产生 `class_not_found`/`method_not_found`/`field_not_found` 回执 |
| S06 模式与环境降级 | 部分（真实已接入，未实机验收） | 桌面 `risk_policy`：真机会话且存在 PortableLethe/BepInEx 目录痕迹 → `blocked`，宿主 `change_session` 拒绝任何非默认修改项并审计 `risk_blocked`；仅痕迹无真机或真机无痕迹 → `caution`；网络状态无法可靠观测，按“可能在线”提示，不静默假定离线 | 非预期加载器只按目录名判断；无法确认真实联网状态，未在真实多插件环境验证拒绝/提示；`blocked` 不限制输入统计/出网净化本身 |
| S07 全局急停热键与冲突提示 | 真实已接入（未实机验收），默认启用 | 桌面 `hotkey.rs`：独立线程 `RegisterHotKey(Ctrl+Alt+Backspace, MOD_CONTROL|MOD_ALT|MOD_NOREPEAT)` + `GetMessageW` 循环，不依赖页面焦点/Tauri 任务队列；触发直接同步调用 `emergency_stop_any`（离线会话或真实会话 stop 事件，绕过控制文件）；开关持久化 `database/game-enhancement/hotkey.json`（默认启用），命令 `game_enhancement_hotkey`；冲突（1409）→ `hotkey_conflict`，状态/组合键/累计触发次数进入 `View.hotkey`；面板内热键保留 | 未在真实桌面验证注册、冲突提示、热键触发与急停时序；热键开关为每用户全局（不按安装区分）；只在主窗口进程生效；未验证与其它全局热键工具共存 |
| S09 本地诊断与隐私 | 真实已接入（未实机验收） | 审计日志仅允许固定小写标识符令牌（`audit` 格式校验 + `audit_security` 白名单，安全事件令牌见共享 crate）；不写账号、令牌、原始按键、请求正文；`Feedback` 新增 `SecurityStatus` 仅含模式、就绪标志、有界读回计数与域标志 | 未在真实使用中审计日志内容；其它既有日志（非安全路径）保持原样，不宣称全仓库脱敏 |
| S10 数据影响提示 | 真实已接入（仅提示，未实机验收） | 面板安全区显示 `risk` 环境等级与原因、当前启用修改项对应的覆盖基线行与状态（来源 `crates/game-enhancement/data/security.json`，与 07 基线同步）；出网域开关逐个说明；不采集载荷 | 覆盖基线未经真实服务器验证；提示不阻断修改启用（仅 `blocked` 环境阻断） |
| S11 输入状态诊断 | 部分（仅面板事件） | 面板快捷键记录已响应/已忽略计数与原因分类（未聚焦、对话框打开、会话不可编辑、自检未开或输入框聚焦），不记原始按键、不干预游戏统计；`Feedback.security` 回读输入统计模式/就绪/快照计数 | 仅面板自身快捷键与输入统计模块读回；不观测游戏输入动作；不替代 X01 |
| B17 热键提示与冲突 | 真实已接入（未实机验收） | 在原有面板内热键基础上新增 S07 全局急停热键状态/冲突/开关显示，面板保留原有 Ctrl+S、Ctrl+Shift+S、Ctrl+Alt+退格行为 | 同 S07 |
| X03 伪造战斗结果/日志 | 未实现（设计不伪造） | 战报域只跳过发送；不生成或改写战绩/日志内容，不构造模拟对局提交 | 不提供任何伪造提交能力 |

### 安全默认值与确认

- `Options.security` 默认 `input.mode=0`、`outbound.*=false`、`panel_check=false`；`Change::allowed` 要求任何启用/变更安全项的 `confirmed=true`，恢复全关默认不需要；离线演练在桌面 `change_session` 拒绝非默认 `security`。
- 真实自检 `security.panel_check`：监管线程在会话 Active 时发现任一已启用模块回执带错误，就发送一次 Pause 并写 `notice=auto_pause_receipt_error`、审计 `auto_pause`；新一次手动 Apply/Pause 清除 notice；`auto_pause_reason` 为纯函数并有单测。
- `Feedback.security` 与 `RealStatusFile.security` 均以 `#[serde(default)]` 兼容旧快照；`Options.security` 缺省按全关反序列化。

### 仍未验证（保持未勾选）

- [ ] 真实游戏进程内 `CommonLib.dll` 导出挂钩是否命中、9 个导出同时安装/还原与第三方钩子冲突（`hook_conflict`/`restore_incomplete`），以及 `RawInput_Reset/Start` 的真实调用时序。
- [ ] 真实 `MirrorDungeonInputAnalytics..ctor`、`ReqPacket_ExitMirrorDungeonMapNode..ctor`（17 参数）、`BattleLogger_V2.SendLog`、`SpeedHackHandler.SendReportIfNotReported` 的签名/偏移/调用点与实际净化效果。
- [ ] 真实服务器对输入统计、战报缺失、结算钳制值与 `platform` 归一的判定；07 基线中“部分”项不代表服务器不可观测。
- [ ] 全局热键注册/冲突/开关/触发急停的真实桌面行为，及与其它全局热键程序共存。
- [ ] 风险环境拒绝修改项在真实 PortableLethe/BepInEx 环境下的表现；联网状态仍无法可靠观测。
- [ ] 真实自检自动停用（`auto_pause_receipt_error`）与 notice 在大厅/战斗/断线场景下的行为。
- [ ] 审计日志与隐私白名单在真实使用中的内容抽查（仅覆盖新增安全事件路径）。

## 10. P7 最终复核：出网净化补齐（未实机验收）

2026-12-31 · 0.6.0 · 详见 [15-final-review.md](15-final-review.md) 与 [07-security-coverage.md](07-security-coverage.md)（最终基线）

按 `dispatch/p7-sub.md` 做最终复核：不再跳过 BattleLog 上传，改为净化/伪造日志内容后照常发送；结算包扩展为全部受影响字段；新增关卡结算与 RPG 存档两域；补齐其它出网路径核对与 12-24 混淆类别名/结构提示。未启动游戏、未向真实服务器发送数据、未提交 git。

| 编号 / 项 | 最终状态 | 实现与入口 | 未验证与限制 |
|---|---|---|---|
| X02-battle（重做） | 真实已接入（未实机验收），默认关闭 | `ReqPacket_SubAccountLog..ctor` before 改写 `log` 实参（`args[2]`）；`sanitize_battle_log` 解析 `BattleLogSet` JSON：`v=0`、HP 0..99999、SP -45..45、等级 1..99、buff 层数 ±9999、库存 0..120、单次伤害≤9999、按玩家累计伤害缩放≤99999，输出 `BattleReport` 供结算同源；解析失败保留原日志上传并写错误回执（`battle_log_json`/`battle_log_shape`） | `mods_touched` 门控不变；`_isSaveLog` 为假时无命中；不重建逐回合血量/死亡轨迹；服务端判定不可见 |
| X02-settle（扩展） | 真实已接入（未实机验收） | `ExitMirrorDungeonMapNode`：`clearTurn` 归 0、`usedDanteAbilityCount` 与日志和一致、`noderesult/isupdatedEgoSkillStock` 0/1、`statistics` 与战报同源、`battlePassParameters`/`missionConditionContexts(80001 同源)`/`abnormalityLogs`/`egoSkillStockList`/`updatedEgoGifts`/`dungeonunitlist`/`currentnode`/`choiceEventData`/`inputAnalytics` 有界；`UpdateMirrorDungeonMapNode/Units` 单位列表同规则 | 单位同步的其它包（Story/编队）未挂钩（07 R13）；奖励/胜负未伪造 |
| X02-stage（新） | 真实已接入（未实机验收） | `ExitStageBattle`、`ExitStoryDungeonMapNode`、`ExitRailwayDungeonNode` ctor 后净化：`turn/clearTurn`、`damageStatistics/statistics` 同源、`battlePassParameters`、`abnormalityLogs`、`missionConditionContexts`、`danteAbilityUsageLogs`、单位列表（`mhos/ch/cm/sp/gi/order`/`unitStatusList`/`unitInfo`）、`egoSkillStockList`、`updatedEgoGifts` | 签名与 12-24 dump 只读核对；未实机 |
| X02-rpg（新） | 真实已接入（未实机验收） | `RPGSystem.RpgSaveInjector.SendAsync(packet)` before 读取 `args[2]`（UniTask 16 字节隐藏返回指针后的 packet 槽）并净化 `items/player/egoStocks/fieldDrops/npcKills` 行（count≤9999、mp -45..45 保留 `int.MinValue`、attributeType 0..12、killed 0..99） | UniTask 隐藏返回指针使 packet 固定位于 `args[2]`（未实机）；M19/M20/M21/M22/M24 无出网行 |
| 混淆适配（扩展） | 真实已接入（未实机验收） | `aliases.json` 29 条 GA 绑定别名（12-24 构建，证据：官方映射行 + dump 字段/ctor + interop `[ObfuscatedName]`）；`structural.json` 20 条不变量提示；字段读取按运行时 kind（枚举 `ValueType` 按 32 位整数） | GA 不匹配时别名禁用，仅带锚点的类可结构定位；歧义格式类 fail-closed |
| 00-requirements 第 5 节最终复核 | 已执行 | 覆盖矩阵 71 行更新（部分 49 / 未覆盖 4 / 无适用 18，无“已覆盖”）；剩余 R1–R13 见 07 §5.1 与 15 号报告 | 不声称“完整覆盖”或账号安全 |

### P7 仍未验证（保持未勾选）

- [ ] 真实游戏进程内 `ReqPacket_SubAccountLog..ctor`（3 参）改写 log 实参后，五条 `HttpBattleLog*Command` 是否实际用改写后的字符串上传（替换未实机抓包验证）。
- [ ] `ReqPacket_ExitStageBattle`/`ExitStoryDungeonMapNode`/`ExitRailwayDungeonNode`/`UpdateMirrorDungeonMapNode`/`UpdateMirrorDungeonUnits` 的别名/结构解析命中与实际字段读写。
- [ ] `RPGSystem.RpgSaveInjector.SendAsync` 的实参槽位（UniTask 隐藏返回指针）与存档行净化效果。
- [ ] 12-24 构建 `[ObfuscatedName]` 与运行时 metadata 在用户机器上是否一致（别名/结构提示只对 GA `b3ceb74b…` 生效）。
- [ ] 真实服务器对净化后战报、结算统计/任务条件/击杀、RPG 行的校验结果；仍不声称完整覆盖。