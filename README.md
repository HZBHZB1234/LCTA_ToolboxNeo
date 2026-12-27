# LCTA Toolbox Neo
<!-- Last updated: 2026-12-28 -->

独立的 Windows x64 汉化工具。Rust 处理本地文件、部署和翻译，Vue 3 通过 Tauri 2 显示界面。当前版本为 0.2.0，无旧版配置迁移。

![首页布局，界面测试数据](docs/home.png)

## 0.2.0 更新

- 独立启动进度窗口和无界面模式，支持准备阶段取消、游戏运行计时、异常退出日志归档。
- 官方全量 AssetBundle 清单扫描、并发预下载、可验证的断点续传，兼容迁移到其他盘的 Unity 缓存根目录。
- UnityFS 和 .assets 的 TextAsset 提取、修改、重打包以及独立读回校验。原件不被覆盖。
- 支持签名清单、HTTPS 自动检查、本地导入和安装后检查。未配置公共发布地址。
- 工作台显示每个模型累计输入、输出和估算费用，增加按说话人匹配的角色提示。

![启动器进度窗口，界面测试数据](docs/launcher.png)

## 运行

只需要 release/LCTA_ToolboxNeo.exe 和 Windows 系统 WebView2 Runtime。无需 Python、Node.js 或外部解压工具。移动 EXE 时请更新指向该程序的 Steam 启动选项。为避免同时修改工作台草稿，只允许一个主窗口。Steam 模式可单独运行。

1. 从设置检查游戏目录。自动检测读取 Steam 库清单，也可选择包含 LimbusCompany.exe 的文件夹并保存。
2. 在汉化管理中导入 ZIP、7z 或目录。也可从零协会 GitHub Release 获取汉化和字体。获取后存放在本地库。部署前退出游戏，选择“部署并启用”。新语言目录以 Neo_ 开头，原有语言包保留。无字体的本地包优先沿用当前语言包中的 Font。
3. 模组页仅接受以语言目录为根、含 dataList 的 JSON 文本覆盖包。选定后重新部署。从启动器页控制是否合并。两个模组改动同一个文件会阻止部署。模组覆盖整份文件。
4. 工作台可先试用示例和离线规则。选择真实的 KR_、EN_ 或 JP_ 游戏原文会匹配其他语言、等级和硬币。以游戏当前中文包的 BattleKeywords 为术语来源。增量补译扫描本地韩文和当前语言包，需先启用中文包。
5. 如需联网翻译，在设置填写 OpenAI 兼容的基础地址及模型 ID，程序在地址后附加 /chat/completions。远程地址要求 HTTPS。密钥按当前 Windows 用户加密，并绑定服务地址。离线处理、扫描、示例不会向模型发请求。
6. 模型翻译和逐条重译需在界面中确认，会向选定服务发送文本、命中术语和上下文，按供应商计费。精校会请求第二轮审校。后台取消在请求、文件或批次间生效。失败后重新打开上次工作，已完成的批次保留。
7. 核对译稿。未处理或未通过结构校验的记录会拦截导出。点击导出，再到汉化管理选择“合并并启用”。部署将合并整个 translations/output 目录，请先检查先前导出的文件。公告另存到 translations/notices。
8. 启动器可在退出 Steam 后备份并写入当前账号的启动项，也可手工复制命令。启动前的汉化更新、原文预下载、全量资源预下载和公告同步均默认关闭。启用汉化自动更新可能会切换当前语言包。启动前网络失败会记录在 logs 并继续，部署失败会阻止启动。

## 数据和撤销

所有应用状态都位于 %APPDATA%\LCTA_ToolboxNeo。系统 WebView2 使用 cache/webview。config.json 不存放明文密钥。database 包含翻译记忆、任务历史、加密凭据和安装记录。translations 存储工作台、上一份草稿、补译清单及输出。packages 和 mods 存储导入副本，backups 用于回退，cache 可用设置中的清理功能部分清空。

用户选择部署、切换、写入 Steam 启动项或公告时，会改动游戏或 Steam 自己需要读取的文件。先在对应页面还原，再删除应用数据。不要直接删除 backups 或 database。游戏运行时不执行语言包切换。工具页的公告同步只处理已有的本地公告详情，使用 notice.lcta.top。网络诊断只测试 HTTPS 连接，预下载仅为程序自身选择解析结果中的可用 CDN 节点，不修改系统 hosts。

## 开发

需要 PowerShell 7、Node.js 24、Rust MSVC 工具链、Visual Studio C++ Build Tools、Windows SDK、WebView2。

```powershell
npm ci
npx playwright install chromium
./build.ps1 -Check
./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe
```

快速构建用 ./build.ps1。前端资源由 Vite 构建后嵌入 EXE，直接运行 Cargo 前先执行 npm run build。开发环境可以设置 CARGO_TARGET_DIR 将编译缓存放在其他盘。CI 工作流调用相同脚本。Playwright 也接受 NEO_CHROME 指向已有 Chromium 可执行文件。

## 文档与授权

[启动与资源](docs/resources.md) · [发布与更新](docs/release.md) · [设计记录](docs/design.md) · [翻译规则](docs/translation.md) · [验收记录与范围](docs/verification.md)

独立社区项目。零协会译文由 Localize Limbus Company 按 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) 发布，使用、修改和分发相应内容请遵守署名、非商业和相同方式共享条件。参阅[开发者须知](https://www.zeroasso.top/docs/devNotes)。仓库不附带游戏原文、汉化包、字体、用户日志或模型密钥。发行前需复核所有依赖及内容的分发许可。
