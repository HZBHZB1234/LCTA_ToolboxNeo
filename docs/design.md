# LCTA Toolbox Neo 开发记录
<!-- Last updated: 2026-12-28 -->

新建仓库，Windows x64，Vue 3 + TypeScript + Tauri 2。独立发布一个 EXE，使用系统 WebView2。应用数据、导入副本、日志、备份和浏览器缓存均位于 %APPDATA%\LCTA_ToolboxNeo。仅在用户明确操作时部署文件到游戏路径。旧工具箱不参与升级、旧配置迁移或运行。

## 产品范围
首页显示就绪条件和主操作。汉化包按版本管理。翻译工作台负责读取 KR/JP/EN，关联同技能的等级和硬币，在应用前呈现诊断。简化模组、启动器和工具，任务可取消。界面只使用黑白灰层级，提供键盘搜索和浅色主题。移除旧规则编辑器、通用下载器、音频工具、旧桥接接口和自定义主题。

## 实现顺序和验收
1. 验证单文件构建、离线启动、真实 UnityFS 读取、运行目录隔离。
2. Rust 独立翻译库，文件分类、稳定定位、保护引擎标签、强度层数及数值边界、角色风格、同名多 ID 和可复用译文。自动生成与人工验收分离。
3. 桌面服务处理凭据、长任务、导入、部署、恢复和启动。界面展示结果，禁止开放任意 shell。
4. 离线样本、临时目录回滚测试、模拟模型请求、桌面冒烟和 release 检查。没有证据的效果指标不宣称达标。

## 资料
[零协会技能规范](https://www.zeroasso.top/docs/translate/skills)、[标点](https://www.zeroasso.top/docs/translate/punctuation)、[角色语言](https://www.zeroasso.top/docs/translate/sinnerstyle)、[开发者须知](https://www.zeroasso.top/docs/devNotes)。零协会译文由 Localize Limbus Company 按 CC BY-NC-SA 4.0 发布，代码库不打包译文、字体、游戏文件或密钥。只从本地已获授权的材料和公开发布渠道使用，不直连其下载服务。

## 0.2.0 新模块

| 文件 | 边界 |
|---|---|
| frontend/Launcher.vue 与 src-tauri/src/launcher.rs | 独立窗口、启动、退出监控和日志归档 |
| src-tauri/src/transfer.rs | 检查断点验证器、HTTP Range、响应长度和重试 |
| src-tauri/src/bundles.rs | 资源清单、映射、缓存状态和原子写入 |
| src-tauri/src/repack.rs | 提取清单、TextAsset 写回和跨库验证 |
| src-tauri/src/update.rs 与 tools/sign-release.ps1 | 可信签名、清单下载、本地导入、替换及失败还原 |

用户操作和 Steam 启动器共用准备逻辑。启动器进程使用独立的 WebView 数据目录。游戏修改和更新操作通过数据目录中的文件锁协调。发布签名使用操作系统保护的本地密钥，程序仅嵌入公钥。
