# 0.1.0 预览版验收记录
<!-- Last updated: 2026-12-28 -->

## 产物

Windows x64，应用代码提交 7d9d641。构建使用本机 MSVC 工具链、Cargo.lock、package-lock.json 和系统 WebView2。执行 ./build.ps1 -Check 后，在独立临时目录复制单个 release/LCTA_ToolboxNeo.exe 进行自检。输出目录只有一个 EXE，20,542,976 字节，约 19.6 MiB。构建没有执行代码签名。

本次 EXE 的 SHA-256 为 8E5781446FFA264158D88DF6CA7E44337A5A2A582EE40C4B5EFD9ADA64DF72AF。重新编译可能因工具链、路径、时间戳产生不同校验值。

## 已执行

| 项目 | 结果 | 边界 |
|---|---|---|
| Vue 类型检查和 Vite 构建 | 通过 | 页面资源打包入 EXE |
| Rust 自动测试 | 17 项通过 | 含回环模拟模型请求、翻译记忆、保护标签、取消、补译保留原字段、Steam VDF 样本、临时目录部署与恢复、Windows DPAPI |
| Playwright | 2 项通过 | 1160×770、880×610，模拟 IPC，覆盖侧栏导航、搜索、明暗模式和示例 |
| 实际 EXE 启动 | 通过 | 独立临时目录运行 --self-test 和 --ui-smoke，后台读取游戏状态，Vue 成功渲染并回调 Rust，测试进程自行退出。EXE 旁未产生应用文件 |
| 本地语料 | 通过 | 另行运行只读语料测试，未调用在线模型 |
| 实际 ZIP 和扫描 | 通过 | 独立临时目录导入 2,040 个文件。另行比对本机韩文与当前中文包，发现 79 份文件中的 2,962 个候选字段，未跳过损坏文件 |
| Unity 解析 | 通过 | unityfs 0.1.4 读取 resources.assets 得 45 个 TextAsset，其中 38 个可解析 JSON。实际 UnityFS 缓存包得 4 个，其中 2 个可解析 JSON |

常规测试的两个本地专用测试按设计标记为 ignored，已在开发机分别执行。语料测试从韩文技能文件中取具有非空 dataList 且可以提取目标字段的 123 个文件，另有 1 个文件未提取到可翻译字段。共 29,978 个字段，29,977 个能同时匹配英日记录。规则生成 8,940 个结果，其中 8,927 个通过结构检查，13 个需要复核。透传纯标签也计入规则生成。结构匹配、规则覆盖和人工翻译质量是三个不同指标，本次没有人工盲评。

## 复验命令

```powershell
cargo test --release --workspace --locked
cargo test --release --locked -p lcta-neo corpus -- --ignored --nocapture
$env:NEO_SAMPLE_ZIP = '本地零协会完整包的绝对路径'
cargo test --release --locked -p lcta-neo local_import -- --ignored --nocapture
cargo run --release --example probe -- '可信游戏资源文件路径'
./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe
```

## 尚未验收和未交付范围

- 没有覆盖真实 Steam 配置、切换真实汉化、运行游戏或付费调用 LLM。真实游戏渲染、外部下载可用性、公告服务器、7z 线上具体包格式和不同客户端版本仍需实机回归。用户只应选择可信 Unity 文件。
- Unity 采用 [unityfs](https://crates.io/crates/unityfs/0.1.4) 的 Reader、Bundle、SerializedFile 和 AssetManager。当前实现只读提取 TextAsset。模组限制为 JSON 文本覆盖，未做 UnityFS 重打包或其他类型资源替换。
- 资源预下载覆盖三语原文，保存在应用缓存，不预热全量 AssetBundle。下载缓存按已完成文件复用，连接失败重试，不支持中途字节级续传。CDN 选择只影响预下载。系统 hosts 保持原状。
- 翻译支持逐文件和最多 32 份文件的增量批处理。工作台为单个当前草稿加上一份历史草稿。没有后台无提示付费补译、独立训练模型、费用估算或完整角色语料库。
- 暂无独立启动进度窗口、崩溃日志自动打包、签名自动更新服务及远程仓库发布。升级时关闭程序后替换 EXE。应用数据保留。Windows 代码签名、第三方分发许可复核与联网端到端测试属于正式发布前的工作。
