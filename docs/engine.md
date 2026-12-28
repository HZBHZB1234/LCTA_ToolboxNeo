# LCTA Engine
<!-- Last updated: 2026-12-28 -->

从 [Release](https://github.com/HZBHZB1234/LCTA_ToolboxNeo/releases) 下载对应平台的 x64 文件，核对 SHA256SUMS。Linux 版在 Ubuntu 24.04 构建，运行前赋予执行权限。Windows CLI 无需 WebView2。用 --version 检查版本，用单个 JSON 文件路径启动。相对路径从当前工作目录解析。

```json
{
  "raw": "inputs",
  "cooked": "LLC_zh-CN",
  "output": "build/LLc-CN-LCTA",
  "state": ".neo-state",
  "report": "engine-report.json",
  "mode": "standard",
  "scan": true,
  "providers": [
    {"kind":"deepseek","id":"deepseek","model":"deepseek-v4-flash","concurrency":2000,"key_env":"DEEPSEEK"},
    {"kind":"go","id":"opencode-go","model":"deepseek-v4.1-flash","concurrency":20,"key_env":"OPENCODE_GO_API_KEY"}
  ]
}
```

```sh
chmod +x lcta-engine-linux-x64
./lcta-engine-linux-x64 job.json
```

- inputs 下准备 kr、en、jp 三个目录，接受 KR_、EN_、JP_ 前缀。以韩文原文结构为准，按相对文件、ID、等级和字段匹配中文，沿用对应的有效零协译文。保留零协附属资源与 Info。原文更新但中文未变的字段重新补译。首次扫描没有旧基线，只能判断缺失。
- scan 为 true 时只做本地范围检查。确认所列服务的用途、额度及授权后，改为 false 并向进程提供密钥环境变量。仅输入可信的任务文件及目录，输出目录必须全新且独立于输入。报告不包含密钥或请求正文。
- 支持 quick、standard、quality 模式。供应商 id 在任务中唯一，kind 对应 [预设](../crates/engine/src/providers/catalog.json)。自建服务填 custom、endpoint 和 protocol（openai 或 anthropic）。还可提供 timeout、rpm、tpm、workspace、reasoning。
- 每次从主账号开始，首次最多派发 32 个请求，按成功响应逐步增加，遇到限流减半并退避。已发请求收尾后切换，按备用账号的并发、限流、请求协议和计量重新调度。没有跨服务并行分配。所有账号不可用时返回非零，保留通过验证的翻译记忆。
- 仅退出码为零且报告 ok 时使用结果。调用方在整包成功发布后才将 state 下的 candidate.json 原子替换为 baseline.json。失败或只扫描时不要更新基线。保留 database/neo.db 以复用翻译记忆。报告包含文件数、沿用字段、处理方式、耗时、切换和服务返回的用量。未提供单价或额度时费用可能为空。
- 构建命令为 cargo build --locked --release -p lcta-engine。单独构建 CLI 无需编译 Tauri。测试命令为 cargo test --locked --release -p neo-engine -p neo-translation。
