# 13 混淆适配与签名修复报告

2026-12-31 · 依据 [14 局部混淆与映射方案分析](14-obfuscation-analysis.md) 与任务补充调整实现。未启动游戏，未修改游戏安装目录或参考目录（`LimbusDecompile`、`PortableLethe`、`BepInEx`），未提交 Git。

## 0 结论摘要

1. **不做全量 mapping。** 官方 `DeobfuscationMap.csv.gz` 与 PortableLethe `mapping-v1` 的左列是 Il2CppInterop 占位名（`.ObjectPublic…`、`field_Private_String_0` 等），不是游戏 metadata 里的原生名；直接拿左列调用 `il2cpp_class_from_name` 对当前构建无效。当前 features 的 234 个唯一符号中 229 个按规范名直接命中，真正受改名影响的只有 `Server.ReqPacket_ExitMirrorDungeonMapNode` 这 1 个类及其 4 个成员引用（X02-settle）。
2. **结构化定位是主路径，别名表只是可选快速路径。** 解析顺序为：精确规范名 → 构建绑定别名表（仅当前 GA 摘要匹配时，快速路径）→ 构建无关的结构定位（唯一不变量锚点）→ 明确失败。删除 `data/aliases.json`、GA 更新或环境没有 PortableLethe/BepInEx 时，结构定位仍能独立找到被改名的类；运行时**不读取** `DeobfuscationMap.csv.gz` 或 PortableLethe 生成的任何映射。
3. **唯一匹配才采用，歧义/缺失即失败。** 类定位要求同程序集镜像内按“字段名+字段类型 + 构造参数个数/类型序列”全部命中且恰好 1 个候选；方法定位要求类已解析、规范名完全不存在、参数个数/类型与返回类型全部一致且恰好 1 个候选。2 个及以上候选返回 `class_ambiguous`/`method_ambiguous` 并列出候选名；0 候选返回 `class_not_found`/`method_not_found`；所需可选 il2cpp API 缺失返回 `structural_unavailable`，不退回猜测。
4. **同时修复 4 处与混淆无关的既有签名不匹配**（12-24 metadata）：`BattleUnitModel.ChangeHp` 9→10 参（保留旧签名探测回退并记录）、`BattleUnitModel.SetSpeed` 2→3 参（同样保留旧签名回退）、`QualitySettings.get_vSyncCount` 不存在（E08 改为只读/写 `Application.targetFrameRate`，保留垂直同步原状）、`Component.GetComponentInParent` 1 参重载不存在（改为 `(Type, bool)` 二参重载）。
5. 覆盖面与免维护程度：当前构建无需人工维护即可定位受改名影响的类（结构定位）；别名表每条记录只在“当前构建已知且格式匹配”时省一次扫描，删掉不影响结果。未来若成员名也被改名，方法级结构定位可覆盖唯一签名的方法；字段名/类锚点字段被改名时需要更新 `structural.json` 或改用更强的锚点（见 §5）。

## 1 为什么不读映射文件

| 方案 | 问题 |
|---|---|
| 运行时读官方/本地映射，把左侧当原生名 | 左侧是 interop 占位名，不是 metadata 原生名；当前构建对受影响类仍 `class_not_found`，且 `Server` 命名空间已被清空 |
| 读 BepInEx interop 的 `[ObfuscatedName]`/`GetIl2CppField` 做桥 | 依赖 109 MB 外部文件、官方 map 已应用、与当前 GA 同版；私服/无 BepInEx 环境不存在；方法原生名仍不可得；与“不依赖 PortableLethe/BepInEx”约束冲突 |
| 运行时读 PortableLethe `mapping-v1` | 12 类型/21 成员，`Official:false`，对 features 命中 0 条，不覆盖 `ReqPacket`；且环境默认未安装 PortableLethe |
| **构建绑定别名表（快速路径）** | 只对已登记 GA 生效，随游戏更新需重新生成；因此只作可选提示，不是主方案 |
| **构建无关结构定位（主路径）** | 不依赖名称/外部文件；需要唯一不变量；依赖 `il2cpp_image_get_class_count`/`image_get_class`/`class_get_fields`/`field_get_name` 等可选导出存在 |

用户补充约束：游戏每次更新都会更换混淆名，默认环境未安装 PortableLethe，因此不得把“按构建绑定的别名表”作为主方案。本轮据此把结构定位提升为失败后的主回退，别名表降级为可选快速路径。

## 2 实现设计

### 2.1 数据文件（共享 crate 内嵌）

- `crates/game-enhancement/data/aliases.json`（schema 1）：`gaSha256`、`entryCount`、`description`、`notes`、`entries[]`。当前 1 条：
  `("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode") → ("", "NBDFGIDHPEN")`。成员名不变，不登记成员别名。
- `crates/game-enhancement/data/structural.json`（schema 1）：构建无关的类定位提示。当前 1 条：规范键 `Assembly-CSharp!Server.ReqPacket_ExitMirrorDungeonMapNode`，候选约束：
  - `candidateNamespace: ""`（12-24 metadata 中改名类型 namespace 被清空）；
  - `candidateNamePattern: "obfuscated11"`（可选的 11 位 `[A-P]` 名称预过滤；可改为 `"any"` 关闭）；
  - `requiredFields`：`clearTurn: I4`、`usedDanteAbilityCount: I4`、`inputAnalytics: Class`；
  - `constructor`：17 个参数的类型序列（`U4, Class, Class, I4, Class, I4, I4, Class, Boolean, Class×6, I4, Class`），与 X02-settle 绑定签名一致。
- 解析器 `crates/game-enhancement/src/mapping.rs` 在加载时校验 schema、GA 摘要 64 位十六进制、`entryCount` 与实际条数、重复键、非法名称/命名空间、锚点数量（至少 2 个不变量）、重复字段锚点、未知锚点类型、未知名称模式等；无效表不生效（`embedded_*` 返回 `None`，单测断言内嵌表通过校验）。
- 运行时绝不读取 `DeobfuscationMap.csv.gz`、`mapping-v1`、interop DLL；这些仅作为离线证据写入文档。

### 2.2 类别名快速路径

`MemberResolver` 新增 `ga_sha256`、`aliases`、`structural` 字段：

- 生产构造 `MemberResolver::with_build(api, Some(payload.build.ga_sha256))`（`RealSession::start` 从附加负载取得 GA 摘要）；测试可用 `with_mapping(api, ga, aliases, structural)` 注入合成表。
- 精确规范名失败后，仅当当前 GA 摘要与表 `gaSha256` 大小写无关相等时，用别名原生 `(namespace, name)` 重试一次；命中后仍必须走后续所有成员签名/字段类型/偏移/静态性校验。
- 未知构建、GA 不匹配、无 GA、条目缺失一律不使用别名（不沿用旧表）。
- 诊断脱敏：`MemberResolver::alias_status()` 返回 `AliasStatus { schema, entries, buildPrefix(前 8 位), buildMatches, enabled, used }`；`mapping_diagnostic()` / `RealSession::mapping_diagnostic()` 输出一行摘要，不含完整摘要、不含别名原生名或游戏数据。`used`/`structural hits` 为本次解析器实例计数。

### 2.3 结构化类定位（主回退）

触发条件：精确名失败 → 别名不可用/未命中别名条目 → `structural.json` 存在对应提示。

规则（`members.rs`）：

1. 在目标程序集对应的 image 内调用 `image_get_class_count` + `image_get_class` 枚举全部类；缺少任一 API、或 `class_get_fields`/`field_get_name` 缺失 → `structural_unavailable`（带缺失原因）。
2. 候选过滤：`class_get_namespace` 等于 `candidateNamespace`；若 `candidateNamePattern=obfuscated11`，类名必须恰好 11 位 `[A-P]`；`class_get_fields` 枚举字段，`field_get_name` + 可选 `field_get_type`/`type_get_type` 校验每个 `requiredFields`；`constructor` 非空时用 `class_get_methods` 找 `.ctor`，校验参数个数、每个参数 `type_get_type`、返回类型为 void。
3. 只有全部锚点命中才计为候选；第 2 个候选出现即返回 `class_ambiguous`（候选数 + 候选名列表），不再继续扫描；扫描结束恰好 1 个才成功并缓存 `ResolvedClass { source: Structural }`；0 个返回 `class_not_found`（`candidates=0`）。单镜像类数超过 `MAX_IMAGE_CLASSES = 131072` 返回 `structural_limit`，不做无界扫描。
4. 别名命中的类 `source=Alias`；精确命中 `source=Exact`。缓存键仍是规范 `(assembly, namespace, name)`，随域代次清空。

### 2.4 结构化成员（方法）定位

`MemberResolver::method`：

1. 先做现有精确匹配（`class_get_method_from_name` + 枚举校验名称、参数个数、参数 TypeKind、返回 TypeKind）。名称+签名恰好唯一即成功，不进入结构路径。
2. 仅当**类内完全不存在规范名方法**（含不同参数个数的同名重载）且调用方提供了返回类型时，才忽略名称在类内做唯一签名匹配；参数个数、参数 TypeKind 序列、返回 TypeKind 必须完全一致。
3. 0 个返回 `method_not_found`；≥2 个返回 `method_ambiguous`（`matches` + 候选方法名列表）。若规范名方法存在但签名不匹配（例如 §3 的 9 参 vs 10 参），直接 `method_not_found`，不把签名缺陷误判为改名、不绑定其他同签名方法。
4. 结果按 `(class handle, 规范名, 参数 kinds, 返回 kind)` 缓存，域变化清空。

字段：当前不做字段级结构回退。字段名是唯一稳定标识，仅按类型/偏移枚举会大量歧义；字段查不到仍返回 `field_not_found`（fail-closed）。当前构建字段名全部保留（4 个成员引用均可按规范名解析）。

## 3 4 处既有签名不匹配（非混淆）

12-24 metadata 依据 `auto_offset_pipeline/run_20261224_110317/dump/dump.cs`；12-17 对照一致。修改前这些签名会产生 `method_not_found`，映射/别名无法修复。

| 项 | 修改前 | 12-24 metadata | 修改后 |
|---|---|---|---|
| `BattleUnitModel.ChangeHp` | `features/mods.rs` 调用与 Hook `Spec` 均为 9 参 | `int ChangeHp(int value, DAMAGE_SOURCE_TYPE, BATTLE_EVENT_TIMING, BattleUnitModel, BattleActionModel, CoinModel, BUFF_UNIQUE_KEYWORD, bool, bool, bool ignoreOnChangeHpAbility=false)` = **10 参** | 调用与 `Spec` 使用 10 参（第 10 个 `false`）；解析/调用先试 10 参，仅在 `method_not_found`/`method_ambiguous` 时回退 9 参旧签名，并在回执 `ModStatus.note` 记录 `legacy_signature:ChangeHp`；调用回退只发生在方法解析失败、不会在运行时异常后重试 |
| `BattleUnitModel.SetSpeed` | 2 参 `(int, bool)` | `void SetSpeed(int value, bool checkMinMax=false, bool isFixed=false)` = **3 参** | 使用 `[I4, Boolean, Boolean]`（`checkMinMax=false, isFixed=false`）；回退旧 2 参并记录 `legacy_signature:SetSpeed` |
| `QualitySettings.get_vSyncCount` | `frames.rs` 绑定 `get_vSyncCount` 并参与所有权/恢复 | `QualitySettings` 只有 `vSyncCount { set; }` 与 `set_vSyncCount(int)`，全 dump 无 `get_vSyncCount` | E08 不再绑定/读取 vSync；仅拥有并恢复 `Application.targetFrameRate`（`get_targetFrameRate`/`set_targetFrameRate` 存在）。`restore_plan` 只判断 `targetFrameRate == -1`；`set_vSyncCount` 不再调用，垂直同步保持原状。若游戏开着垂直同步，解限可能不生效——这是可接受的降级，不猜测恢复值 |
| `Component.GetComponentInParent` | `access.rs` 调用 1 参 `(Class)`；`gifts.rs` E06 预检查也按 1 参 | `UnityEngine.Component` 只有 `GetComponentInParent(Type t, bool includeInactive)` 及泛型重载；`GameObject` 的 1 参重载不属于 `Component` | `access.rs` 统一 `PARENT_ARGS = [Class, Boolean]`，传 `includeInactive=false`；`gifts.rs` E06 预检查同用二参；E06/E10/E11 的 `parent()` 共用此路径 |

受影响功能与解析核对：

- ChangeHp：M04/M05/M06/M07/M13/M14 的 Hook 与 M04/A03/A04/A05/A06/A07 等调用 `change_hp` 的动作；旧 9 参回退只在当前 10 参解析失败时生效。
- SetSpeed：A19/A20/A21 等速度动作；旧 2 参回退同上。
- E08：只读/写 `Application.targetFrameRate`；`QualitySettings` 不再参与绑定，因此不会因缺少 getter 在 `bind` 阶段整组失败。
- E06/E10/E11：`parent()` 二参重载解析通过；签名测试在模拟方法表中断言 1 参会失败、2 参成功；E06 预先绑定 `PARENT_ARGS` 也只接受二参。

## 4 混淆影响面与覆盖

| 符号 | 受改名影响 | 解析路径 | 状态 |
|---|---|---|---|
| `Server.ReqPacket_ExitMirrorDungeonMapNode` | 整类改名，namespace 清空 | 精确失败 →（GA 匹配时）别名 → 结构锚点（3 字段+17 参 `.ctor`，唯一） | 已覆盖；无别名时结构定位仍可命中 |
| 该类 `.ctor`（17 参）、字段 `clearTurn`/`usedDanteAbilityCount`/`inputAnalytics` | 成员名未改 | 类解析后按规范名精确匹配 | 已覆盖；字段名未来若被改名当前会 `field_not_found`（见 §5） |
| 其他 229/234 唯一符号（73 个类中除上述外的 72 个类、104 方法、59 字段） | 否 | 精确规范名 | 不进入任何混淆路径 |
| features 方法级改名 | 当前 0 个 | 类内唯一签名匹配（参数个数+类型+返回类型） | 已实现并有合成方法表测试（唯一/歧义/同名异签 fail-closed） |
| features 字段级改名 | 当前 0 个 | 无结构回退 | fail-closed（`field_not_found`） |

### 歧义/失败时如何降级

- 别名表不可用/GA 不匹配/条目缺失：不是错误，继续结构定位；别名计数不增加。
- 结构类扫描：0 候选 → `class_not_found`（candidates=0，附带诊断）；≥2 → `class_ambiguous`（列出候选名，如 `NBDFGIDHPEN, ABCDEFGHIJK`）；缺 API → `structural_unavailable`；超预算 → `structural_limit`。受影响功能（X02-settle）按现有机制把错误码写入 `X02-settle` 回执并禁用该子域，不影响其他功能。
- 结构方法扫描：0 → `method_not_found`；≥2 → `method_ambiguous`（列出候选名）；同名异签 → `method_not_found`；未提供返回类型 → 不启用结构方法回退。
- 任何解析结果仍经过原有静态性/偏移/类型/参数校验；别名与结构定位都不跳过这些检查。

### 免维护程度

- **类级改名（当前影响面）：无需每版维护。** 只要被改名类仍具有 `structural.json` 中的字段名/类型与 `.ctor` 签名不变量，换 GA/换混淆名后结构定位自动命中；定位不依赖 GA 摘要。
- **别名表：可完全删除/忽略。** 它在当前构建省一次类扫描，但 GA 更新后自动失效并回退结构定位，不阻塞功能。
- **仍需维护的情况：** (a) 锚点字段本身被改名（例如 `HttpApiSchema` 式全字段改名）——类定位会 `class_not_found`；需要更新 `structural.json` 或新增更强锚点（参数个数/类型序列、基类/接口、字段类型布局、调用关系等）；(b) 只改方法名且类内同签名重载不唯一——`method_ambiguous`，需补锚点或人工别名；(c) 字段级改名——当前无回退；(d) 混淆命名规则变化导致 `candidateNamePattern` 过滤不中——把 pattern 改为 `any` 或更新规则；(e) 新受影响的符号需在 `structural.json` 增补提示。

## 5 结构锚点的限制与更稳方向

- 当前只对 `ReqPacket` 给出提示，并非通用“自动发现所有混淆类”。未知的受改名符号不会凭空解析，必须新增提示或别名。
- 锚点依赖的字段名在 12-24 构建保留；游戏曾对 `HttpApiSchema` 等类做过字段级改名，未来 `clearTurn`/`usedDanteAbilityCount`/`inputAnalytics` 若被改名，该提示失效（fail-closed，不误绑）。
- 更强的无名字锚点可考虑：`.ctor` 参数个数+类型序列（已用；17 参序列本身信息量较大）、字段类型/数量/偏移布局组合、基类/接口名称（若未被改名）、对稳定类调用关系/方法体特征、运行时对象创建点。当前未实现更复杂锚点，避免引入猜测和额外扫描成本。
- 性能：类扫描只在精确名+别名都失败且存在提示时触发一次，结果按域缓存；`obfuscated11` 预过滤把候选从全部类型缩到 1,184 个，当前实机未验证扫描耗时；`MAX_IMAGE_CLASSES`/`MAX_METHODS`/`MAX_FIELDS` 提供硬上限。
- 可选 API 缺失（例如没有 `il2cpp_image_get_class_count`/`il2cpp_image_get_class`、`il2cpp_class_get_fields`/`il2cpp_field_get_name`）时明确 `structural_unavailable`，不会退化为猜测；这些名字已在共享规范基线中，但是否导出取决于真实 GameAssembly，本机未调用验证。

## 6 测试与验证

新增/更新测试：

- `crates/game-enhancement/src/mapping.rs`：内嵌别名表/结构提示校验与内容断言；别名状态脱敏；别名解析拒绝坏 schema/坏 GA/条数不符/重复键/非法名/未知字段；结构提示拒绝弱锚点（<2 不变量）/重复字段/重复提示/未知模式/未知类型。
- `native/game-enhancement/src/members.rs`：
  - 合成别名表：GA 命中（`source=Alias`、缓存、`used` 计数、诊断脱敏、成员仍按规范名解析）、GA 不符/无 GA 拒绝、条目缺失拒绝、无表 disabled。
  - 结构类定位：唯一命中（`source=Structural`，别名不可用）、非混淆名/错误命名空间不匹配、2 候选 `class_ambiguous` 列出候选名、0 候选 `class_not_found` candidates=0、缺 `image_get_class_count` → `structural_unavailable`。
  - 结构方法定位：忽略混淆名的唯一签名命中；2 个同签名方法时 `method_ambiguous` 列候选；规范名存在但签名不同时 fail-closed；无返回类型不启用。
  - 当前真实签名方法表：ChangeHp 10 参成功/9 参失败；SetSpeed 3 参成功/2 参失败；GetComponentInParent `(Class,Boolean)` 成功/1 参失败；QualitySettings `set_vSyncCount` 成功/`get_vSyncCount` 失败。
- `features/mods.rs`：`CHANGE_HP_ARGS`/legacy/`SET_SPEED_ARGS`/legacy 规格断言与 `legacy_args` 映射断言。
- `features/access.rs`：`PARENT_ARGS` 为 `[Class, Boolean]`。
- `features/frames.rs`：E08 仅恢复自有 `targetFrameRate`（`restore_plan` 新签名/用例）。
- 原有原生/共享库测试保持通过（原生 65 项、共享库单测 29 项 + 解析集成 15 项）。

命令结果（本机 Windows，未启动游戏；由 `build.ps1 -Check` 组合执行，日志 `target/p1c-build-check.log`）：

| 命令 | 结果 |
|---|---|
| `cargo test --workspace --release --locked --features lcta-neo/game-enhancement-embedded` | 通过：`lcta-neo` 60 passed / 12 ignored；`neo-engine` 18 passed / 2 ignored；`neo-game-enhancement` 29 passed；`resolver` 集成 15 passed；`neo-game-native` 65 passed；`neo-translation` 13 passed；其余 0 项；0 failed |
| `npm run build` | 通过（`vue-tsc --noEmit && vite build`，由 `build.ps1 -Check` 首先执行） |
| `npm test` | 通过：Playwright 82 passed（使用 `NEO_CHROME` 指向本机 `chromium_headless_shell-1243`） |
| `./build.ps1 -Check` | 通过；产物 `release/LCTA_ToolboxNeo.exe` SHA-256 `7E5D921550F3993108ED14543F0A799278B5C96563A369329FD6348910EE8E2D` |
| `./tools/smoke.ps1 -Exe ./release/LCTA_ToolboxNeo.exe` | 通过：`Runtime smoke passed`（self-test / ui-smoke / launcher-smoke / game-enhancement-smoke 全部正常，未启动游戏） |

### 最终命令记录

上述结果即本轮最终执行记录（含最后一次源码修改后的完整重跑；日志 `target/p1c-build-check.log`）。未执行 Git 提交；未启动游戏；未修改游戏安装目录、参考目录（`LimbusDecompile`、`PortableLethe`、`BepInEx`）。

## 7 未验证项与风险

- [ ] 未启动游戏：真实 `GameAssembly.dll` 内 `il2cpp_image_get_class_count`/`image_get_class`/`class_get_fields`/`field_get_name` 是否按预期可调用、扫描耗时、`il2cpp_class_get_methods` 枚举是否包含 `.ctor` 与泛型/无 RVA 方法、`type_get_type` 对真实字段/参数的 TypeKind 是否与 `structural.json` 一致。
- [ ] X02-settle 的真实 `ReqPacket_ExitMirrorDungeonMapNode` 别名/结构定位命中、17 参 `.ctor` 挂钩与净化效果；当前只有静态 dump 证据与假 API 测试。
- [ ] ChangeHp 10 参/SetSpeed 3 参/二参 `GetComponentInParent`/`Application.targetFrameRate` 在真实游戏中的签名、ABI、参数寄存器/栈布局、虚方法/内联与恢复效果；旧签名回退路径未在真实旧版本验证。
- [ ] E08 在游戏开启垂直同步时只设 `targetFrameRate` 的解限效果（可能受 vSync 限制）；未验证真实帧率行为。
- [ ] 结构定位对“锚点字段被改名”或“同名重载同签名”的类无法解析；字段级改名当前 fail-closed。若游戏更新改变命名/字段策略，需要更新 `structural.json`/`aliases.json`（别名可选，结构提示仍需维护）。
- [ ] 未验证在已有 BepInEx/PortableLethe/其他插件共存环境下的解析与钩子冲突；未验证真实网络/结算后果。
- [ ] 参考目录与游戏目录未改动；`dump.cs`/官方映射/interop 仅作为离线证据读取，未进入运行包。
