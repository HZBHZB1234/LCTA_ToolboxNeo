# neo-game-native

Windows x64 MSVC 原生宿主。构建命令为 `cargo build -p neo-game-native --release`，产物为 `neo_game_native.dll` 和 rlib。测试命令为 `cargo test -p neo-game-native`。其他平台仅保留可编译接口，Attach 及安装钩子返回不支持。

## PortableLethe 启动兼容

桌面端从游戏目录的 `doorstop_config.ini` 识别启用的 PortableLethe，支持 `[PortableLethe] il2cpp_ready = event-v1` 和指向 `BepInEx\core\PortableLethe.Shim.dll` 的旧配置。未启用且本次进程没有事件时，沿用原有初始化观察流程。

桌面端在后台只读检查 `Local\PortableLethe.Ready.v1.<pid>.<created>`。PID 使用十进制，创建时间使用原始 FILETIME 的 16 位小写十六进制。模式选择期间没有连接超时，撤销许可、紧急关闭或游戏退出会结束等待。旧版框架如果始终没有发出事件，请更新 PortableLethe 后重启游戏。单独修改配置无法提供该事件。

事件置位后，原生组件用自身进程身份再次检查，随后仍需通过程序集导出结构校验。就绪事件不代表场景或所有插件均已加载。

## 给桌面端的 V1 约定

唯一 DLL 导出为 `unsafe extern "system" fn NeoGame_AttachV1(input: *const AttachV1) -> u32`。在 loader lock 外调用。没有自定义 DllMain。输入必须在调用期间完整可读，宿主立即复制整条记录。使用 `#[repr(C)]`、小端、自然对齐，大小为 408 字节。

| 字节偏移 | 字段 | 约定 |
|---|---|---|
| 0 | size: u32 | 408 |
| 4 | version: u16 | 共享 PROTOCOL_VERSION，当前为 1 |
| 6 | reserved: u16 | 0 |
| 8 | host_pid: u32 | 控制端进程 PID |
| 12 | timeout_ms: u32 | 1 至 120000，分别约束就绪等待、连接、握手和写入等待 |
| 16 | host_created: u64 | 控制端进程创建时间，GetProcessTimes 返回的 FILETIME 高低位拼合原值 |
| 24 | pipe_name: [u16; 192] | UTF-16，以 NUL 结束 |

管道名为 `\\.\pipe\lcta-neo-game-enhancement-<宿主DLL所在进程PID>`，可附加以连字符开头、仅含 ASCII 字母、数字和连字符的会话后缀。独立手动复位事件名为 `Local\<去掉管道前缀后的名称>-stop`，保留会话后缀。由 DLL 创建，控制端打开、置位并关闭。已存在同名事件或管道会拒绝启动。控制端要保持原进程存活。管道拒绝远程连接，并核对实际客户端 PID。PID 与创建时间校验用于绑定本机进程身份，桌面端仍须自行执行用户许可检查。

| 状态码 | 含义 |
|---|---|
| 0 | 已启动，或同一宿主、同一管道重复调用 |
| 1 / 2 / 3 / 4 | 参数错误 / 版本不符 / 宿主无效 / 正在初始化或已有其他会话 |
| 5 / 6 / 7 | 停止事件失败 / runtime_unavailable / init_timeout |
| 8 / 9 / 10 | 管道失败 / 线程启动失败 / 已停止 |
| 11 / 12 / 13 | restore_incomplete / 平台不支持 / 内部错误 |

就绪后才注册模块。控制线程完成默认配置并派发 Ready 后返回成功，后续连接错误由线程处理。连接断开、控制端进程退出、停止事件置位或收到停止帧均触发清理。停止事件在等待连接和读写受阻期间也能生效，轮询间隔至多 10 ms，功能回调和绑定操作必须自行限制耗时。恢复不完整或线程异常退出后阻止再次启动。调用方应保持 DLL 加载到进程结束，管道断开本身不能证明所有回调已经退出。

### 管道帧和状态

使用共享库重导出的 `Message::to_line/from_line`，UTF-8 JSON 行，含换行最多 64 KiB。错误编码、帧或版本会断开连接并清理。单客户端。所有状态变化在控制线程串行执行。

* Hello 得到 Welcome。Subscribe 立即得到 Snapshot，随后每 250 ms 推送快照。重复 Subscribe 可主动刷新。Heartbeat 原样回送 sequence。
* Apply 先在副本上执行 `ActiveOptions::apply`，逐项检查变更和动作是否已注册，再配置功能、按请求顺序分派动作。全部成功才发布 generation 并回送 Applied。Rejected 带请求 generation 和字段错误。配置失败时停用并恢复上一版，保留失败回执。动作失败时先前动作可能已执行，会话进入 Failed，阻止重放。
* Pause(true) 恢复原值并解除订阅和钩子，保留 active。暂停中拒绝 Apply。Pause(false) 只重新配置持久选项。成功响应为 Snapshot。
* Stop 和 EmergencyStop 可在握手前发出。先清理，再尽力发送最后一帧。紧急停止应同时置位独立事件，事件路径不等待 UI 读取或应答。恢复失败保留每项错误。清理在仍持有账本时可重试。

## Runtime 和 DSH 替换边界

`runtime.rs` 定义 `Runtime: Send + Sync` 与 `Result<T> = Result<T, Error>`。错误通过 `Error::code()` 或 Display 给出稳定字符串。默认方法统一返回 `runtime_unavailable`，真实实现按能力覆盖。

* `binding.rs` 提供 `bind() -> Result<Arc<dyn Runtime>>`。绑定阶段禁止调用未就绪的游戏 API。`wait_ready(Duration) -> Result<()>` 须在限时内返回，超时为 InitTimeout。就绪前其余操作必须拒绝。绑定层负责线程附着、线程亲和性、对象寿命和句柄有效性。`build() -> Result<Build>` 提供 GA 摘要和结构解析、调用、钩子、字段能力。
* `members.rs` 为绑定层内部定位实现。模块只使用 `class(namespace, name)`、`method(class, name, &[Type], returns)` 与 `field(class, name)`；安全桥接的混淆类另用 `locate_class` / `field_target_class` / `base_class` 按结构不变量和字段类型关系定位。参数列表长度即参数个数。实现内部处理精确名、结构匹配和关系匹配，区分缺失、歧义、结构条件不可用和超限；不内置混淆类名，也不按游戏构建摘要门控。所有句柄都是当前会话内的不透明非零标识，功能层不得解引用。
* `Slot { field, on: Receiver::Static | Receiver::Instance(object) }` 用于 read、write 和 compare_exchange。Value 支持有符号整数、f32、布尔、指针、可空字符串和对象、带类的值类型和字节块。实现须校验类型、长度、实例和写屏障。`compare_exchange(slot, &expected, &next) -> Result<bool>` 必须在字段所属线程或等效同步范围内比较并写入，按 Value::same 比较浮点位模式。false 或错误不得写入。
* `is_instance`、`read_string/new_string`、`new_object`、`len/element(Collection::Array | Collection::List, …)` 负责对象和集合访问。`call(method, receiver, &[Value], CallMode::Invoke | Direct)` 返回 Value，含 Void。拒绝未知 ABI。
* `target(method) -> Result<Target>` 由绑定层验证实际签名和入口寿命。必须提供 PatchGate，在安装和恢复时阻止并发进入、等待在途调用退出，并保持独占直到 PatchGuard 释放。无法保证时应拒绝安装。不得在回调中申请该独占权。
* `features/security.rs` 保持 `register(&mut Features) -> Result<()>`，按共享 SecurityId 各注册一次。使用相同的 Runtime、FeatureContext 与 Output，写入对应回执和 SecurityReadback。当前桩对默认关闭配置无操作，对尝试启用的相应 ID 返回未绑定错误。

## 添加功能

1. 在 `src/features/` 实现 `Feature: Send`，用 `id() -> FeatureId` 指定唯一回执键，在 `features::register` 调用 `features.register(module)?`。参考仅在测试中编译的 `features/tests.rs`。
2. `configure(&mut self, &mut FeatureContext, &Options) -> Result<()>` 会在首次启动、选项变化、恢复或回滚时重复调用。自行记录启用态和订阅句柄，保证幂等。关闭单项时取消订阅、卸载钩子并调用 ctx.restore()。一次性操作放在 `action(ctx, &Action)`，按 receipt_id 路由。
3. 通过 ctx.runtime 访问运行时。ctx.write 记录从首次原值到最后写入值的变化，最多 1024 个字段，字符串或二进制值每份最多 4096 字节。不同所有者或外部改值会触发 state_conflict。恢复时核对现值并回读验证，冲突条目保留供重试。持久变更使用该账本。
4. 使用 ctx.subscribe 和 ctx.emitter() 连接 Ready、场景、战斗、回合、单位事件。派发取订阅快照，在锁外执行。回调内只更新计数器或排队。通过 `ctx.out` 和 `feedback(&self, Output)` 写入每项 Receipt、共享 TargetInfo 和 SecurityReadback。避免覆盖其他模块负责的字段。
5. `stop(ctx) -> Result<()>` 负责模块自己的资源，允许重复调用。框架还会按所有者移除订阅、卸载钩子、恢复字段，失败记入 restore_incomplete。各模块都要在回调结束后才能释放相关资源。

## Win64 钩子

`ctx.install(target, callback)` 返回独立 Subscription，`ctx.uninstall(handle)` 按所有者恢复。回调为并发安全的 `Fn(&mut Call)`，Before 用 set_arg 改写入参，用 set_result 短路，After 仍会运行，可再次 set_result 改写返回。void 使用 None。整数、指针和浮点用原生低位表示，浮点使用 to_bits/from_bits。回调必须保证外部函数的值域、指针寿命和跳过调用后的语义安全。

* 支持 MS x64 固定签名，最多 20 个物理参数槽，包含实例、隐式指针及浮点参数。前四槽按位置取通用寄存器或 XMM，其余走栈。支持 f32、f64、整数、指针、void 返回，以及 Win64 单整数槽传递的 1、2、4、8 字节无填充简单结构。其他结构、隐藏返回缓冲区、向量调用、可变参数和跨跳板展开异常均不支持。
* iced-x86 解码并重定位覆盖至少 5 字节的完整直线指令，包括可重定位的 RIP 相对寻址。需要可用的邻近内存，目标序言中不能有其他跳入点。遇到跳转、断点、过短序言、重叠安装、无法重定位或无独占条件时拒绝安装。每个入口仅一个安装者。
* 恢复前核对安装字节，恢复后刷新指令缓存并校验。若入口已被其他代码改动，拒绝覆盖。最终仍无法恢复时保留可能被引用的跳板与回调，避免悬空执行。
