# LCTA Toolbox Neo
<!-- Last updated: 2026-12-29 -->

[下载最新版本](https://github.com/HZBHZB1234/LCTA_ToolboxNeo/releases/latest) · [反馈问题](https://github.com/HZBHZB1234/LCTA_ToolboxNeo/issues)

独立的 Windows x64 汉化工具。Rust 处理本地文件、部署和翻译，Vue 3 通过 Tauri 2 显示界面。当前版本为 0.6.0，支持导入 Neo 0.4 的单服务配置。

![首页布局，界面测试数据](docs/home.png)

## 新工作台预览

当前分支 `feat/neo-studio` 基于 0.6.0 开发。上方下载链接指向公开发行版。本地构建产物在 `release/LCTA_ToolboxNeo.exe`。

- 主窗口和独立启动器使用自绘顶栏。点击右上角的布局图标，或按 Ctrl + Shift + B，可切换带图标的顶部或侧边导航。
- 翻译工作台默认使用简约版。打开 JSON 后直接进入校对，也可以扫描当前汉化中的缺失和变更。增量补译完成后，确认「启用补译包」才会切换游戏语言包。
- 需要拖动卡片、连接模型或查看译文沿线路回传时，在「设置 → 翻译偏好」开启「翻译工作台画布」。回到工作台后可用「并发回放」体验三条模拟线路。关闭画布会保留已保存的布局。
- 在「配置路由」选择仅主模型、按序回退或并行分流。任务开始前会列出接收文本的账号。监视器可以按线路查看模型响应、耗时和回传短句。
- 两种视图共用译稿、任务和模型配置。校对时可插入术语、检查结构和批量保存。详见[工作台操作、隐私和快捷键](docs/studio.md)。

![默认简约版，界面测试数据](docs/simple.png)

<details>
<summary>可选画布 · 查看三条线路并行翻译</summary>

![Windows 客户端，三条本机模拟线路处理合成原文](docs/studio.png)

</details>

## 0.6.0 共享翻译引擎

- 提供 [Linux 和 Windows x64 命令行引擎](docs/engine.md)。自动更新任务可以直接使用 Release 中的预编译文件。
- 在「设置 → 模型服务」保存两个以上账号后，可启用自动回退、选择备用模型及调整先后顺序。任务中显示当前账号和回退原因。
- 桌面程序和 CLI 共用字段解析、技能保护、专名预译、翻译记忆和并发调度。DeepSeek 并发上限 2000，OpenCode Go 上限 20。

## 0.5.0 模型服务

- 「设置 → 模型服务」只列出已添加的账号。点击「添加内置供应商」从 18 个预设中选择，也可点击「添加自定义供应商」接入中转或本机服务。
- 添加账号时获取模型列表，支持搜索、收藏、最近选择和手填 ID。工作台可以直接切换账号和模型，每次翻译固定使用一组选择。
- 「测试连接」检查目录访问。「测试翻译」需确认后才发送内置技能样本，可能消耗额度。用量按账号、模型和币种分开。
- [查看供应商清单、配置方法和迁移说明](docs/providers.md)。

## 0.4.0 翻译更新

- 工作台在翻译正文前统一专名。角色、组织、状态、技能和界面术语分域匹配，长剧情共享说话人和章节摘录。
- 技能和状态增加强度、层数、硬币序号、倍率、条件边界与上限检查。高亮数值可随中文语序移动。未通过的结果留给人工复核。
- OpenCode Go 的 DeepSeek Flash 在初译和简单复核时关闭推理，复杂机制复核使用低推理。原有 OpenAI 兼容服务使用通用请求。
- 增加[历史回测工具及实测说明](docs/replay.md)，回测不会覆盖游戏或现有工作台。

## 0.3.0 更新

- 首页自动识别游戏，确认后可一键安装 LCTAAU，也可以撤销。支持拖入单个游戏目录、汉化包、字体和原文 JSON。
- 汉化管理将来源、当前语言包和字体放在同一页。启动器使用同一来源。本地导入支持 ZIP、7z 和文件夹。
- 工作台支持增量补译、单个文件、目录、全量原文与继续任务。对同一 ID 的原文变动进行快照比较。翻译和复核共享并发上限。
- 当前文本增强使用本地规则处理技能排版、气泡、加载提示和事件说明。启动器统一控制启动时的自动操作。其他工具在设置中。
- 支持迁移和还原游戏专用 Unity 缓存。未提供模组加载或自定义美化集。

![汉化管理，界面测试数据](docs/packages.png)

## 0.2.0 更新

- 独立启动进度窗口和无界面模式，支持准备阶段取消、游戏运行计时、异常退出日志归档。
- 官方全量 AssetBundle 清单扫描、并发预下载、可验证的断点续传，兼容迁移到其他盘的 Unity 缓存根目录。
- UnityFS 和 .assets 的 TextAsset 提取、修改、重打包以及独立读回校验。原件不被覆盖。
- 支持更新签名校验和安装后检查。
- 工作台显示每个模型累计输入、输出和估算费用，增加按说话人匹配的角色提示。

![启动器进度窗口，界面测试数据](docs/launcher.png)

## 运行

只需 LCTA_ToolboxNeo.exe 和 Windows 系统 WebView2 Runtime。当前分支可用 `./build.ps1` 构建。无需 Python、Node.js 或外部解压工具。移动 EXE 时请更新指向该程序的 Steam 启动选项。为避免同时修改工作台草稿，只允许一个主窗口。Steam 模式可单独运行。

启动时会从 GitHub Releases 后台检查并下载签名更新。发现新版后可选择「安装」「忽略」或「不再提示该版本」。只有选择安装才会重启，详见[发布与更新](docs/release.md)。

1. 从设置检查游戏目录。自动检测读取 Steam 库清单，也可选择包含 LimbusCompany.exe 的文件夹。普通设置、启动器选项和文本增强修改后自动保存。
2. 退出游戏。可在首页一键启用 LCTAAU。它是维护者基于零协会制作的完整预翻译包，获取时不会合并其他汉化或调用模型。也可在「汉化管理」选择零协会、OurPlay 标准版或趣味版，确认「下载并启用」。已有本地包可直接导入并启用，启动前自动更新会随之关闭。手机包可以单独转换，详细覆盖记录见 logs/ourplay.json。
3. 需要换字体时，在汉化管理选择系统字体或导入独立的中文 TTF、OTF。退出游戏后操作。Neo 立即替换当前汉化的正文与标题字体，之后安装、切换与恢复语言时自动沿用。未选择字体时优先使用包内或现有字体，在线获取缺少字体的包时会尝试下载默认字体。
4. 从「翻译工作台 → 高级设置 · 自定义翻译源」可试用技能示例和离线规则。选择真实的 KR_、EN_ 或 JP_ 游戏原文会匹配其他语言、等级和硬币。以游戏当前中文包的 BattleKeywords 为术语来源。增量补译扫描本地韩文和当前语言包，需先启用中文包。
5. 如需联网翻译，在设置中添加供应商并选择模型。自定义服务支持 OpenAI Chat Completions 和 Anthropic Messages。远程地址要求 HTTPS。密钥按当前 Windows 用户加密，并绑定账号与服务地址。离线处理、扫描和工作台离线示例不会向模型发请求。
6. 模型翻译和逐条重译需在界面中确认，会向选定服务发送文本、命中术语和上下文，按供应商计费。精校会请求第二轮审校。取消后停止派发模型请求，已送达的请求仍可能计费。通过校验的译文保留在记忆库，批量任务中断后可点“继续任务”。
7. 核对译稿。未处理或未通过结构校验的记录会拦截导出。单文件导出后，返回翻译工作台选择「合并并生成完整包」。增量批次全部通过时自动生成。只合并最近一次成功导出的文件或批次。检查结果后点击「启用补译包」，可在汉化管理切回原包。历史输出留在 translations/output。公告另存到 translations/notices。
8. 启动器可在退出 Steam 后备份并写入当前账号的启动项，也可手工复制命令。启动前的汉化更新、原文预下载、全量资源预下载和公告同步均默认关闭。启用汉化自动更新可能会切换当前语言包。自动更新或预下载失败时会记录日志，继续使用原有资源。

## 数据和撤销

所有应用状态都位于 %APPDATA%\LCTA_ToolboxNeo。系统 WebView2 使用 cache/webview。config.json 不存放明文密钥。database 包含翻译记忆、任务历史、加密凭据和安装记录。translations 存储工作台、上一份草稿、补译清单及输出。packages 和 fonts 分别存储语言包和所选字体的副本，backups 用于回退，cache 可用设置中的清理功能部分清空。

安装和切换汉化、调整文本增强或字体、写入 Steam 启动项和同步公告都会改动游戏或 Steam 读取的文件。文本增强自动应用于单独的副本，有未保存的译稿时会等待。先在对应页面还原，再删除应用数据。不要直接删除 backups 或 database。游戏运行时不执行语言包切换。设置中“资源与其他工具”的公告同步只处理已有的本地公告详情，使用 notice.lcta.top。网络诊断只测试 HTTPS 连接，预下载仅为程序自身选择解析结果中的可用 CDN 节点，不修改系统 hosts。

## 开发

需要 PowerShell 7、Node.js 24、Rust MSVC 工具链、Visual Studio C++ Build Tools、Windows SDK、WebView2。

```powershell
npm ci
npx playwright install chromium
./build.ps1 -Check
./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe
node ./tools/studio-smoke.mjs
```

快速构建用 ./build.ps1。前端资源由 Vite 构建后嵌入 EXE，直接运行 Cargo 前先执行 npm run build。开发环境可以设置 CARGO_TARGET_DIR 将编译缓存放在其他盘。CI 工作流调用相同脚本。Playwright 也接受 NEO_CHROME 指向已有 Chromium 可执行文件。

## 文档与授权

[启动与资源](docs/resources.md) · [发布与更新](docs/release.md) · [设计记录](docs/design.md) · [模型服务](docs/providers.md) · [翻译规则](docs/translation.md) · [验收记录与范围](docs/verification.md)

独立社区项目。项目原创代码按 [MIT](LICENSE) 授权。第三方库、游戏及汉化资源的权利归各自作者所有。零协会译文由 Localize Limbus Company 按 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) 发布，使用、修改和分发相应内容请遵守署名、非商业和相同方式共享条件。参阅[开发者须知](https://www.zeroasso.top/docs/devNotes)。界面内置 [Google Sans Flex 字体](frontend/assets/Google-Sans-Flex-LICENSE.txt) 和 [Lobe Icons 供应商图标](frontend/assets/providers/README.md)。仓库不附带游戏原文、汉化包、游戏用字体、用户日志或模型密钥。发行前需复核所有依赖及内容的分发许可。
