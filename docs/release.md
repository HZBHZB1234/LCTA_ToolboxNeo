# Neo 发布和更新
<!-- Last updated: 2026-12-28 -->

## 构建 0.6.0

项目使用 rust-toolchain.toml 指定 Rust 1.100.1。请使用 Windows x64 MSVC、Visual Studio C++ Build Tools、WebView2、PowerShell 7 与 Node.js 24。构建过程无需 Python。0.6.0 保留现有编译参数。供应商预设和前端资源随 EXE 嵌入。字体解析、目录联接、翻译调度和移动包转换均编译进可执行文件。执行以下命令。

```powershell
npm ci
npx playwright install chromium
./build.ps1 -Check
./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe
```

build.ps1 和 Windows CI 使用相同的 Cargo 锁文件及构建参数。发行给用户的运行文件只有 release/LCTA_ToolboxNeo.exe。冒烟测试将 EXE 复制到新目录，使用隔离的 APPDATA 启动主窗口及独立启动窗口，后者只执行测试子进程。测试不启动真实游戏。

构建脚本将游戏增强 DLL 的路径通过 `NEO_GAME_NATIVE_DLL` 传给桌面端。桌面端在构建时计算原始 DLL 的 SHA-256，用 Zstd 压缩后嵌入一份。用户授权连接时才会按需解压到 `database/native/<SHA-256>/`，写入前后均校验内容。已有文件通过校验时直接复用。开发时未设置该变量仍可使用外置 DLL。

本地验收时若根目录已有旧版 EXE，可在前端构建、界面测试和 Rust 测试通过后，将 `cargo build --locked --release -p lcta-neo` 生成的二进制复制到版本子目录。本次产物使用 `release/0.6.0/LCTA_ToolboxNeo.exe`，冒烟测试的 -Exe 参数相应指向该路径。切换版本前先退出原主窗口。

引擎的 engine.yml 工作流在版本标签或手动触发时测试并编译 Windows 和 Linux x64 版本。发布任务按标签准备草稿。桌面程序在 Windows 验收后使用本机发布者身份签名，再上传桌面文件、latest.json、两个 CLI 及 SHA256SUMS。上传前核对版本和摘要，发布者私钥不进入 Actions。自动更新仓库在发布后单独更新 engine.lock.json，固定 CLI 版本和散列。

## 发布者身份

客户端信任构建时嵌入的 src-tauri/update.pub。该公钥以 Base64URL 保存。发布用 Ed25519 私钥使用 DPAPI CurrentUser 保护，存放在 %APPDATA%\LCTA_ToolboxNeo-Publisher\signing.dpapi。它不在仓库中。请保留发布账号和受保护密钥。该文件单独复制到其他机器或其他账号后不能直接解密。普通用户和 CI 构建无需获得私钥。

tools/sign-release.ps1 -Initialize 仅用于首次创建新身份，发现已有密钥或公钥时会拒绝运行。更换公钥会中断旧客户端的信任链。不要将开发机私钥提交至仓库、构建日志、聊天或制品。此签名只供 Neo 校验更新清单，与 Windows Authenticode 是两套独立机制。

## 生成发布清单

由发布账号使用已经通过验收的 EXE 和实际 HTTPS 下载地址生成 latest.json。清单与 EXE 分开放置，首次安装无需清单。先在暂存目录生成清单，保留 release 目录中的单 EXE 结构。

```powershell
$stage = Join-Path $env:TEMP ('NeoRelease-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item -LiteralPath ./release/LCTA_ToolboxNeo.exe -Destination $stage
$binary = Join-Path $stage 'LCTA_ToolboxNeo.exe'
./tools/sign-release.ps1 -Artifact $binary -DownloadUrl $env:NEO_ARTIFACT_URL
$env:NEO_SIGNED = $stage
cargo test -p lcta-neo --release --locked release_signature -- --ignored
```

将 EXE 放至签名清单中指定的不可变 HTTPS 地址，校验线上文件摘要后，再更新清单。清单的 payload 是 Base64 编码的完整 JSON 字节，signature 是对这些字节的 Ed25519 签名。签名覆盖产品、目标平台、版本、地址、字节数及 SHA-256。每次发布均需把签名后的 latest.json 和对应的 LCTA_ToolboxNeo.exe 上传至同一个正式 GitHub Release。清单中填写带版本标签的 EXE 下载地址。

## 客户端

主窗口启动后在后台读取[本项目最新正式版清单](https://github.com/HZBHZB1234/LCTA_ToolboxNeo/releases/latest/download/latest.json)。客户端忽略旧版的自定义地址和检查开关。只有高于当前版本且未被屏蔽的版本才会下载。校验签名、平台、文件长度和摘要后显示更新弹窗。

- 选择「安装」会备份旧版，安装指定版本并重启。请先保存译稿。
- 选择「忽略」会关闭本次提示，下次启动仍会提示。
- 选择「不再提示该版本」会在本机记录该版本，后续新版仍会提示。

检查失败不影响使用。离线时仍可安装已下载且通过校验的版本。请使用原始 EXE 文件名，且所在目录需要可写。运行中的游戏启动器持有互斥锁，请退出游戏后再更新。

更新暂存和旧版本在应用数据 updates 目录。临时安装进程再次检查清单、EXE 和原程序身份，等待主进程退出，使用同目录临时文件替换目标。新版必须在隔离数据目录中启动 WebView 并收到 Vue 就绪回调。启动检查失败将尝试还原 previous.exe。异常断电后若未能自动恢复，可在关闭应用后用 previous.exe 替换旧位置的 EXE。程序更新不删除用户数据。
