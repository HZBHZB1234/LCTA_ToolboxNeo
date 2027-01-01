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

## 翻译范围与成品验收

默认递归处理 JSON 对象与数组的所有字符串，包括未知字段。新增字段是否有专门的语境分类，只影响提示和统计。以韩文结构为准，按相对路径、标识、等级、重复序号与字段路径对齐，缺少标识的数组使用位置。即使一条记录已有中文，也会检查内部新增的每个字段。原文与零协同时存在时，优先沿用有效译文。原文变更而译文未更新时沿用既有重译策略。旧基线里没有的新路径按首次发现处理。

内置规则见 [translation-exclusions.json](../crates/translation/translation-exclusions.json)。命令行可在任务 state 目录添加同名扩展文件，桌面端使用应用数据根目录。也可用环境变量 `LCTA_TRANSLATION_EXCLUSIONS` 指定一个扩展文件。扩展与内置规则取并集，非法配置会停止本次任务。修改后重新打开原文或重新扫描即可。已有翻译记忆仍须通过当前校验。

```json
{
  "files": ["Internal.json", "Debug/**", "Private-*.json"],
  "fields": ["internalCode"],
  "paths": [{"file": "RPGSystem/*.json", "path": "/dataList/*/settings/**/assetName"}]
}
```

- `files` 对去掉 KR_、EN_、JP_、CN_ 前缀的相对文件名匹配，目录分隔符统一为 `/`。批处理将排除文件按原始字节复制，桌面工作台跳过该文件。零协的 Info 和字体等附属资源继续随包保留。
- `fields` 按字段名匹配整个子树，忽略首尾空白与 ASCII 大小写。技术标识如 id、model 和 usage 保持原值。model 可作为说话人上下文。speaker、teller、story、skinItemTitle 等可见文字均参与处理。
- `paths` 将排除限定在指定文件和 JSON 指针下。文件、路径规则中 `*` 匹配单段，`?` 匹配单个非分隔字符，`**` 可跨目录。空串、单独的短横线、资源路径、颜色码和明确的枚举值跳过。仅有数字、符号或标签的字段优先继承，否则本地处理。普通英文仍可翻译。

CLI 重新读回成品，独立遍历输出树并与原文及参考逐字段核对。已知有效中文被空白或原文覆盖时自动恢复。原文与参考均缺少可靠中文时已在首轮加入补译队列，最终韩文残留与黑名单冲突记警告。原文覆盖范围不一致、结构损坏或技术字段被改动会阻止候选基线生成。报告的 `coverage` 含字符串总数、各排除原因和字段、未分类字段、遗漏恢复、冲突及韩文残留。逐条增量位置及原因见 `incremental`。扫描模式只核对输入，不创建成品。

## 校验与审校

- **错误**包括空译文、占位符不匹配、保护标记损坏和原有引擎标签遗失或错位。模型先修复，再次校验仍有错误时单条重译一次。仍无法使用时，优先回退到对应且未过期、通过结构检查的零协文本，否则使用原文。回退字段标记警告。最终结构校验仍失败时停止发布。
- **警告**包括残留韩文、数值变化、机制或术语疑点。允许带警告导出。专名“하나协会”可以保留，逗号分组的千位数按相同数值比较。
- **提示**包括韩英数值差异。标准模式不会仅因此请求审校。

标准模式对警告追加一次审校，精校模式还会复核无告警的模型译文，快速模式跳过普通审校。三个模式都修复结构错误。审校可返回 KEEP、FIX 或 FALLBACK。模型不能豁免结构错误。每次修改按错误、警告、提示的数量依次比较，更差的改稿会被丢弃。结构安全的初稿在审校响应无法解析或临时故障重试耗尽时可以保留并标记警告。首轮翻译服务不可用、凭据异常和取消操作仍会使任务失败。

自动推理策略适用于 OpenCode Go 的 deepseek-v4.1-flash 和 DeepSeek 官方 V4 模型。首译关闭推理，普通审校使用 low，结构修复与单条重译使用 high。显式指定的推理策略优先。带告警、回退或未完成审校的译文不写入可信记忆，读取旧记忆时也会重新校验。

报告的 errors、warnings、infos 按每个字段的最高严重级别计数。fallbacks 单独统计回退字段，与前述计数重叠。issues 记录文件、字段、级别、处理方式和检查结果。

### Buff 引用

依据[零协会技能翻译规范](https://www.zeroasso.top/docs/translate/skills)，技能、被动和状态等效果描述支持原始 ID 和中文名称两种引用。名称后需要半角空格，标点前和行末也保留。下文用 `␠` 表示一个半角空格。

- 原文中的 `[Vibration]` 必须按原顺序保留。用“震颤”替换原始标签会触发结构修复。
- 原文用名称时，通过 BattleKeywords 系列文件按 ID 对齐三语和中文。以主原文为准，其他语言用于缩小候选范围。新词可使用本次术语翻译中通过校验的名称。模型收到的 expected_effects 提供原始引用方式和候选词，mechanics 提供能解析的数值、单位和目标。
- 可以确认的“震颤强度”修为“震颤␠强度”。规则生成的 `[Vibration]强度` 也能通过机制检查。匹配按最长名称优先，每次引用单独核对。多个 ID 都叫“流血”时可保留名称，不根据中文生成 ID。词典有歧义、疑似漏译或误译时交给审校。
- 只补译文中的引用。跳过名称定义、剧情、标签和占位符。单纯的“消耗1发弹药”按资源计数保留原写法。沿用的零协字段不经过改写。自动补空格记为提示，单独出现时不触发标准审校，修正后的文本可进入记忆。缓存命中、审校改稿和导出时都会复核。

批处理报告中的 buffs 仅统计本轮补译范围。source_ids、names 和 spaces 分别统计词典中可识别的原文 ID、确认的中文名称引用和自动补空格处数。ambiguous 和 mismatches 统计存疑及疑似漏译或误译的引用，包括后来修好的情况。repaired 统计经审校或重译解决问题的字段数。warnings 和 errors 反映最终仍有 Buff 相关问题的字段数。这些统计和全局诊断有重叠。

### 纯文本与同名效果

- 保留原文 `<noparse>…</noparse>` 的边界，正文照常翻译。保护范围内跳过 Buff 匹配、补空格和标点替换。外部的相同名称仍可链接。原有 ID、变量、标签顺序和数字检查仍然生效。
- 当原文和中文都指向特殊类别或随共鸣变化的属性，且候选译名一致时，规则会保护泛称，例如 `特殊<noparse>沉沦</noparse>` 和 `最大共鸣数罪孽属性的<noparse>易损</noparse>`。已存在的链接、名称定义和剧情不做这种改写。对照语言中的纯文本用法是判断线索，不能覆盖主原文的明确 ID。
- 引用存疑时保留原文案并提示审校。审校模型可以在 KEEP 决策下附带 `references` 数组，每项包含 `index`、`name` 和 `intent`。前两项必须匹配草稿中列出的同一次出现。LINK 补名称空格，LITERAL 添加纯文本保护，KEEP 不动该处。重复、越界或名称不一致的选择会整组作废。
- 只允许在效果描述中为完整的词典名称新增成对保护。禁止空范围、嵌套、遮盖引擎标记或占位符，以及改动原有保护边界。非法结构按错误修复。合法保护不能豁免具体效果缺失的校验。
- 报告中的 `buffs.literals` 统计最终保护区间数，`buffs.wraps` 统计规则自动添加的区间数。自动保护和补空格同属提示。充能条件的强度与层数按明确的单位线索核对。

## 本地构建

- 构建命令为 cargo build --locked --release -p lcta-engine。单独构建 CLI 无需编译 Tauri。测试命令为 cargo test --locked --release -p neo-engine -p neo-translation。
