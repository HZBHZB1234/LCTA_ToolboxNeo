# LCTA Toolbox Neo 开发记录
<!-- Last updated: 2026-12-29 -->

新建仓库，Windows x64，Vue 3 + TypeScript + Tauri 2。独立发布一个 EXE，使用系统 WebView2。应用数据、导入副本、日志、备份和浏览器缓存均位于 %APPDATA%\LCTA_ToolboxNeo。用户选择启用汉化、字体或增强时会部署到游戏路径。旧工具箱不参与升级、旧配置迁移或运行。

## 产品范围
首页显示就绪条件和主操作。汉化包按版本管理。翻译工作台负责读取 KR/JP/EN，关联同技能的等级和硬币，在应用前呈现诊断。启动器的联动开关只保留一处，工具收入设置。模组加载暂不纳入范围。界面使用冷灰和纸白作为基底，蓝色标记操作和选中状态，提供可选的键盘搜索、浅色、深色和跟随系统的主题。移除旧规则编辑器、通用下载器、音频工具、旧桥接接口和自定义主题。

主窗口和独立启动器共用自定义标题栏。拖动标识或顶部空白处移动窗口，双击主窗口标题栏可最大化或还原。弹窗打开时保留窗口控件。关闭主窗口前会写入尚未保存的偏好，关闭启动器则根据启动阶段取消准备、隐藏窗口并继续监控，或退出错误报告。

## 实现顺序和验收
1. 验证单文件构建、离线启动、真实 UnityFS 读取、运行目录隔离。
2. Rust 独立翻译库，文件分类、稳定定位、保护引擎标签、强度层数及数值边界、角色风格、同名多 ID 和可复用译文。自动生成与人工验收分离。
3. 桌面服务处理凭据、长任务、导入、部署、恢复和启动。界面展示结果，禁止开放任意 shell。
4. 离线样本、临时目录回滚测试、模拟模型请求、桌面冒烟和 release 检查。没有证据的效果指标不宣称达标。

## 资料
[零协会技能规范](https://www.zeroasso.top/docs/translate/skills)、[标点](https://www.zeroasso.top/docs/translate/punctuation)、[角色语言](https://www.zeroasso.top/docs/translate/sinnerstyle)、[开发者须知](https://www.zeroasso.top/docs/devNotes)。零协会译文由 Localize Limbus Company 按 CC BY-NC-SA 4.0 发布，客户端随附带许可的零协会加载提示，见 [来源与许可](../src-tauri/resources/llc/README.md)。代码库不打包完整游戏汉化、游戏用字体、游戏文件或密钥。只从本地已获授权的材料和公开发布渠道使用，不直连其下载服务。

## 工作台分支

[操作说明](studio.md)包含接线、路由策略、校对和键盘操作。网络视图参考 [Magpie 路由组](https://usemagpie.ai/docs/zh/routing-groups) 的连接关系和状态展示，将操作落在真实的原文、规则、模型、校验、译稿及回传记录上。主窗口和独立启动器均关闭系统装饰，保留常用的拖动、窗口控制及防误关闭操作。

- 默认显示 `SimpleDesk.vue`。仅在「设置 → 翻译偏好」启用画布后才异步加载 `Network.vue`。两种视图共用任务、校对会话、增量补译和并发监视器。画布和命令搜索对旧配置均默认关闭。
- `frontend/preferences.ts` 只提交变更字段。设置写入与前台命令串行执行，保存期间的新修改会继续写入。增强应用会等待未保存的译稿，切换活动汉化后再刷新工作台。
- `frontend/studio/board.ts` 以可移动区域为基准保存卡片坐标，缩放窗口时重新计算。鼠标拖动每帧最多写入一次坐标，重排时卡片和连线共用同一帧几何数据。回放和接线使用独立的临时布局。
- `frontend/studio/wiring.ts` 暂存连接顺序，显式应用后复用路由配置命令。`Connections.vue` 只采样当前真实任务或明确选择的离线回放。每条线路最多一条动画在途及一条等待显示，画面最多同时显示 12 条回传标签。监视器独立保留最近 32 批。
- `frontend/studio/session.ts` 保存跨页面的暂存编辑，`queue.ts` 分片搜索，`VirtualList.vue` 仅渲染可见行及相邻缓冲区。设置页和工作台共用同一套供应商组件。
- `crates/engine/src/workbench/scheduler/router.rs` 按账号维护连接池、窗口、限额和统计。队列以原文位置合并，写入记忆时使用实际处理账号的作用域。离线处理跳过模型连接池。
- `crates/engine/src/workbench/revision.rs` 根据文件、位置、原文和旧译文核对修订，返回变更条目。热缓存只保留一个草稿，超过 24,000 行或序列化缓冲区超过 12 MiB 时不保留。复用前逐字节比对磁盘内容。
- 界面字体和供应商图标由本地文件加载。许可文件位于 `frontend/assets`，客户端「设置 → 关于」也可查看。

## 0.6.0 共享核心

[neo-engine](engine.md) 面向桌面和命令行。原 workbench 目录、模型预设及协议、数据库读写和任务状态都位于 crates/engine/src。Tauri 负责 Windows 的账号保护与桌面操作。CLI 从环境变量读取密钥并接收可复现的文件系统任务。预译和正文共用连接池，账户切换后独立计量。下列版本记录中的路径按当时布局保留。

## 0.5.0 模型服务

| 入口 | 职责 |
|---|---|
| frontend/Providers.vue、services.css | 设置页和工作台共用同一账号、模型选择器和弹窗。内置列表只在添加时显示，等待后端状态刷新后解锁 |
| src-tauri/src/providers/catalog.json | 按供应商 ID 定义地址、协议、地域、计费单位与可信站点 |
| src-tauri/src/providers/mod.rs | 通过 provider 命令处理添加、更新、删除、当前选择、测试和收藏。将选中账号应用到当次 Config，返回界面时去除密钥和密文 |
| src-tauri/src/providers/models.rs | 读取目录、分页、校验、去重、提取模型能力和可识别的价格。解析成功后才替换旧目录 |
| src-tauri/src/providers/wire.rs | 组装认证头、协议路径和推理参数，统一响应结构与错误信息 |
| src-tauri/src/workbench/scheduler.rs | 每个任务首次联网时取得凭据，预译、正文和复核共用一个请求目标和连接池 |
| src-tauri/src/storage.rs、workbench/memory.rs | 升级用量表，按账号、模型、协议及上下文隔离记忆 |
| tests/providers.spec.ts、src-tauri/src/providers/tests.rs | 覆盖空状态、多账号、目录不可用、凭据绑定、两种协议、用量和迁移 |

`database/providers.json` 是账号设置的唯一依据。对话框保存后立即生效。常规设置保存时用当前账号覆盖旧表单中的服务字段，避免切换模型后被其他设置写回。首次打开已有 Neo 配置时按文件锁串行迁移，先原子保存账号，再移动可解密且重新加密成功的旧文件。删除最后一个账号也保留空的账号文件，防止再次导入。详细用法见[模型服务](providers.md)。

## 0.4.0 翻译实现

| 模块 | 职责 |
|---|---|
| crates/translation/src/mechanics.rs | 从原文提取效果、触发条件、阈值、作用对象、上限和硬币序号。确定性句型与校验共用单位表 |
| crates/translation/src/protection.rs | 每条文本独立生成保护标记，按主语言恢复标签、格式与参数，检测错误序号 |
| src-tauri/src/workbench/dictionary.rs | 按语域和原文上下文匹配。跳过标签内部文本，隔离同名异译和常见歧义 |
| src-tauri/src/workbench/planning.rs | 提取名称、批量预译、建立任务内索引，为长剧情准备角色与场景摘录 |
| src-tauri/src/workbench.rs、workbench/scheduler.rs | 服务参数、批内编号、共享请求额度、异常结果审校、写入与复用前再验证 |
| tools/history.py、src-tauri/src/historical.rs、tools/compare.py | 隔离历史节点、按字段执行回放并生成 HTML、CSV 和汇总 JSON。仅供开发测试 |

## 0.3.0 模块

| 路径 | 职责 |
|---|---|
| frontend/App.vue、Workbench.vue、bridge.ts | 来源与字体、任务确认、翻译范围、并发和限流、进度 |
| src-tauri/src/network.rs、packages.rs | 发布资产识别、下载校验、版本复用、独立目录部署与回退 |
| src-tauri/src/ourplay.rs | 手机哈希包与桌面记录对齐、冲突回退、覆盖报告 |
| src-tauri/src/fonts.rs | 系统字体和本地导入、中文字形验证、字体副本与替换 |
| src-tauri/src/enhancements.rs、presets.rs | 指定调爪资源与内置技能样式，仅在临时副本中应用 |
| src-tauri/src/migration.rs | 游戏专用 Unity 缓存迁移、校验与还原 |
| src-tauri/src/gaps.rs、workbench/dictionary.rs | 增量快照、任务范围、断点和术语匹配 |
| src-tauri/src/workbench/scheduler.rs | HTTP 连接池、并发额度、退避、审校、失败拆分及独立写入线程 |

拖放事件由 Tauri 主窗口接收，预览界面仅能确认对应的单次令牌。应用不执行第三方资源附带的脚本。启动器与手动操作调用同一下载及部署流程。文本增强追踪原始包，重复应用从原始数据重新生成。工作台合并前按导出清单逐个复核摘要，避免误带其他旧文件。

## 0.2.0 新模块

| 文件 | 边界 |
|---|---|
| frontend/Launcher.vue 与 src-tauri/src/launcher.rs | 独立窗口、启动、退出监控和日志归档 |
| src-tauri/src/transfer.rs | 检查断点验证器、HTTP Range、响应长度和重试 |
| src-tauri/src/bundles.rs | 资源清单、映射、缓存状态和原子写入 |
| src-tauri/src/repack.rs | 提取清单、TextAsset 写回、读回校验和测试时的跨库验证 |
| src-tauri/src/update.rs 与 tools/sign-release.ps1 | 可信签名、清单下载、本地导入、替换及失败还原 |

用户操作和 Steam 启动器共用准备逻辑。启动器进程使用独立的 WebView 数据目录。游戏修改和更新操作通过数据目录中的文件锁协调。发布签名使用操作系统保护的本地密钥，程序仅嵌入公钥。

## Unity 类型表去重

UnityFS 是资源容器，里面的序列化文件有自己的对象布局。旧版在读取时走 unityfs 的完整对象解析器，写回时走 unity-asset-binary，前者的静态类型表和后者的版本库同时进入 EXE。两份数据表达的概念相似，二进制编码和引用方式不同，链接器无法自动把它们合并。

现在 unityfs 仍然负责打开和解压容器。src-tauri/src/unity.rs 的 collect 调用 repack::serialized，复用写入器的类型表和 Unity 6 版本兼容逻辑。只解码 class ID 49，读取 m_Name 与 m_Script。完整旧解析器位于 src-tauri/examples/common/reference.rs，供探针和测试使用。发布程序不再引用这条对象解码路径，链接器可以排除相应的静态表。详见[资源处理](resources.md)。

## SQLite 的用途与取舍

数据库在 %APPDATA%/LCTA_ToolboxNeo/database/neo.db。rusqlite 使用 bundled 功能，客户端不需要独立数据库服务。数据库结构由 src-tauri/src/storage.rs 中的 db 创建。配置、工作台草稿、语言包、备份、API 凭据都另行存放。

| 表 | 读写及收益 | 判断 |
|---|---|---|
| memory | 工作台按主键精确查找已校验译文，人工修订标为 manual，自动写入不覆盖同键的人工译文 | 长期使用翻译工作台时最有价值 |
| usage_log | 保存用量和按当时价格计算的费用估算，界面按账号、模型和币种汇总 | 保留未报告用量或缺少单价的响应计数，同名模型可分开统计 |
| jobs | 主程序和启动器追加操作结果，界面显示最近 60 条 | 可以用有容量上限的日志代替，当前显示上限不限制表内记录数 |

纯翻译规则和游戏启动本身不要求 SQL。当前应用初始化、翻译记忆和用量记录直接依赖数据库，直接移除会导致功能失效。保留 SQLite 可以共享主键查询、事务和并发访问能力。按本次对照构建的链接映射估算，SQLite 及其 Rust 封装的代码和只读数据约占 1.5 MiB。这个数值不等于移除数据库后的实际净节省。

### 翻译记忆与 SQLite 批处理

src-tauri/src/workbench/memory.rs 负责计算上下文摘要、匹配旧记录、按批提交模型译文。界面字段、技能或状态记录、剧情邻近行分别使用不同的上下文范围，详见[翻译引擎](translation.md)。

模型批次按文本分类和估算用量划分。自动翻译、审校和结构检查完成后，仅为通过校验且非空的结果开启一次短事务，使用缓存的 SQL 语句写入。人工记录优先。取消后停止派发并提交已经进入写入队列的结果。写入错误回滚当前事务，先前已提交的结果仍在。模型请求和文件写入不持有事务。用量记录继续按服务响应记账，独立于译文是否通过审校。单条人工保存仍即时写入。读取失败会向上返回错误，只有查询确实无记录时才视为未命中。

可以运行以下本地磁盘对照测试。它使用临时 SQLite 文件和合成文本，不调用模型。

```powershell
cargo test --locked --release -p lcta-neo compare_commits -- --ignored --nocapture
```

每组写入 120 条，预热一轮后测量五轮，交替执行新旧实现，校验最终 1,440 行。分批方案调用正式写入函数，每 12 条提交一次。结果受磁盘及系统负载影响，不能用来推算模型响应或完整翻译的加速倍数。
