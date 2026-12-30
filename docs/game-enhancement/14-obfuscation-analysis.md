# 14 局部混淆与映射方案分析（只读）

2026-12-30 · 只读分析。未修改源码/配置，未运行 cargo、npm、构建或测试，未启动游戏，未修改游戏安装目录与参考目录，未提交 git。中间统计脚本与结果只在 `target/obf-analysis/`（未跟踪，可删除）。

## 0 结论摘要

1. **当前构建（GA `B3CEB74B…`，12-24 元数据）的混淆面在“类型/方法名”上并不小，但命中本仓库 features 的只有 1 个类型。** 全程序集 52,852 个类型中 1,184 个是 11 位 `[A-P]` 混淆名（2.2%）；340,020 个方法中 34,062 个用了混淆名（10.0%），且混淆类型内部方法名混淆率 93.6%；字段只有 404/144,621（0.28%）被改名。但 features 的 235 条解析记录（234 个唯一符号：71 个类查找、104 个方法、59 个字段，共涉及 73 个类名）里，**受改名影响的只有 `Server.ReqPacket_ExitMirrorDungeonMapNode` 这 1 个类（及其 4 条成员引用）**，对应 X02-settle。其余 229/234 个唯一符号在当前 metadata 中按规范名可直接命中。
2. **“类名可查、仅部分方法被改名”的现象在游戏里确实存在，但不命中我们的符号。** 官方映射的 279 条成员行里，有 6 个规范类名在当前 dump 中仍按规范名存在（例如 `SecurityLibrary.EncryptVariablesManager`、`ServerConfig.ServerSelector`、`Server.HttpApiRequester`），说明这些类只改了部分成员；features 用到的 73 个类里没有这种类，唯一命中的类则是整类改名。features 用到的方法里被改名的数量是 **0**。
3. **最关键的是映射语义与 `dispatch/p1c-mapping.md` 的假定不符**：官方 `BepInEx/DeobfuscationMap.csv.gz` 与 PortableLethe 本地 `mapping-v1/*.json` 的 key 都是 **Il2CppInterop 生成器的占位名**（`.ObjectPublic…Unique`、`field_Private_String_0`、`Method_Public_get_String_2`），不是游戏 metadata 里的混淆名（`KDICLFHJBNH`、`GEODBBGOKIK`、`NBDFGIDHPEN`）。`M` 若按“规范名→映射左侧→直接调用 `il2cpp_class_from_name`”实现，**对当前构建无效**：映射左侧在游戏原生 metadata 中不存在；且改名类型的 namespace 也被清空（如 `Server` → `""`）。从映射中直接可得到的是“规范名 ↔ 占位名”，要到原生名还需要桥接（见 §3）。本地映射只覆盖 12 个类型/21 个成员，对 features 命中 **0** 条。
4. **推荐 H（混合），但主路径应改成“构建身份绑定的静态别名表”，不是运行时读外部映射。** 当前 GA 只需一条别名 `(Assembly-CSharp, "Server", "ReqPacket_ExitMirrorDungeonMapNode") → ("", "NBDFGIDHPEN")`；在 `MemberResolver::class` 查找失败时重试一次即可修复 X02-settle。以官方映射/本地映射作为**离线证据和检测清单**，不随运行包分发，不运行时依赖 PortableLethe/BepInEx（与 `03-architecture.md:25,31,191` 一致）。结构化兜底（按不变量字段/签名唯一匹配）作为别名缺失时的第二级降级，歧义即失败、不猜测。
5. **另有 4 处与混淆无关的既有签名不匹配，映射无法修复，会继续让相关功能失败**：`BattleUnitModel.ChangeHp`（代码 9 参 vs 当前 10 参）、`BattleUnitModel.SetSpeed`（2 参 vs 3 参）、`UnityEngine.QualitySettings.get_vSyncCount`（当前无 getter）、`UnityEngine.Component.GetComponentInParent`（代码 1 个 Class 参数 vs 现有重载不匹配）。12-24 与 12-17 两个 dump 都如此；`il2csharp/out/limbus/r4_final_1229` 导出树仍是旧签名（`BattleUnitModel.cs:3449` 的 `SetSpeed(int,bool)`、9 参 `ChangeHp`），不能当作当前构建接口。详见 §4.3。
6. **最小可行集合**：只做 `Server.ReqPacket_ExitMirrorDungeonMapNode` 的类型别名 + 失败诊断，约 0.5–1 人日；即可覆盖当前构建的混淆影响面。完整的“运行时读取映射 + 全量翻译”不划算（需要 109 MB interop 作桥接或复刻占位名算法，外部依赖重且当前收益仅 1 个类）。

## 1 范围、数据与限制

- 代码范围：`native/game-enhancement/src/members.rs`（`MemberResolver` 的 class/method/field 精确查找）与 `native/game-enhancement/src/features/*.rs`（`mods.rs`、`security.rs`、`camera.rs`、`gifts.rs`、`frames.rs`、`inspect.rs`、`precise.rs`、`rpg.rs`、`access.rs`）。`X01` 的 9 个 `CommonLib.dll` 导出走 `win::module_export`（`security.rs:22-42,714`），不经过 `MemberResolver`，不计入成员表。
- 当前游戏：`GameAssembly.dll` 183,068,672 B，SHA-256 `B3CEB74B9B349D691272F5B8456AAC02EAEA2859C9DD50C7720BAC4905EA59A1`；`BepInEx/decrypted-metadata.dat` 54,683,268 B，SHA-256 `E8E4EC492E8931BD0D95631A3A5588C4982DAC5967C2228B3C31C26206BBAAFE`。
- 当前 metadata 快照：`E:\desktop\work\LimbusDecompile\auto_offset_pipeline\run_20261224_110317\dump\dump.cs`（95,971,407 B，2,498,799 行；脚本解析出 52,852 个类型条目）。上一构建对照：`run_20261217_110846\dump\dump.cs`。
- 官方映射：`C:\Program Files (x86)\Steam\steamapps\common\Limbus Company\BepInEx\DeobfuscationMap.csv.gz`，11,969 B，SHA-256 `DE10A355DC10394E197BC3F487DAB8643C73E34DAE771B4089E074CAE1539D11`，解压 63,403 B / 740 行。
- PortableLethe 本地映射：`…\PortableLethe\state\mapping\mapping-v1\F9245B6EC8E03EB10AF42FDCA435CD9E7EC6318D4CD04150DC4133F9D25D8205.json`，1,295 B，SHA-256 `9A4A37169E12C49CA9E292BF0EAADBA126202703BA5C07D83235FE4ABEAE970A`；`Scope.GameAssembly` 与上一致；`Current.Official=false`；`Current.Gzip` 解码后 2,290 B / 33 行，gzip SHA-256 `540D9C6455129C49E5A8DA4B8D1017183F41B4E480C80C28657FF8CFEFAAAA71`；`ready-private.v1` 引用该 Id。
- 去混淆后的 interop（只读参考，不分发）：`BepInEx/interop/Assembly-CSharp.dll` 109,523,968 B，SHA-256 `9318BE5081C27F873834ECB9D32A95C7B26E18BF4B3D181F56406593462A8DCA`；`PortableLethe/state/mapping/interop/Assembly-CSharp.dll` 109,573,632 B，SHA-256 `4A174A06DA7079C1F0843862D1AA7BFD55FF6EE8769A7165E985D790B4FABE45`。
- 其他参考：`…\il2cpp_mappings.txt`（234 行，原生 `il2cpp_*` 导出名映射，不是类型/成员映射）；`il2csharp/out/limbus/r4_final_1229/Assembly-CSharp/`（旧构建/旧 interop 的静态导出树，见 §4.3）。
- 方法：用 Python 从 features 源码提取所有 `class/method/field/location/read/reference/flag/int/invoke/invoke_byref/get/number/is/existing/parent/listen` 与 `Spec{...}`、`bind_outbound(...)` 的各类参数（含 const/局部字面量），人工补全 helper 内的调用（`invoke_int/bool/void`、`event_value`、`enum_value`、`read_list`、`field_value` 等）；然后与 12-24 dump 解析出的类型/成员做精确名比对，并与两份映射按右侧规范名交叉比对。脚本都在 `target/obf-analysis/`：`extract2.py`、`symbols.py`、`parse_dump.py`、`compare.py`、`stats.py`、`gen_appendix.py`。
- 限制：这是静态文本比对，没有运行游戏，也没有调用真实 IL2CPP API；成员比对只核对了类名/成员名与参数个数，没有逐一核对参数 TypeKind 与返回类型（§4.3 的 4 处是能仅凭名字/数量确认的另类失败）；解析 dump 用的是行级正则，泛型类型的 `<T>` 名字（如 `Singleton<T>`、`JsonDataList<T>`）不进入精确键，需要按“特殊”处理（见 §4.2）；“未知/未出现在 dump”不等于“运行时一定失败”，但当前构建下 `class_from_name` 对未改名类型按规范名、对改名类型按原生名查找的行为由 `members.rs:302-306` 的精确调用决定。

## 2 混淆面量化

### 2.1 当前构建整体（dump 12-24，按官方 regex）

| 项目 | 总数 | 混淆名数量 | 占比 |
|---|---:|---:|---:|
| 类型（顶层+嵌套条目） | 52,852 | 1,184 | 2.2% |
| 方法（含 `.ctor`/属性访问器） | 340,020 | 34,062 | 10.0% |
| 字段 | 144,621 | 404 | 0.28% |
| 属性 | 46,077 | 352 | 0.76% |
| 混淆类型内部的方法 | 32,711 | 30,627 | 93.6% |
| 混淆类型内部的字段 | 2,400 | 200 | 8.3% |

“混淆名”= 满足官方 regex `^(?!(ENKEPHALINE|FAMINEBLOOD|NONBLOCKING)$)[A-P]{11}$` 的叶子名（与 `Scope.Pattern`、`DeobfuscationMap` 的 regex 一致；本文统计中普通 11 位 `[A-P]` 与带排除项的数量一致，均为 1,184 个类型）。直观看：**游戏把约 1,184 个类型（以及这些类型内 93.6% 的方法）整体重命名了，但没有全局改方法/字段名**；被改的类型里字段名多数保留（8.3% 被改），这解释了为什么 features 大多数符号仍在。

### 2.2 官方映射与本地映射

| 来源 | 类型行 | 字段行 | 方法行 | 属性行 | 合计 | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 官方 `DeobfuscationMap.csv.gz` | 461 | 215 | 55 | 9 | 740 | 459/461 类型 key 以 `.` 开头；其余 2 个为嵌套类型占位名；0 个 key 是 11 位原生名 |
| 本地 `mapping-v1/…json` | 12 | 7 | 9 | 5 | 33 | `Official:false`、`Mode:2`；12 个类型全部是官方映射类型的子集，但成员行更多（额外补了 `URL`/`RequestJson`/`get_URL` 等 21 个成员） |
| 两者按规范名右侧交集 | 12 类型 / 25 个右侧名 | — | — | — | — | 本地映射未新增官方没有的类型 |

官方映射的体量相对混淆面是**定向子集**：461 个类型行 vs dump 中 1,184 个混淆类型名（按名字数量上限约 38.9%）；55 个方法行 vs 34,062 个混淆方法名；215 个字段行 vs 404 个混淆字段名。官方映射的 461 个规范类型名在当前 dump 中按精确 `Namespace|Name` **一个都找不到**（0/461），方向与“这 461 个类型被改名”一致；成员行集中在 61 个规范类上，其中 6 个类的规范名在当前 dump 仍存在（说明它们只是部分成员被改名）：

- `SecurityLibrary.EncryptVariablesManager`（3 行）
- `ServerConfig.ServerSelector`（6 行）
- `LimbusCompany.GameUILibs.FormationUILibs.FormationUILowerPortraitsListUI`（2 行）
- `LimbusCompany.GameUILibs.FormationUILibs.FormationUILowerPortraitsListUILoader`（4 行）
- `Server.HttpApiRequester`（12 行）
- `Server.HttpOriginAccountLogRequester`（12 行）

这 6 个类都不在 features 的符号表里。因此“类名可查、部分方法被改名”在构建级确实存在，但对本仓库当前符号没有命中。

### 2.3 features 符号面

按源文件（同一组共享符号可能跨文件重复，所以“条目”加总为 235，“唯一”为 234）：

| 源文件 | 条目数 | 唯一符号 | 涉及的类查找 | 受混淆影响的条目 |
|---|---:|---:|---:|---:|
| 共享（`access.rs` / `mod.rs` 的 `System.Enum`、`Component`、`System.Type` 等） | 6 | 6 | 3 | 0 |
| `precise.rs`（E01） | 2 | 2 | 1 | 0 |
| `camera.rs`（E02–E04） | 20 | 20 | 4 | 0 |
| `gifts.rs`（E05–E06） | 30 | 30 | 11 | 0 |
| `frames.rs`（E08） | 20 | 20 | 6 | 0 |
| `inspect.rs`（E09/A15/A16/A22/A26/A23） | 20 | 20 | 8 | 0 |
| `rpg.rs`（E10/E11/B14） | 35 | 35 | 13 | 0 |
| `mods.rs`（全部 M*/A* 修改、自动战斗、RPG） | 83 | 83 | 22 | 0 |
| `security.rs`（X02） | 19 | 19 | 4 | **5** |
| **合计** | **235** | **234**（去重后 71 类 + 104 方法 + 59 字段；去重类名 73） | — | **5** |

与映射的交叉结果：

- **官方映射**：features 的 73 个类名中仅 `Server.ReqPacket_ExitMirrorDungeonMapNode` 出现在官方映射的右侧（1/73）；163 个成员查找（104 方法 + 59 字段）与官方映射的成员行（按 `(规范类, 规范成员)`）命中 **0** 条。
- **本地映射**：类型/成员命中 **0** 条。
- **未受改名影响**：234 个唯一符号中 229 个（97.9%）在当前 dump 中可按规范名解析；5 个受影响条目全部是 X02-settle 的那 1 个类及其 4 个成员。

唯一受影响实例的细节：

| 符号 | 规范名 | 当前原生名 | 备注 |
|---|---|---|---|
| 类 | `Server.ReqPacket_ExitMirrorDungeonMapNode` | `NBDFGIDHPEN`（namespace `""`） | 官方映射有类型行 `.Object1PublicObcuLi1duObInnochbaUnique;Server.ReqPacket_ExitMirrorDungeonMapNode` |
| 方法 | `.ctor`（17 参） | `.ctor`（未改名） | interop 中该类型 ctor 17 参，参数 TypeKind 序列与 `security.rs:932-950` 一致 |
| 字段 | `clearTurn` | `clearTurn`（未改名） | 字段偏移 0x78 |
| 字段 | `usedDanteAbilityCount` | `usedDanteAbilityCount`（未改名） | 偏移 0x68 |
| 字段 | `inputAnalytics` | `inputAnalytics`（未改名） | 类型 `MirrorDungeonInputAnalytics`，偏移 0x88 |

也就是说：**没有方法级改名命中我们的符号；“类名可查、仅部分方法被改名”不命中；受影响的是纯类型级改名，成员名全部保留。**

## 3 映射文件的真实语义（与派单假定的差异）

`dispatch/p1c-mapping.md:8` 写的是“每行 `混淆名;规范名`；成员行形如 `Server.HttpApiSchema::field_Private_String_0;_url`”，并准备把它当作“规范名 → 混淆名（原生）翻译表”。实测数据表明左侧**不是**原生混淆名：

1. 官方映射里 459/461 个类型 key 形如 `.ObjectPublicStGEPMStInLPDeNNBoAMUnique`；另 2 个是嵌套类型占位名（`…IDevBattleActionIdViewer.EnumNPublicSealedvaPlAbPl4vUnique;…ShowType` 这类）。成员行左侧类部分是**规范全名**（279/279 行都带命名空间点号），成员部分是 `field_*`/`Method_*`/`prop_*` 占位名。左侧没有任何 11 位原生名；全文搜 `NBDFGIDHPEN`、`KDICLFHJBNH`、`GEODBBGOKIK`、`KCNKHENJCNF` 均为 0 次。
2. 当前 dump 中这些类型/成员的真实名字是 `KDICLFHJBNH`（`Server.HttpApiSchema`）、`GEODBBGOKIK`（`_url`）、`KCNKHENJCNF`（`Server.UserAuthFormat`）、`NBDFGIDHPEN`（`Server.ReqPacket_ExitMirrorDungeonMapNode`），且改名后 **namespace 为空**（dump 中 `// Namespace: ` 为空白）。`ObjectPublicStGEPM…`、`field_Private_String_0` 在 dump 中不存在（`ObjectPublicStGEPM` 出现 0 次）。
3. 当前 `BepInEx/interop/Assembly-CSharp.dll`（官方 map 生效后的产物）反编译证据（分析产物在 `target/obf-analysis/httpapischema.cs`、`reqpacket.cs`）：
   - `httpapischema.cs:11` `[ObfuscatedName("KDICLFHJBNH")]`；`:497` `IL2CPP.GetIl2CppClass("Assembly-CSharp.dll", "", "KDICLFHJBNH")`；`:499` `GetIl2CppField(…, "GEODBBGOKIK")`。
   - `reqpacket.cs:13` `[ObfuscatedName("NBDFGIDHPEN")]`；`:368` `GetIl2CppClass("Assembly-CSharp.dll", "", "NBDFGIDHPEN")`；`:380/382/384` `GetIl2CppField(…, "usedDanteAbilityCount"/"clearTurn"/"inputAnalytics")`。
   - 方法包装器用 `GetIl2CppMethodByToken(…, token)` 取方法，interop 文本里**不保留原生方法名**；因此即使有 interop，类/字段的原生名可提取，方法的原生名只能靠 metadata dump 或占位名算法反推。
4. 因此官方/本地映射在 `M` 里的直接作用是：
   - **可做检测/清单**：右侧规范类型名在映射里 ⇒ 该类型在生成时被 Il2CppInterop 视为需改名（当前 461 个，且确实都不在 dump 的规范名下）；成员行可提示某规范类有成员改名。
   - **不可直接翻译成原生名**：映射 key 是占位名，不是原生名；`il2cpp_class_from_name` 不会识别占位名。要把规范名变成 `NBDFGIDHPEN`，必须再有桥：
     - `BepInEx/interop/Assembly-CSharp.dll` 的 `[ObfuscatedName]`、`GetIl2CppClass`、`GetIl2CppField` 字符串（外部文件、109 MB、要求官方 map 已被应用且与当前 GA 同版）；或
     - 离线用官方映射 + 当前 `dump.cs`/`decrypted-metadata.dat` 按生成器占位名规则或结构差分建立“规范名 → 原生名”表；或
     - 复刻 Il2CppInterop 的占位名生成（从原生 metadata 结构算 `.ObjectPublic…Unique` 等），算法与生成器版本强耦合，风险高。
5. 本地 PortableLethe 映射同样是占位名格式，且是**私服模式**的 33 行临时结果，只含 `Server.HttpApiSchema`、`Server.*Format`、`StaticDataJson` 等 12 个类型；官方映射里的 `ReqPacket_ExitMirrorDungeonMapNode` 不在其中。反证：`PortableLethe/state/mapping/interop/Assembly-CSharp.dll` 里 `ReqPacket_ExitMirrorDungeonMapNode` 出现 0 次、`NBDFGIDHPEN` 出现 2 次（UTF-8）/1 次（UTF-16）；只有 `BepInEx/interop` 才有规范名（1 次 UTF-8）与 `[ObfuscatedName]`。
6. `il2cpp_mappings.txt`（234 行）只是 `il2cpp_*` **原生导出名**映射（如 `il2cpp_init=…`），与类型/成员改名无关；不能补足上述桥。

结论：**`M` 若按派单原意“读映射左列当混淆名”实现，在当前构建上从这两份映射得不到任何可用原生名；唯一命中的类型也算不出 `NBDFGIDHPEN`。** 这是本报告对并行任务 `p1c-mapping` 最重要的修正输入。

## 4 按功能的影响

### 4.1 因混淆导致的失败

| 功能/模块 | 符号是否受改名影响 | 失败形式 | 说明 |
|---|---|---|---|
| E01 精准胜率（`precise.rs`） | 否 | — | `UI.Utility.UITextMaker.GetSuccessRateToText` 存在 |
| E02 镜头震动（`camera.rs`） | 否 | — | 3 个相机震动类与 `CamShake`/`strength` 均存在 |
| E03/E04 镜头锁定/缩放（`camera.rs`） | 否 | — | `BattleCamManager` 及其方法/字段均存在 |
| E05/E06 饰品提示（`gifts.rs`） | 否 | — | 类/方法/字段均存在（E06 另有§4.3 的 `GetComponentInParent` 问题） |
| E07 HUD（`mod.rs:236`） | — | 固定返回 `hud_groups_unverified` | 不解析任何成员 |
| E08 帧率/场景（`frames.rs`） | 否 | — | 类/字段均存在（另见§4.3 `get_vSyncCount`） |
| E09/A15/A16/A22/A26/A23（`inspect.rs`） | 否 | — | `BattleUnitModel`、`UnitModel`、`BuffInfo`、`TMP_Text`、UI 类均存在 |
| E10/E11/B14 探索/地图/读数（`rpg.rs`） | 否 | — | `RPGSystem.*` 均存在（相关 `Component.GetComponentInParent` 另见§4.3） |
| mods 全部 M*/A*（`mods.rs`） | 否 | — | `BattleUnitModel`、`BattleActionModel` 等类名/成员名均存在；两处签名问题另见§4.3 |
| X01 输入统计（`security.rs`） | 不适用 | — | 走 `CommonLib.dll` 9 个导出名，不走 `MemberResolver` |
| X02-in / X02-other / X02-battle（`security.rs`） | 否 | — | `Server.MirrorDungeonInputAnalytics`、`Security.SpeedHackHandler`、`Logger.Battle.BattleLogger_V2` 存在；解析见 `security.rs:883-929,972-993` |
| **X02-settle（`security.rs:931-971`）** | **是（整类改名）** | **`class_not_found`** | `Security.SettlementPacket = "Server.ReqPacket_ExitMirrorDungeonMapNode"`（`security.rs:25`）按规范名找不到；无别名时 `bind_outbound` 把错误写到 `X02-settle` 回执，`.ctor` 与 3 个字段都不会被解析 |

- **类型级混淆**：1 个类；**方法级混淆**：0；**字段级混淆**：0；**“类名可查、仅部分方法/字段被改名”**：0（构建里有 6 个这样的类，但都不在 features 中）。
- 失败类型计数：`class_not_found` 1 个功能子模式（X02-settle，绑定阶段）；`method_not_found`/`field_not_found` 中由混淆直接引起的 0 个。
- 由于 X02-settle 的 `.ctor` 和字段名本身未被改名，只要解析器能把类名翻译到 `NBDFGIDHPEN`（并把 namespace 由 `Server` 改为 `""`），现有 17 参 `.ctor`、字段类型与签名校验逻辑不需要改。

### 4.2 特殊解析路径（不是混淆问题）

- `JsonDataList.GetData`（`gifts.rs:126-137`）：不从类名解析，而是从运行时 list 对象的 `object_class` 构造 `ResolvedClass`，只按方法名/签名查；当前 dump 中是泛型 `JsonDataList<T>`（14 个方法，包含 `GetData`），路径正常。
- `Singleton<T>._instance`（`access.rs:328-376`）：`a.existing()` 直接对父类调用 `class_get_field_from_name("_instance")`，不走 `MemberResolver::field`；`TextDataSet` 特例走 `Type.GetType("Singleton`1[[TextDataSet, Assembly-CSharp]], Assembly-CSharp")`。当前 metadata 中 `Singleton<T>` 存在，路径正常（解析 dump 时因泛型名带 `<T>` 记成“特殊”）。
- `BUFF_UNIQUE_KEYWORD`（`inspect.rs:148-178`）：类存在，字段通过 `class_get_fields`/`field_get_name` 动态枚举，不依赖成员名映射。

### 4.3 与混淆无关、但当前构建仍会失败的既有签名不匹配

这些在 12-17 的干净 dump 中同样存在，属于代码/导出树与当前 metadata 的版本差异（`05-self-features.md:35` 已提示导出树不能证明当前版本接口），映射方案无法修复；它们会继续产生 `method_not_found`，应在混淆适配之外单独修。

| 代码侧（文件:行） | 代码期望 | 当前 12-24 metadata | 12-17 对照 | 后果（静态推断） |
|---|---|---|---|---|
| `mods.rs:421-448`（`change_hp`）、`mods.rs:1987-2003`（ChangeHp hook Spec） | `ChangeHp` 9 参：`I4, ValueType, ValueType, Class, Class, Class, ValueType, Boolean, Boolean` | `int ChangeHp(int value, DAMAGE_SOURCE_TYPE dmgSrcType, BATTLE_EVENT_TIMING timing, BattleUnitModel attacker, BattleActionModel action, CoinModel coin, BUFF_UNIQUE_KEYWORD keyword = …, bool deactivePassedBreakSection = …, bool ignorePassedBreakSection = …, bool ignoreOnChangeHpAbility = …)` = **10 参** | 同为 10 参 | `class_get_method_from_name(name, 9)` 取不到（`members.rs:357-370`），M04–M07/M13/M14 等依赖 ChangeHp 的挂钩与动作 `method_not_found` |
| `mods.rs:489-501`（`set_speed`）、`:1624` 调用 | `SetSpeed(int, bool)` 2 参 | `BattleUnitModel.SetSpeed(int value, bool checkMinMax = False, bool isFixed = False)` = **3 参** | 同为 3 参（另有 `SetSpeed(float)`/`SetSpeed(BattleUnitModel)` 等重载） | A19 等单位加速动作 `method_not_found` |
| `frames.rs:117-119` | 静态 `get_vSyncCount() -> I4` | `QualitySettings` 只有属性 `vSyncCount { set; }` 与 `set_vSyncCount(int)`，全 dump 无 `get_vSyncCount` | 同 | E08 在 `bind` 阶段 `method_not_found`（`frames.rs:118` 的 `?` 会使整组失败） |
| `access.rs:318-325`（`Access::parent`，被 `gifts.rs:38`、`rpg.rs:117,128` 使用） | `Component.GetComponentInParent(Class) -> Class`（1 参，传 `System.Type` 对象） | UnityEngine.Component 只有 `GetComponentInParent(Type, bool)` 2 参，以及泛型 `GetComponentInParent<T>()`/`<T>(bool)`；没有 1 个 `Type` 参数的非泛型重载 | 同为该重载集合 | `parent()` 在 E06 商店饰品与 E10/E11 标记路径上 `method_not_found`（或按 TypeKind 校验不匹配；未实机验证） |

> 这些条目在 12-24 dump 中名称未混淆；不是映射/别名表能修复的。修改前需实机验证（本任务禁止启动游戏）。

## 5 方案对比

### 5.1 M（映射）

| 变体 | 做法 | 成本 | 收益（当前 features） | 风险/问题 |
|---|---|---|---|---|
| M0 派单原意：读官方/本地映射，左侧当原生名翻译 | 解析 gz/base64/CSV、建双向索引、翻译类/成员后重试 | 解析器本身约 1–2 人日（`flate2`/`base64` 已在 lock，可复用） | **0**（对 X02-settle 仍失败；左侧不是原生名；本地映射 0 命中） | 语义错误：映射左侧是占位名；且改名类型 namespace 被清空，需另行处理；身份校验（GA 摘要）只证明映射对应构建，不证明能翻译原生名 |
| M1 官方映射 + interop 桥 | 读官方映射做检测；从 `BepInEx/interop/Assembly-CSharp.dll` 提 `[ObfuscatedName]`（类）/`GetIl2CppField`（字段）得原生名；方法原生名还要 dump | 中–大（约 3–6 人日；需解析 109 MB .NET 元数据或预生成表 + 构建绑定校验） | 1 个类（受影响条目共 5 条；其余符号本就不需映射） | 依赖 BepInEx/PortableLethe 安装与官方 interop；私服/无 BepInEx 环境无此文件；`PortableLethe` 自建 interop 未恢复该类型（本地映射不含它）；方法名无法从 interop 获得；与 `03-architecture.md:25,31,191` 的“无外部映射/不读取 PortableLethe 生成映射”冲突；interop 与官方 map/版本必须匹配 |
| M2 构建身份绑定的静态别名表（离线生成，内嵌） | 离线用官方映射识别被改名类型，再用当前 dump/decrypted metadata 或官方 interop 取原生名，生成 `(GA_SHA, canonical (ns,name) → native (ns,name))` 小表；运行时按当前 GA 摘要选用，精确查找失败时查表重试 | **小（约 0.5–1 人日）**，当前只需 1 条 | 1 个类（全部受影响面），且对同类未来新增符号只需扩表 | 每个新 GA 需重新生成；表外混淆符号 fail-closed；方法级映射需另行扩展（当前 0 条）；不能用于未知构建（与架构的“未知构建拒绝加载”一致） |
| M3 只读 PortableLethe 本地映射 | 读 `mapping-v1` + `ready-private.v1` 校验 | 小–中 | **0**（12 类型/21 成员均不命中 features；且 `ReqPacket` 不在其中） | 私服/官方模式不同；环境/缓存/模式切换复杂；`Official:false` 临时候选；不覆盖官方 461 类型中的绝大部分 |

**M 的总体判断**：M0 不可行；M3 无收益；M1 技术可行但依赖重、成本高，仅为一个类不划算；**M2 是唯一值得做的映射形态**，但它是“构建绑定的别名数据”，不是“运行时读 PortableLethe 映射”。

### 5.2 B（结构化绕过，不依赖映射）

| 变体 | 做法 | 成本 | 收益（当前） | 风险 | 覆盖范围 |
|---|---|---|---|---|---|
| B1 类级锚点扫描 | 在 `Assembly-CSharp` 镜像枚举类（`image_get_class_count`/`image_get_class`，`bindings.rs:266-272` 为可选 API），过滤原生名 11 位 `[A-P]` 或空 namespace，再按不变量字段名组合匹配；当前 `{inputAnalytics, clearTurn, usedDanteAbilityCount}` 三字段组合在 52,852 个类型中**唯一**命中 `NBDFGIDHPEN` | 中（约 1.5–3 人日：枚举、字段迭代、唯一性、超时/上限、假 API 测试） | 可绕过 X02-settle 的类型改名（当前 1 类） | 依赖可选导出存在；字段名本身若未来被改名则锚点失效（本项目已见 `HttpApiSchema` 字段全被改）；枚举 36k+ 空 namespace 类/14 万字段有启动开销；同名锚点/多候选会歧义；无法发现“只有方法被改名”的成员名 | 只需类级（本构建）；不覆盖方法/字段级改名 |
| B2 类内方法签名唯一匹配 | 类可解析、方法名找不到时，枚举 `class_get_methods`，按参数个数+TypeKind+返回+静态性找唯一候选；歧义即失败 | 小–中（约 1 人日；`members.rs` 已枚举方法与校验签名，只需加“忽略名字”的一遍） | 当前需要 0（特征方法无改名） | 同名同签名重载无法区分；ABI（byref/泛型/struct）可能误导；把结构性错误（如 §4.3 的 9 vs 10 参）误判为混淆；必须要求唯一并保留签名校验 | 方法级 |
| B3 稳定锚点/调用链改挂 | 不挂钩被改名类，改挂稳定类的调用点（例如 `UserMirrorDungeonSaveData.SendExitMirrorDungeonNode` 在当前 dump 存在） | 大（需重设计并验证语义） | 对 X02-settle 需找到能拿到 packet 对象的替身钩点；当前 `SendExitMirrorDungeonNode` 参数不是 packet，`.ctor` 才是拿到实例的位置；可能需改功能语义 | 功能语义不等价、验证成本高；可能引入副作用；不推荐作为 X02 修复路径 | 个案 |
| B4 旧导出树/反射按属性 | 用 `r4_final_1229` 的规范名或按 obfuscation 属性筛选 | — | 0 | `r4_final_1229` 是旧构建导出（签名也不符，见 §4.3）；运行时没有“规范名”属性 | 不适用 |

**B 的判断**：单独使用 B1 能修当前唯一受影响类，但成本比 M2 高约 3 倍，且对未来“成员也被改名”的类（HttpApiSchema 式）无效；B2 成本低，适合做方法级降级，但当前无收益。B 不适合作为唯一主方案。

### 5.3 H（混合：别名优先 + 结构兜底）

- 解析顺序：**精确规范名查找 → 命中则返回（不查表、不扫描）→ 失败时查当前 GA 的别名表 → 失败时按功能受限的结构化兜底（类：B1 唯一锚点；方法：B2 唯一签名）→ 仍失败则报明确错误并禁用受影响功能**。
- 阈值/降级行为：
  1. 别名表只对已登记的 GA 生效（GA 摘要比对失败即视为无表；未知构建按现有策略拒绝/不绑定）。别名只做“一次重试”，仍必须走现有 `class/field/method` 的签名校验、静态性、偏移/类型检查。
  2. 结构化类扫描只在目标 `Assembly-CSharp` 镜像内、候选须通过至少两个不变量锚点或“唯一 ctor 签名”且匹配数恰好为 1；超过类型/时间预算或 0/多候选：返回 `class_not_found`（带 `obfuscated_unmapped` / `structural_ambiguous` 诊断），不猜测。可选 API 缺失时直接失败，不退回猜测。
  3. 方法签名兜底只在类已解析、且按签名恰好唯一匹配时生效；找不到则 `method_not_found`；与现有 `method_ambiguous` 区分。
  4. 对 X02-settle：别名命中即可；E06/E10/E11 等不因别名改变（其 §4.3 问题另修）。
- H 的成本：P0（别名表 + 诊断）约 0.5–1 人日；P1（结构化兜底）约 2–4 人日；合计中。收益：当前修复全部混淆影响面，并在未来新增混淆类型/方法时多一条不依赖外部映射的保守通道。

### 5.4 其他更省事的选择评估

- **只用旧导出树名**：不可行。运行时 metadata 名称不会因导出树改名；导出树只反映旧构建（`BattleUnitModel.cs:3449` 的 `SetSpeed` 2 参/9 参 `ChangeHp` 与当前 12-24 metadata 不一致）。
- **直接读 PortableLethe 已去混淆 interop**：外部分发、仅 BepInEx 官方路径存在且需 109 MB；且 PortableLethe 私服 interop 未恢复本类（见 §3）。可作为离线生成别名表的来源，不适合作为运行时依赖。
- **decrypted metadata 里 `Namespace|TypeName` 字符串表**（研究文档 §2.3）：能提供规范名清单，但尚未建立与 TypeDef 的关联；只能作离线校验/候选，不是映射。
- **改挂稳定锚点**：见 B3，语义不等价，不推荐。
- **只修 X02-settle 的一个别名**：这是成本最低、且覆盖当前全部混淆影响面的“最小可行集合”（见 §6）。

## 6 推荐方案与实施

### 6.1 推荐

**推荐 H，但主路径采用 M2（构建绑定的静态别名表）；不使用 M0/M3 作为运行时翻译，不把外部映射文件作为运行依赖。** 理由：

1. 当前 97.9% 的唯一符号（229/234）按规范名可直接解析；真正需要映射的只有 1 个类（`Server.ReqPacket_ExitMirrorDungeonMapNode`），且官方映射/本地映射都不含其原生名，但离线可以无歧义地取得 `NBDFGIDHPEN`（官方映射类型行 + 当前 dump/metadata + 官方 interop 的 `[ObfuscatedName]` 三方一致）。
2. M0 在语义上不成立（占位名≠原生名）；M1 虽可行但为一个类引入 109 MB 外部依赖和运行时桥，不划算；M2 只需数行静态数据 + 一次重试，且天然符合“按构建身份发布兼容记录、未知构建拒绝”的既有架构（`03-architecture.md:69,77,85`）。
3. B 作为兜底保留，用于未来构建中未及更新别名表、或新增被改名类型/方法时，用唯一性约束避免猜测；不把它作为主路径，因为锚点字段本身也可能被改名且成本更高。
4. 必须把 §4.3 的 4 处签名不匹配作为**独立缺陷**排期；否则即使混淆适配完成，E08、E06/E10/E11 的 `parent` 路径及 ChangeHp/SetSpeed 相关功能仍会失败，容易被误归因为“映射没做好”。

### 6.2 实施范围、优先级与工作量

| 阶段 | 内容 | 文件/接口 | 工作量 | 优先级 |
|---|---|---|---|---|
| P0（最小可行集合） | 为当前 GA 加 1 条类别名：`("Assembly-CSharp","Server","ReqPacket_ExitMirrorDungeonMapNode") → ("", "NBDFGIDHPEN")`；`MemberResolver::class()` 失败后按当前 GA 摘要查表重试并缓存；记录解析来源（`exact`/`alias`）；错误信息保留原规范名+尝试的别名；若已有 `mapping.rs`，把“规范名→原生名”与“规范名↔占位名”两种概念拆开，不要再把映射左列当原生名 | `members.rs`（`class()`、`ResolvedClass`/缓存键）、新增静态别名表（可放 `mapping.rs` 或 `aliases.rs`）、`real.rs` 初始化、诊断/日志白名单 | **小（约 0.5–1 人日）**，含假 API 测试 | P0 |
| P0 测试 | 模拟 API：规范名 class 返回 0、别名命中后返回 `NBDFGIDHPEN`；成员仍走原签名校验；GA 不匹配时别名不生效；错误码仍为 `class_not_found`（带 alias 诊断） | `members.rs` 测试模块 | 含上 | P0 |
| P1（可选加固） | 结构化兜底：类级锚点扫描（可选 API、唯一性、预算、失败码）；类内方法唯一签名匹配；配置/开关便于关闭；fake API 覆盖 0/1/N 候选 | `members.rs`、`bindings.rs` 可选 API 检查、测试 | 中（约 2–4 人日） | P1（未来构建无别名时有用） |
| P2（发布流程） | 离线别名生成/核对脚本：官方映射类型行（或官方 interop `[ObfuscatedName]`）+ 当前 dump/metadata 交叉校验，输出按 GA 摘要绑定的表；新 GA 发布前重新生成；把 `p1c-mapping` 的映射解析器保留为检测/审计工具（不运行时依赖） | 工具脚本/文档，不改游戏与参考目录 | 中（约 1–2 人日 + 每版本维护） | P2 |
| 独立缺陷（非混淆） | 修正 §4.3 四处的调用/规格（ChangeHp 10 参、SetSpeed 3 参、E08 vSync 读数、Component.GetComponentInParent 2 参或换 API）；需要实机/模拟验证，不能用映射替代 | `mods.rs`、`frames.rs`、`access.rs`/`gifts.rs`/`rpg.rs` | 另计（约 1–2 人日） | 另排期失败；不是混淆任务的一部分，但直接影响功能是否可用 |

### 6.3 最小可行集合

- **只做 P0 的 1 条类别名 + 失败诊断**即可让 X02-settle 在当前 GA 上绑定通过；其余功能不会因改名而失败（§4.3 的独立问题除外）。
- 若只允许做“纯映射文件消费”而不改静态数据：当前构建下无可交付收益（官方/本地映射都不提供原生名）。因此若并行任务已实现 `mapping.rs` 的文件解析，也至少需要补“别名桥”（离线表或 interop 提取）才能对当前构建生效。

### 6.4 随游戏更新可能失效的点

1. **GA 摘要变化**：别名表按 GA 绑定，新 GA 必须重新生成（当前表对 `B3CE…` 之外一律不生效；这本身是安全行为）。
2. **新增被改名的类型/方法/字段命中 features**：需要扩表（方法/字段别名目前为 0 条）；字段/方法一旦被改名，B1 锚点也可能失效（`HttpApiSchema` 的字段/方法已全部被改），因此 B 不能替代映射表。
3. **改名类型 namespace 持续为空/规则变化**：别名必须同时携带 namespace；若未来混淆命名模式变化，按名字扫描 B1 的过滤条件需更新。
4. **占位名/官方映射算法或生成器版本变化**：M0/M1 的桥依赖它；M2 只依赖离线校核，更新时需重新核对官方映射与 dump 的一致性。
5. **官方映射滞后/缺失**：检测与离线生成不能假设映射立即可用；必须允许别名表独立于映射发布。
6. **一致性检查**：每次用别名解析后仍应通过成员签名/偏移/类型校验；若官方 map 与当前 GA 不匹配，拒绝使用旧别名（当前 `Scope` 校验思路可沿用）。

## 7 证据索引与复现

### 7.1 统计命令与结果（只读，脚本在 `target/obf-analysis/`）

| 命令 | 关键输出 |
|---|---|
| `python target/obf-analysis/map_stats.py` | 官方 740 = 461 类型+215 字段+55 方法+9 属性；左侧以 `.` 开头 459/461；成员行 0 个以 `.` 开头；`HttpApiSchema` 行；本地 33 = 12 类型+21 成员，`Official:false`；右侧交集 25 |
| `python target/obf-analysis/parse_dump.py` | `lines 2498799 types 52852 elapsed 24.3`（12-24 dump） |
| `python target/obf-analysis/compare.py` | `total entries 236 dedup 235`；class 72 / method 104 / field 59；缺失清单 11 条（含 §4.3 的 4 类 + ReqPacket 5 条 + 2 个特殊路径） |
| `python target/obf-analysis/stats.py` | 类型 1184/52852；方法 34062/340020（10.02%）；字段 404/144621（0.28%）；属性 352/46077；混淆类型内方法 30627/32711（93.63%）；映射类型行 461、规范类型仍在 dump 0/461 |
| `python target/obf-analysis/literal_check.py` | 源码字面量交叉检查，补充抓出 `RecoverAllBreakSections`（已补入表） |
| `python target/obf-analysis/gen_appendix.py` | 附录 73 行类表（结果见附录 A） |

### 7.2 文件:行引用

- 查找逻辑：`native/game-enhancement/src/members.rs:252-326`（`class`，`class_from_name` 精确查）、`328-469`（`method`，name+参数个数+TypeKind+返回类型+唯一性）、`471-533`（`field`）；错误码 `131-147`；`access.rs:54-63`（按 namespace 选 assembly）、`314-325`（`Component.GetComponentInParent`）、`328-376`（`existing`）。
- `mods.rs:15-23`（类常量）；`1987-2003`（ChangeHp Spec，9 参）；`2046-2052`（ChangeMp）；`2153-2178`（BattleActionModel）；`2195-2200`（OnAddUnit）；`2303-2309`（RollOnBattle）；`2326-2332`（GlobalGameManager.SetFrameRateOnSceneLoaded）；`2349-2355`（RpgFieldAttackExecutor）；`2392-2398`（SinManager）；`2413-2418`（BattleBasicUIController）；`489-501`（SetSpeed 2 参）；`421-448`（ChangeHp invoke 9 参）；`1624`（SetSpeed 调用）；`1034`（`_result`）；`1533`（`_CHECK_TARGET`）；`1702`（`_sRemainedCount`）；`1830,1846`（`_id`/`_num`）；`1787`（`maxStack`）；`1813-1821`（`_items`/`_itemList`/`_list`）。
- `security.rs:22-42`（CommonLib 9 导出，X01）；`23-26`（4 个类常量）；`546-596`（settlement 字段净化）；`883-896`（Analytics ctor）；`909-929`（BattleLogger）；`931-971`（settlement ctor）；`972-993`（SpeedHack）。
- `frames.rs:4-9`（常量）；`48-53`（Application/QualitySettings 读）；`116-119`（`get_vSyncCount` 绑定）；`155`（`sceneState`）；`166-179`（LocalSave 字段）。
- `camera.rs:3-14,64-118`；`gifts.rs:3-25,34-56,68-76,84-160`；`inspect.rs:3-33,61-104,122-129,148-151`；`rpg.rs:3-15,34-75,96-137`；`precise.rs:3-10`；`mod.rs:384-427`（`listen` 把 E01 置为静态 String 返回）、`421-427`（scene）。
- 映射语义：`LimbusDecompile\docs\2026-12-25-PortableLethe-Mapping交接.md:81-98`（占位名不是可安装 map key）、`2026-12-24-il2cpp-type-deobfuscation-research.md:188-222`（`LETHENAMES`、`RenameMap.csv.gz`、740 行、官方 deobfuscation 用法）、`PortableLethe\docs\13-本地映射与隔离启动.md:8-19`（本地 mapping 路径/模式）、`12-IL2CPP混淆与metadata-shim.md:9-12`（导出名映射与类型映射是两层）。
- 架构约束：`docs/game-enhancement/03-architecture.md:25`（无外部映射也能解析）、`:31-35`（无映射文件的运行时解析）、`:59`（旧 dump/类型树不进入运行包）、`:77-83`（成员解析与核验）、`:191`（不读取 PortableLethe 生成的映射）；`05-self-features.md:35`（导出树不代表当前构建）；`dispatch/p1c-mapping.md:8-11`（待修正的映射格式假定）。

### 7.3 复现要点

只读即可复现：解析 `dump.cs`（约 24 秒）→ 以 `symbols.py` 的表做精确名比对 → 解码本地映射与读取官方 gzip → 用 `ilspycmd -t Server.ReqPacket_ExitMirrorDungeonMapNode <BepInEx/interop/Assembly-CSharp.dll>` 取 `[ObfuscatedName]`/`GetIl2CppClass`/`GetIl2CppField`（反编译产物只放 `target/`）。未调用游戏、未修改任何游戏/参考目录文件。

## 附录 A 全部符号清单（按类，规范名）

> “解析结果”只表示在 12-24 当前 dump 中按规范名能否找到类/成员；`存在` ≠ 该功能已通过签名/ABI 运行验证。**§4.3 的 4 个签名不匹配不在此表的“存在”保证内**（`UnityEngine.Component.GetComponentInParent`、`UnityEngine.QualitySettings.get_vSyncCount`、`BattleUnitModel.ChangeHp`、`BattleUnitModel.SetSpeed`）。受影响条目仅 `Server.ReqPacket_ExitMirrorDungeonMapNode`（类型改名；其成员名未改）。

| 类（规范名） | 解析结果 | 使用的方法 | 使用的字段 | 使用模块/功能编号 |
|---|---|---|---|---|
| `System.Enum` | 存在（类型名未混淆） | `Parse` | — | all |
| `UnityEngine.Component` | 存在（类型名未混淆） | `GetComponentInParent`, `get_transform` | — | E10/E11/B14, all |
| `System.Type` | 存在（类型名未混淆） | `GetType` | — | all |
| `UnityEngine.Application` | 存在（类型名未混淆） | `get_targetFrameRate`, `set_targetFrameRate` | — | E08 |
| `UnityEngine.QualitySettings` | 存在（类型名未混淆） | `get_vSyncCount`, `set_vSyncCount` | — | E08 |
| `UnityEngine.Time` | 存在（类型名未混淆） | `get_timeScale`, `set_timeScale` | — | E08 |
| `TMPro.TMP_Text` | 存在（类型名未混淆） | `get_text` | — | A26 |
| `MainUI.InventoryUIScrollItem` | 存在（类型名未混淆） | `SetData` | `itemStackText` | A26 |
| ``Singleton`1`` | 特殊：直接读泛型父类字段 `_instance` | — | `_instance` | A16/A26/E08/E05/mods |
| `JsonDataList` | 特殊：按运行时对象 class 句柄解析，不按类名 | `GetData` | — | E05 |
| `UI.Utility.UITextMaker` | 存在（类型名未混淆） | `GetSuccessRateToText` | — | E01 |
| `CharacterAppearanceMarker_CameraShaker` | 存在（类型名未混淆） | `CamShake` | `strength` | E02 |
| `CharacterAppearanceMarker_CameraShaker_Detail` | 存在（类型名未混淆） | `CamShake` | — | E02 |
| `CharacterAppearanceMarker_CameraShaker_Rotation` | 存在（类型名未混淆） | `CamShake` | — | E02 |
| `BattleCamManager` | 存在（类型名未混淆） | `GetDefaultTargetFov`, `Zoom` | `_curMaxZoom`, `_curViewType`, `_isActorAlone`, `_isZoomActorAloneV2Active`, `_zoomActorAloneV2EntryBlendActive`, `_zoomActorAloneV2Fov`, `_zoomActorAloneV2TargetMaxZoom`, `_zoomActorAloneV2UseFov`, `defaultZoom_Battle`, `defaultZoom_Encounter` | E03/E04 |
| `EGOGift.EgoGiftCombinePanelUI` | 存在（类型名未混淆） | `Close` | — | E05 |
| `EGOGift.EgoGiftCombineSlot` | 存在（类型名未混淆） | `SetBaseData`, `get_Data`, `get_UpgradeLevel` | — | E05, E05/E06 |
| `EGOGift.EgoGiftCombineConfirmSlot` | 存在（类型名未混淆） | — | `_data`, `_upgradeLevel` | E05/E06 |
| `UISlot` | 存在（类型名未混淆） | `OnPointerEnter`, `OnPointerExit` | — | E05/E06 |
| `UIButton` | 存在（类型名未混淆） | — | — | E05/E06 |
| `Dungeon.Shop.MirrorDungeonShopItemSlot` | 存在（类型名未混淆） | — | `_item` | E06 |
| `Dungeon.Shop.DungeonShopProduct_EgoGift` | 存在（类型名未混淆） | — | `_egoGiftData` | E06 |
| `Dungeon.Shop.DungeonShopProductBase` | 存在（类型名未混淆） | `get_IsSoldOut` | — | E06 |
| `EGOGiftStaticData` | 存在（类型名未混淆） | `GetDescParams`, `GetEgoGiftLocalizeID`, `GetName`, `GetTier` | — | E05/E06 |
| `TextDataSet` | 存在（类型名未混淆） | — | `_egoGiftData` | E05/E06 |
| `TextData_EgoGift` | 存在（类型名未混淆） | `GetDesc`, `GetName` | — | E05/E06 |
| `LocalSave.LocalPlayerPrefsManager` | 存在（类型名未混淆） | — | `_optionData` | E08 |
| `LocalSave.LocalGameOptionData` | 存在（类型名未混淆） | — | `_battleFrameRate`, `_battleFrameRateIndex`, `_frameRate`, `_frameRateIndex` | E08 |
| `GlobalGameManager` | 存在（类型名未混淆） | `FixedUpdate`, `SetFrameRateOnSceneLoaded` | `sceneState` | E08, E08/M01 |
| `BattleUI.Information.UnitInformationController` | 存在（类型名未混淆） | `ActivateBattleUnitView`, `Close` | — | E09/A16, E09/A16/A22 |
| `BattleUI.BattleUIRoot` | 存在（类型名未混淆） | `UpdateTurnCount` | — | A15 |
| `BattleUI.Information.UnitInformationBuffIconUI` | 存在（类型名未混淆） | `SetData` | — | A22 |
| `MainUI.InventoryUIPopup` | 存在（类型名未混淆） | `Close` | — | A26 |
| `BattleUnitModel` | 存在（类型名未混淆） | `AddShield`, `ChangeHp`, `ChangeMp`, `Die`, `GetActivatedBuffModels`, `GetCoinScaleAdder`, `GetExpectedCoinScaleAdder`, `GetExpectedParryingResultAdder`, `GetIntegerOfOriginSpeed`, `GetMaxMp`, `GetParryingResultAdder`, `GetShield`, `GetSinActionList`, `InstantDeath`, `LoseBuffAllStack`, `LoseBuffAllTurn`, `OnAddUnit`, `RecoverAllBreakSections`, `SetSpeed`, `TryAddBuff_Giver`, `get_Hp`, `get_InstanceID`, `get_MaxHp`, `get_Mp` | — | E09/A16/mods, mods |
| `UnitModel` | 存在（类型名未混淆） | `get_Faction` | — | E09/A16/mods |
| `BuffInfo` | 存在（类型名未混淆） | — | `_name`, `_ownerInstanceID`, `_stack`, `_turn` | A22 |
| `BUFF_UNIQUE_KEYWORD` | 存在（类型名未混淆） | — | — | A23 |
| `RPGSystem.RpgInteractableEffect` | 存在（类型名未混淆） | `Update` | `_resolved`, `_sortRef`, `_visible` | E10/E11 |
| `RPGSystem.RPGUIMainHud` | 存在（类型名未混淆） | `OnDisable`, `Update` | `_vm` | E10/E11/B14 |
| `RPGSystem.RpgMainHudViewModel` | 存在（类型名未混淆） | `get_CurrentRuntimeData` | `_player` | E10/E11/B14 |
| `RPGSystem.RpgPlayerRuntimeData` | 存在（类型名未混淆） | `RestoreToFull`, `SetCurrentHpDirect`, `SetMaxHpDirect`, `get_CurrentHp`, `get_CurrentMp`, `get_MaxHp`, `get_MaxMp` | — | E10/E11/B14, mods |
| `RPGSystem.RpgPlayerManager` | 存在（类型名未混淆） | `GetCurrentRuntimeData`, `GetPlayerPosition`, `GetRuntimeData`, `SetDebugSpeedMultiplier` | `_allProfiles` | E10/E11/B14, mods |
| `RPGSystem.RpgStationaryObject` | 存在（类型名未混淆） | `get_Data` | — | E10/E11/B14 |
| `RPGSystem.RpgStationaryObjectData` | 存在（类型名未混淆） | — | `type` | E10/E11/B14 |
| `RPGSystem.NPC.RpgNpcController` | 存在（类型名未混淆） | — | — | E10/E11/B14 |
| `UnityEngine.Renderer` | 存在（类型名未混淆） | `get_isVisible` | — | E10/E11/B14 |
| `UnityEngine.Transform` | 存在（类型名未混淆） | `get_position` | — | E10/E11/B14 |
| `RPGSystem.RpgSystemManager` | 存在（类型名未混淆） | — | `_current`, `_rpgManagers` | E10/E11/B14 |
| `RPGSystem.RpgPlayerProfileData` | 存在（类型名未混淆） | — | `playerId` | E10/E11/B14 |
| `BattleObjectManager` | 存在（类型名未混淆） | `GetModelList` | — | mods |
| `StageController` | 存在（类型名未混淆） | `CompleteCommand` | — | mods |
| `BuffModel` | 存在（类型名未混淆） | `GetMainKeyword` | — | mods |
| `SinActionModel_Player` | 存在（类型名未混淆） | — | `_CHECK_TARGET` | mods |
| `DanteAbilityManager` | 存在（类型名未混淆） | `GetRemainedCount` | `_sRemainedCount` | mods |
| `DanteAbilityModel` | 存在（类型名未混淆） | `CanUseAbility` | — | mods |
| `UserUISkinData` | 存在（类型名未混淆） | `HasUISkin` | — | mods |
| `CoinModel` | 存在（类型名未混淆） | `RollOnBattle`, `RollOnEvent` | `_result` | mods |
| `BattleActionModel` | 存在（类型名未混淆） | `GetExpectedCalculation`, `GetParryingCalculation` | — | mods |
| `SinManager` | 存在（类型名未混淆） | `AutoSelectByWinRate`, `OnRoundStart_Before`, `set_IsAutoSelecting` | — | mods |
| `BattleUI.UIRoot.BattleBasicUIController` | 存在（类型名未混淆） | `UpdateOperationUIAfterOneFrame` | — | mods |
| `RPGSystem.RpgFieldAttackExecutor` | 存在（类型名未混淆） | `ResolveTargetAttackPower` | — | mods |
| `RPGSystem.RpgArtifactEffectManager` | 存在（类型名未混淆） | `GetAdditionalAttackPowerAdd` | — | mods |
| `RPGSystem.RpgInventoryManager` | 存在（类型名未混淆） | `GetItems` | — | mods |
| `RPGSystem.RpgItemStack` | 存在（类型名未混淆） | `set_Count` | `Data` | mods |
| `RPGSystem.RpgItemData` | 存在（类型名未混淆） | — | `maxStack` | mods |
| `UserDataManager` | 存在（类型名未混淆） | — | `_items` | mods |
| `UserItemData` | 存在（类型名未混淆） | — | `_itemList` | mods |
| `ItemList` | 存在（类型名未混淆） | — | `_list` | mods |
| `Item` | 存在（类型名未混淆） | — | `_id`, `_num` | mods |
| `Server.MirrorDungeonInputAnalytics` | 存在（类型名未混淆） | `.ctor` | `duration`, `keyReal`, `keySynthetic`, `keySyntheticRatio`, `mouseReal`, `mouseSynthetic`, `mouseSyntheticRatio`, `platform` | X02 |
| `Logger.Battle.BattleLogger_V2` | 存在（类型名未混淆） | `SendLog` | — | X02 |
| `Server.ReqPacket_ExitMirrorDungeonMapNode` | 类型改名（需别名） | `.ctor` | `clearTurn`, `inputAnalytics`, `usedDanteAbilityCount` | X02 |
| `Security.SpeedHackHandler` | 存在（类型名未混淆） | `SendReportIfNotReported` | — | X02 |

