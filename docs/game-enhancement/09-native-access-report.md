# 游戏增强原生访问层完成报告

2026-12-31 · Neo 0.6.0 · Windows x64 MSVC

本轮按 `docs/game-enhancement/dispatch/p1b-sub.md` 交付了真实宿主访问的**基础设施**：真实导出解析、可注入原生 DLL、就绪闸门、真实 hook 注册表、成员/状态访问底层、事件能力边界，以及桌面端显式同意后的受限装载与命名管道监督。离线演练、浏览器预览、既有 Tauri 命令和 UI 状态模型保持不变。

**未启动游戏，未修改游戏安装目录或参考目录，未提交 Git。真实游戏进程内的实机验收未执行，详见未验证项。**

## 1. 交付范围

### 1.1 共享运行时 `crates/game-enhancement`

- `pe.rs`：PE32+ 解析（节表、导出表、转发器、RVA/文件偏移转换、可执行节判断），带合成镜像单测。
- `resolve.rs`：读取基线 234 个规范 `il2cpp_*` 名称；当所有名称直接以非转发导出存在时标准直通；混合标准/改名映射拒绝；改名构建在 `UnityPlayer.dll` 可执行节按有序 `LEA RIP-relative` 引用匹配，要求 234 个唯一引用；计算规范摘要与配对摘要；只对 `audited_builds()` 中已审计的构建标记为可调用；未知构建为 `Support::Unknown` 且不可调用；缓存只写受支持构建，加载时校验摘要/映射/审计记录，支持清理。
- `attach.rs`：`AttachRequestV1`（`#[repr(C)]`）、`AttachPayload` JSON（构建身份、映射、期望游戏目录、绑定/就绪/租约超时）、`ATTACH_*` 状态码、管道与急停事件命名、UUID/UTF-16 读取，带参数校验单测。
- `pipe.rs`：Windows 命名管道服务端/客户端、重叠 I/O 超时、帧读写、独立停止事件封装。
- 本机样本核对结果保持不变：GA 251 个导出、234 个规范引用唯一，配对摘要 `dced45fba7f3c175435e99cc1e921cb780567a41a18679d9ea58bac1a8f32801`，规范摘要 `12cda5aa53e00eef162e24ff9fb78f472cf16c1a29b0015d4e7ee027ed17d8c5`。

### 1.2 原生 DLL `native/game-enhancement`

- `NeoGame_AttachV1(request)`（`catch_unwind` 隔离，返回 `ATTACH_*` 状态码）：
  - 校验请求大小、ABI、UTF-16 名称、载荷长度/Schema、会话 UUID 匹配；
  - 等待 `GameAssembly.dll` 模块出现（可配置超时），校验模块镜像路径与期望游戏目录；
  - 绑定 `il2cpp_*` 真实导出并校验可执行、非空、非转发、RVA 与 `GetProcAddress` 一致；缺少 init 或绑定失败返回具体状态码；
  - 安装初始化观测钩子、创建会话并启动控制线程；重复附着返回 `already_attached`；进程内全局只保留一个真实会话。
- `bindings.rs`：19 个必需导出与可选导出绑定、`ExportResolver` 抽象、`WinModuleResolver`、映射校验、假解析器/假 API 测试设施。
- `hooks.rs`：x64 detour + trampoline 注册表（5 字节 `E9` 跳转与 14 字节中继、±2GB trampoline 分配、指令重定位、安装/恢复回滚、Enter/Original/Return 订阅者顺序、TLS 重入保护、多订阅者、panic 隔离、并发、第三方占用/未知字节/短序言检测、恢复冲突检测、误触发时原路径透传、模拟分发开关）。
- `members.rs`：域/程序集/类/方法/字段解析；方法重载精确匹配与缓存；方法指针可执行校验；字段类型/偏移校验；域变化清缓存。
- `state.rs`：有界状态读写、类型/对齐/大小校验、恢复策略与恢复记录、按线程所有权恢复、恢复结果审计。
- `events.rs`：22 类事件能力表；只有具备真实来源的事件为 `supported`，其余保持 `unsupported`（如 `event_unproven`）。
- `real.rs`：真实会话状态机 `waiting_init → init_observed → ready → active / inert / fault`；`InitSubscriber` 只在最外层 `il2cpp_init`/`il2cpp_init_utf16` 返回后置位并发布 `RuntimeInitReturned`；就绪探测要求 `domain_get` 非空、程序集数量稳定（两次采样）且能找到 `Assembly-CSharp`（若 API 可用），探测前**不调用任何 `il2cpp_*`**；停止时锁存、禁用分发、恢复自有写入、清理成员缓存并记录错误码；控制线程完成命名管道握手、Hello/Heartbeat/Apply/Pause/Stop、快照推送、租约过期、独立停止事件、管道断开与运行时关闭处理。
- 保留既有 `NeoGame_StartV1` 与模拟运行时不变。

### 1.3 桌面端 `src-tauri/src/game_enhancement`

- `inject.rs`：
  - `ProcessIdentity` 捕获/校验 PID、进程创建时间、规范镜像路径（仅针对启动器本次启动的子进程）；
  - `inject_and_attach`：打开目标进程并复核身份；校验嵌入 DLL 的 `NeoGame_AttachV1` 导出；一次性分配参数块并写入管道名、停止事件名、载荷、DLL 路径与请求；`CreateRemoteThread(LoadLibraryW)` 加载 DLL；通过 `EnumProcessModules`/`GetModuleFileNameExW` 解析 64 位模块基址（避免 `GetExitCodeThread` 仅返回 HMODULE 低 32 位的问题）；调用 `NeoGame_AttachV1`；对已知失败路径释放远程内存；超时路径有意不释放可能仍被远程线程引用的内存块并直接返回错误，不重试。
  - 错误码覆盖 `open_process_failed`、`identity_*`、`native_dll_*`、`remote_*`、`load_library_*`、`module_lookup_failed`、`attach_rejected`、`attach_timeout` 等。
- `real.rs`：
  - 每安装真实许可 `real-consent.json`，默认关闭；`game_enhancement_real_consent` 命令读写；损坏文件保留且不视为启用。
  - 监督线程：解析导出 → 校验可调用 → 准备内嵌 DLL → 创建命名管道/停止事件 → 受限装载 → 握手 → 心跳（约 1 秒）→ 状态文件更新 → 处理控制文件/急停事件/进程退出；任何阶段失败写 `logs/game-enhancement/real-session.json` 的 `phase=fault` 与稳定错误码，不阻断游戏启动。
  - 状态文件 `real-session.json`（schema 1）只含会话 ID、阶段/错误码、修订、计数、选项、活动标志和最近控制请求结果；不含 PID/路径/业务数据。
  - 主窗口命令扩展：`View` 增加 `real`（`RealView`）与 `realEnabled`；`session` 在无离线会话时回退真实状态；`apply`/`pause` 经 `real-control.json` 提交并等待确认；`stop` 对真实会话通过独立停止事件急停并等待状态；离线路径优先且原有行为不变。
- `launcher.rs`：在非 fixture 启动后按许可启动真实监督线程；`child.wait()` 后通知退出并等待监督线程收尾。未启用许可时不触碰游戏进程；增强了 `build.rs` 对 `NeoGame_AttachV1` 名称字节的检查。

## 2. 改动文件

新增/修改的主要文件（工作区原有大量未提交改动，以下仅列本任务相关）：

- 根：`Cargo.toml`、`Cargo.lock`
- `crates/game-enhancement/`：`Cargo.toml`、`data/il2cpp-api-names.txt`、`src/lib.rs`、`src/pe.rs`、`src/resolve.rs`、`src/attach.rs`、`src/pipe.rs`、`tests/resolver.rs`
- `native/game-enhancement/`：`Cargo.toml`、`src/lib.rs`、`src/win.rs`、`src/bindings.rs`、`src/hooks.rs`、`src/members.rs`、`src/state.rs`、`src/events.rs`、`src/real.rs`
- `src-tauri/`：`Cargo.toml`、`build.rs`、`src/main.rs`、`src/launcher.rs`、`src/game_enhancement/mod.rs`、`src/game_enhancement/inject.rs`、`src/game_enhancement/real.rs`
- 文档：`docs/game-enhancement/06-implementation.md`、本报告 `docs/game-enhancement/09-native-access-report.md`

未改动游戏安装目录、参考目录或前端页面组件；未提交 Git。

## 3. 已运行命令与结果

| 命令 | 结果 |
| --- | --- |
| `cargo test --offline --release -p neo-game-enhancement` | 通过；库单测 + `tests/resolver.rs` 15 项合成 PE/解析测试（包含标准直通、混合/转发拒绝、改名匹配、等长重排摘要不符、未知/重复/缺失/多候选/越界、缓存往返与损坏/变化、缺失文件、本机样本条件测试） |
| `cargo test --offline --release -p neo-game-native` | 通过 29 项（绑定、hook 注册表、成员解析、状态读写/恢复、事件能力、真实会话就绪闸门/超时/管道握手/租约过期、AttachV1 参数与缺失 GA 校验）；模拟运行时测试保持通过 |
| `cargo test --workspace --release --locked --features lcta-neo/game-enhancement-embedded` | 通过；lcta-neo 53 passed / 12 ignored，neo-game-enhancement 10 + 15，neo-game-native 29，neo-translation 13，其余文档测试 0；无失败 |
| `npm run build` | 通过（`vue-tsc --noEmit` + Vite 构建） |
| `npm test`（经 `./build.ps1 -Check`，设置 `NEO_CHROME`） | 29 passed（1.3m），包含既有离线页面、模拟器、演练与 UI 回归；未改前端测试 |
| `./build.ps1 -Check` | 通过；构建内嵌 DLL、执行工作区测试、Playwright 及最终 release EXE 打包；日志见 `target/build-check.log` |
| `./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe` | 通过（`Runtime smoke passed`）；只覆盖离线演练路径 |
| `cargo build --offline --release -p neo-game-native --target x86_64-pc-windows-msvc` | 通过，产物 `target/x86_64-pc-windows-msvc/release/neo_game_native.dll` |
| 桌面单测内真实子进程注入测试（`lcta-neo` 单测，feature 开启） | 通过：对 `ping.exe` 子进程完成 `LoadLibraryW` 与 `NeoGame_AttachV1` 调用，返回 `ATTACH_ERR_GA_MISSING`（6），目标进程存活；进程身份 PID/路径/创建时间错误用例通过；无 GameAssembly 的监督失败状态文件用例通过 |

说明：`Cargo.lock` 将 `iced-x86` 锁定为 `1.22.0`（根清单声明 `1.21.0` 兼容范围）；其他新增依赖为 `sha2`/`serde` 等既有或已缓存 crate。所有原生命令都使用 `--locked` 验证通过。

## 4. 未验证项（保持未勾选，已同步至 06 第 5 节）

- [ ] 真实 `LimbusCompany.exe` 进程中的挂起/恢复、远程 `LoadLibraryW`、`NeoGame_AttachV1` 成功附着、管道握手、心跳、租约、急停确认、失联与正常退出。
- [ ] 真实 `il2cpp_init` / `il2cpp_init_utf16` 的调用时机、重入、返回失败、启动页停留、取消与重启；真实 `shutdown` 钩子。当前只验证假 API 在 init 返回前零调用。
- [ ] 其他游戏版本/更新后的导出变化、真实内存映像一致性、成员解析与重载、线程附加、真实对象读写边界。未知构建按设计拒绝，无自动回退。
- [ ] 无框架、PortableLethe、BepInEx 环境下的真实冲突、在途回调、停用与恢复；冲突检测只在合成字节上验证。
- [ ] 场景、战斗、回合等真实事件来源与顺序/重复/缺失；未证事件保持 `unsupported`。
- [ ] 真实函数签名与 detour ABI：当前只支持 Win64 最多 4 个整数/指针参数且返回整数/void；浮点/结构体/栈参数未支持。状态读写仅在合成缓冲区上验证。
- [ ] 前端真实许可开关与真实游戏上的 UI 控制链路（当前仅后端 `View.real`/`realEnabled` 与命令可用；打包冒烟只覆盖离线路径）。

## 5. 已知风险与限制

1. **未在真实游戏中验证**：本轮受“不启动游戏”约束，不能确认初始化钩子、就绪闸门、真实导出调用与目标游戏/反作弊的兼容性。真实加载默认关闭，未知构建直接拒绝，避免在无审计映射时注入。
2. **注入时序与失败面**：远程 `LoadLibraryW` 后若 `NeoGame_AttachV1` 返回错误或超时，DLL 可能仍驻留在目标进程中；宿主不会重试注入，也不会尝试卸载已加载的 DLL。超时路径为避免释放仍被远程线程读取的内存块，会有一次性小量远程内存泄漏（在目标进程生命周期内）。
3. **权限与进程安全策略**：受限进程、受保护进程或安全软件可能拒绝 `OpenProcess`/`CreateRemoteThread`/`WriteProcessMemory`/远程 `LoadLibraryW`；错误会反映在状态文件错误码中，游戏启动不受影响。
4. **控制文件与状态文件**：主窗口与启动器通过 `real-control.json` 和 `real-session.json` 协作，若启动器在写入后异常退出，可能出现最后一次请求未确认或状态停留在 `active=true`；需在后续产品化中增加清理/超时收尾。急停事件是独立通道，不依赖控制文件。
5. **钩子 ABI 与恢复限制**：只支持有限函数签名；第三方钩子共存仅做冲突/恢复检测，不尝试抢占；`restore_all` 在目标字节被第三方再次改写时会报告冲突并保留差异，不能保证无条件恢复。停止后钩子体仍驻留、仅禁用分发，不执行 DLL 卸载。
6. **界面区分**：后端已通过 `View.real`、`realEnabled` 和真实/离线快照优先级区分会话，但现有 Vue 页面尚未消费真实许可字段；浏览器预览仍只是模拟文本，不能作为实机已注入证据。前端改动超出本轮基础设施范围，未修改现有 UI 模型。
7. **构建脚本未变更**：根 `build.ps1`、原生 `build.ps1`、`tools/smoke.ps1` 沿用既有流程；本轮只增强 `src-tauri/build.rs` 对 `NeoGame_AttachV1` 名称字节的检查，冒烟仍只验证离线路径。
8. **审计构建范围**：可调用性依赖本机已审计构建摘要；分发到其他游戏版本时会得到 `build_unknown`/`export_mismatch`，需要新增审计记录后才能启用，这是有意的安全边界而非缺陷。
