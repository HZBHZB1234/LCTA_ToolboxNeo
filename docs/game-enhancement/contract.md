# 游戏增强 · 接口契约（v1）

本文件约束并行开发（Codex / DSH）的文件归属、接口与数据。总计划不在本仓库。

## 1. 目录与归属

| 路径 | 归属 |
|---|---|
| `crates/game-enhancement/**`（除 `src/sanitize.rs`） | Codex |
| `crates/game-enhancement/src/sanitize.rs` | DSH：出网净化纯逻辑（战报/结算/RPG 字段规则） |
| `crates/game-enhancement/data/mods.json` | Codex：修改项 UI 描述 |
| `crates/game-enhancement/data/{security.json,aliases.json,structural.json,il2cpp-api-names.txt}` | DSH |
| `native/game-enhancement/src/**`（除 `binding.rs`、`members.rs`、`features/security.rs`） | Codex |
| `native/game-enhancement/src/{binding.rs,members.rs}`、`features/security.rs` | DSH：运行时绑定/定位/安全钩子；Codex 先放可编译 stub |
| `src-tauri/src/game_enhancement/**`、`src-tauri/src/main.rs` 接线、`src-tauri/build.rs` | Codex |
| `frontend/game-enhancement/**`、`frontend/App.vue` 导航接线 | Codex |
| `tests/**`、`README.md` 游戏增强章节 | Codex |
| `docs/game-enhancement/**` | 契约由 captain 维护；其余由 captain/DSH 收尾 |

## 2. 功能 ID（固定）

- 增强/显示：`E01` `E02` `E03` `E04` `E07` `E08` `M01`（`M01` 在界面归入增强）。
- 修改：`M02` `M04`–`M25`（无 `M03`），自实现 `A07` `A11` `A12` `A17` `A18` `A19` `A20` `A21` `A24` `A25` `A29` `A30` `A31`（共 36 项）。
- 安全：`X01`、`X02-in` `X02-battle` `X02-settle` `X02-stage` `X02-rpg` `X02-other`。
- **不得出现在代码/数据/界面**（已删除）：`E05` `E06` `E09` `E10` `E11` `E12` `M03` `A10` `A14` `A27` `A28`、`A15` `A16` `A22` `A23` `A26` `B14` `B15`、`A01` `A02` `A09` `A13` `A32` `A33` `A34` `A35`、`B16`–`B26`。`B01`–`B13` 仅作 M 项来源别名，不单独成项。
- 不做离线演练：不得有 practice/演练面板/模拟会话相关代码与数据。

## 3. 原生运行时接口（DSH 实现，Codex 定稿 trait）

`native/game-enhancement` 内定义 `Runtime` trait（Codex 在 C2 定稿签名，并写清在源码文档/README 中）；DSH 的 `binding.rs`+`members.rs` 提供真实实现并替换 stub。trait 至少覆盖：

- 初始化就绪等待（`il2cpp` 初始化完成前不得调用任何游戏 API）；构建身份（GA 摘要）与能力信息。
- 类解析：命名空间+类名；精确名 → 按 GA 摘要绑定的别名（可选快速路径）→ 结构化定位（类=不变量字段/ctor 签名唯一匹配）。失败可区分错误。
- 方法解析：类 + 方法名 + 参数个数/类型/返回；字段解析：类 + 字段名。
- 字段读写：i8/i16/i32/i64/f32/bool/指针/String/ValueType/字节块；静态字段；对象字段；实例所属类判断；字符串读取/创建；对象创建；数组与 List（长度、元素）；方法调用（静态/实例）。
- 错误码字符串：`class_not_found` `method_not_found` `field_not_found` `class_ambiguous` `method_ambiguous` `structural_unavailable` `structural_limit` `abi_unsupported` `field_type` `instance_type` 等。
- Codex 的功能模块只通过该 trait 与 `HookRegistry` 访问游戏；不得内嵌混淆名/别名/结构锚点数据。

## 4. 钩子与安全模块

- `HookRegistry`（Codex）：x64 detour/trampoline，支持最多 20 个整数参数、xmm 浮点参数、浮点/整数/指针/void 返回、before/after 阶段、入参改写、短路、返回值改写、冲突检测、所有权账本、恢复校验、卸载。
- 安全模块（DSH）：`features/security.rs` 实现 X01 与 X02 六域；调用 `HookRegistry` 与 `Runtime`。共享 crate 的 `sanitize.rs` 放战报/结算/RPG 等出网字段净化的纯逻辑（输入 `serde_json::Value`/数值）。
- 共享 crate 的 `SecurityOptions`（Codex 定义）：`X01`（模式 off/auto/manual + 手动参数）、`X02` 六域开关、确认态。UI 用通用列表渲染安全项（名称/说明/开关/回执），文案来自 `security.json`。

## 5. 数据文件

- `mods.json`（Codex）：36 个修改项 UI 描述符（id、key、title、group、kind、范围/预设/默认值、target、risk 等）。schema 在共享 crate 定义并有测试校验；每个已实现修改项必须有 UI 入口。
- `security.json`（DSH 填内容）：`{ "domains": [{id,title,description}], "rows": [{mod_id, mod_title, fields, sanitize, status, evidence}] }`（或等价结构；schema 由 Codex C1 定义）。`status ∈ covered|partial|uncovered|na`。
- `aliases.json` / `structural.json` / `il2cpp-api-names.txt`（DSH）：仅被 native 运行时模块内嵌使用。

## 6. Tauri 命令（Codex）

`game_enhancement_state`、`game_enhancement_preflight`、`game_enhancement_save`、`game_enhancement_apply`、`game_enhancement_pause`、`game_enhancement_stop`、`game_enhancement_clear_safety`、`game_enhancement_hotkey`。

- 真实会话需显式许可（`real-consent.json`，默认关）；不自动启动游戏；注入 `CreateRemoteThread`+`LoadLibraryW` 调 `NeoGame_AttachV1`。
- 页面只同步用户主动更改的设置，开关和选项立即更新，连续数值输入停止 180 毫秒后更新。无效输入保留在当前控件，不阻塞其他设置。
- `save` 使用 `{draft, gameDir, revocation}` 持久化更改。后两项来自当前页面状态，用于拒绝切换安装或撤销许可前的旧请求。连接许可仍单独使用 `{realEnabled, gameDir?}`。
- 已连接时，页面在写入成功后自动调用 `apply`。直接操作修改或安全控件即确认该项更改。等待连接或暂停时，工具箱在本次运行内保留这些更改，连接或恢复后再应用。单纯读取旧偏好不会触发应用。
- 一次性操作单独确认并执行，不进入设置队列。清除安全设置仍需确认，急停取消排队的更改。
- 急停/总停用可靠（页面按钮 + 全局热键 + 独立通道）。
- 状态/回执/热键/覆盖矩阵随 `state` 返回；不提供离线演练命令。

## 7. 命名管道协议（Codex 定稿）

- 命名管道（如 `\\.\pipe\lcta-neo-game-enhancement-<pid>`）+ 独立停止事件；JSON 行协议，带协议版本。
- 消息至少：握手、订阅/心跳、快照（回执/状态/目标信息）、应用选项、暂停、停止/急停。
- 协议类型放共享 crate，两端共用。

## 8. 边界

- 安全（X01/X02）业务逻辑、反混淆数据/绑定/解析器、安全覆盖数据：DSH。
- 其余全部：Codex。
- Codex 的卡与代码注释不引入：安全净化规则、混淆名/别名/结构数据、旧 LCTA 输入反检测内容。
