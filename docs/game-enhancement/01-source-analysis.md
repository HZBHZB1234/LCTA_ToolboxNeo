# P0-1 参考实现与证据

2026-12-30 · LCTA_ToolboxNeo 0.6.0 · [需求汇总](00-requirements.md) · [功能矩阵](02-feature-matrix.md)

**建议先交付只读诊断和能恢复原状的显示功能。** 最大的启动风险是把 DLL 出现当成引擎就绪。最大的功能误判是把“插件已安装”“挂点存在”“功能有效”“联网安全”当成同一个状态。四者应独立记录。基础库只列为工程前提，功能优先级以矩阵为准。

## 1. 范围与复查方式

本轮只读取文件、Git 对象、二进制字符串和哈希。没有加载样本、启动游戏、运行参考脚本、发送请求或改动安装。需求 `00-requirements.md:15-20` 的统一原生入口、事件驱动、独立解析与共存是后续约束。本阶段覆盖委托列出的来源，视频、另一个控制面板的完整需求拆解和最终联机验收另计。只分析输入反检测、上报改写和结果伪造的历史行为及风险，不提供规避检测、改造真实流量或伪造数据的方案。

两份文档共用以下路径。`前缀/文件:行` 为本机快照的 1 起算物理行，范围含两端。`D:行` 指单个 dump 文件。同一目录后续相对路径沿用该前缀。

| 前缀 | 根目录或文件 |
|---|---|
| G | `C:\Program Files (x86)\Steam\steamapps\common\Limbus Company` |
| A | `D:\Video\FaustLauncher\addons`，以安装副本为准 |
| F | `E:\desktop\work\Mutip\FaustLauncher`，HEAD `5b251b1` |
| L | `E:\desktop\work\LCTA-Limbus-company-transfer-auto`，HEAD `8c2797c` |
| L旧 | L 的 `8c2797c^` 即 `d01ee01`，用 `git show` 读取，未切换工作树 |
| R | `E:\desktop\work\LimbusDecompile`，HEAD `4e276e4`，含提交后新增的本地材料 |
| H、X、M | 分别为 `R/docs`、`R/analysis`、`R/mods` |
| V | `R/LimbusTrainer_v4.6_UI解锁_2026` |
| T、U | 分别为 `R/_trainer_work/decomp_plugin/LimbusTrainer`、`R/_trainer_work/decomp_uiunlock` |
| S | `R/SeedOfMirror-server`，独立仓库 HEAD `9423867` |
| C | `R/il2csharp/out/limbus/r4_final_1229/Assembly-CSharp` |
| D | `R/auto_offset_pipeline/run_20261224_110317/dump/dump.cs` |

### 构建基线与证据强度

- G 的 `GameAssembly.dll` 长 183,068,672 字节，SHA-256 为 `b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1`，与 `H/2026-12-24-il2cpp-type-deobfuscation-research.md:4` 的 Unity 6000.3.12f1 样本一致。`UnityPlayer.dll` 长 36,195,240 字节，摘要前 16 位为 `ea4e1333e9e6bcda`。这只固定了静态样本。
- **现场已有加载器。** `G/doorstop_config.ini:3-4` 启用并指向 `BepInEx\core\PortableLethe.Shim.dll`，该文件与 `PortableLethe` 目录存在。`BepInEx/plugins` 可见 Lethe、PortableLethe.Redirect、LimbusPacketDump、RPGHelper、RetreatProbe、RetreatBuffPreserve 等。文件存在不证明本次加载。默认无 Lethe 的产品路径仍须独立工作，禁止借用现场 mapping 作为必需输入。
- C 用于核对命名空间、继承、属性和可读方法体，D 用于交叉确认签名。两者不能混用布局。例如 `C/LocalSave/LocalGameOptionData.cs:36-39` 与 `D:762615-762617` 的战斗帧率字段同名，布局已不同。`BattlePhaseManager.BeginBattle` 在 `D:22207` 可见，C 的同名类文件只找到 `OnStartBattle` 等方法。未确认 C 生成时的二进制身份，目录日期不能代替指纹。
- 下文“核实”仅指声明、源码或特定历史报告能支持所述结论。DLL 字符串只能提供候选，反编译代码不能代替运行轨迹。未核实项不按同名方法、同名类或旧偏移自动启用。

## 2. FaustLauncher 与十个安装插件

### 2.1 启动器、WarpHook 及 PaneLib

| 层 | 读到的行为与证据 | 对 Neo 的约束 |
|---|---|---|
| 启动器 | `F/functions/launcher/runtime.py:81-101` 创建和卸载 AddonManager。`F/functions/extension/addon/addon_utils.py:502-520,581-700,761-867,946-1002,1379` 扫描清单、按 requires 排序、按启用条件加载可选 scr.py、记回调归属并回收。`F/functions/extension/addon/addon_host.py:502-516,561-599` 负责宿主及游戏启动通知。 | 加载脚本与进入游戏进程是两步。Neo 用固定功能注册表和按会话注销的订阅，不执行外来 Python。 |
| 依赖与命名空间 | `F/functions/extension/addon/required_addons.py:5-15,32` 由模块声明 WarpHook 依赖。`F/functions/extension/addon/namespace_registry.py:159,216` 提供和查询命名空间。 | 注册时校验能力依赖。缺项只停对应功能，依赖循环应报错。 |
| 导出解析 | `A/WarpHook/warphook/base.py:819-865` 调用启动器。`F/functions/base/__init__.py:10-11`、`F/functions/base/compat/il2cpp_exports.py:2-4` 转到 `F/functions/base/runtime/il2cpp_exports.py:56,96-115,135-199,219-258,292-319`。标准导出可直认，改名构建依赖双 DLL 的对应关系与有序基准表，校验唯一性，缓存带版本身份。 | 数量相等仍可能顺序错位，不能据此宣告可用。双 DLL、基准表或解析器版本变化均重验。`F/functions/hook/README.md:6-13` 是另一路离线 dump 索引。 |
| 类型与成员 | `A/WarpHook/src/warp_il2cpp.c:42` 与 `A/WarpHook/README.md:24-34,91-95` 区分导出绑定与类、方法解析。`H/2026-12-24-il2cpp-type-deobfuscation-research.md:24-38,62-64` 记录部分类型和成员也改名。 | 两次验收分别检查 API 是否可用、目标声明是否唯一且签名匹配。仅找到 API 时保留诊断，不开放对应开关。 |
| WarpHook 1.0.31 | `A/WarpHook/addon_info.json:3-7`、`A/WarpHook/warphook/base.py:410-442,681`、`A/WarpHook/warphook/service.py:472,565,688,774-787,854`。按服务需求管理进程注入、会话复用、心跳、事件和停止。`A/WarpHook/src/warp_shm.c:11` 管共享映射。 | 只保留一个原生入口。按进程创建时间和 PID 区分会话，拒绝旧消息。区分停止功能、停止接收命令和模块实际卸载。 |
| 命令与绘制 | `A/WarpHook/README.md:52-78,109-111,213-217` 涵盖字段、对象生命周期、列表、命令泵及保留入口。`A/WarpHook/src/warp_overlay.cpp:309,398-408` 创建独立窗口并投递交互事件。 | `GlobalGameManager.FixedUpdate` 有声明（`C/GlobalGameManager.cs:1174`）。WarpHost 也使用主循环入口，不能假设独占。外绘与游戏内原生 UI 分开验收。 |
| PaneLib 0.1.3 | `A/PaneLib/addon_info.json:3-13`、`A/PaneLib/scr.py:96-159,186-224,343-353,425,459-494,512-546,565-624` 注册功能、查询状态、分派开关，支持本机 WebView、托盘、资源页和 WarpHost 的 ImGui 外绘。 | 面板和子功能按 ID 解耦，由 Vue 显示 Rust 的状态回执。已有 Tauri 通道，无需复制回环 HTTP 服务。README 标题仍为 0.1.0。 |

两个 WarpHook 副本的 `warphook/base.py` 均为 51,436 字节，SHA-256 前 16 位均为 `b97477691d4f396c`，未假设整个目录相同。FrameUnlocker、商店悬停与战斗 UI 各自有控制线程和独立 DLL，分别在 `A/FrameUnlocker/scr.py:219-229,262`、`A/商店饰品悬停描述/scr.py:192,226-227`、`A/战斗UI开关 Native/scr.py:267,336-337` 调用同一解析模块。只停 WarpHook 不能推断这些组件已停。

**共存的首要风险。** `A/WarpHook/README.md:84-89` 有固定等待，`A/WarpHook/src/warp_ready.c:21-42` 已经会查询域。`H/2026-12-28-PortableLethe-FaustLauncher-启动页崩溃.md:5-9,50-55` 将选择页期间的四次崩溃分别归至 WarpHost 和另一独立原生组件。此时 GameAssembly 已出现，真正的初始化尚未完成。初始化前不得用 IL2CPP 调用探测“能否调用”。没有可靠就绪证据时保持等待或跳过，默认环境如何取得这一证据仍未核实。

### 2.2 其余八个插件

版本取各目录 `addon_info.json` 的 version，功能范围以实际入口和游戏声明交叉核对。以下各行的相对路径以 `A/插件名/` 为根。

| 插件 | 可见行为 | 代码与判断 |
|---|---|---|
| FrameUnlocker 0.1.0 | Auto 解除刷新率限制并关闭垂直同步，30/60 档沿用原设置。 | `addon_info.json:3-5`、`scr.py:255,330-338,379`。DLL 可见 LocalGameOptionData 与目标帧率符号。场景重设路径见 `C/GlobalGameManager.cs:761-778`，Unity 属性见 `D:1761586,1766962`。具体 DLL 回调未核实，不能把 Auto 扩展到手动档。 |
| 剧情跳过 0.0.3 | 进入目标场景尝试聚焦，默认用两次按键跳过，检查是否离场并有限重试。 | `scr.py:2-12,255-274,305-324,359-421,456,526-551`。实际依赖 warp.game 事件。`C/SCENE_STATE.cs:6-12` 将 Story 与 StoryMirrorDungeon 分开。脚本声称输入无法区分，未获证实。模拟输入会改变行为。 |
| 麻痹修复补丁 0.1.1 | 调整两个计算返回值，可看命中数，默认倍率 100%、增量 0。 | `README.md:12-35` 示例写三个参数，`scr.py:65-89` 实用四参，与 `C/BattleActionModel.cs:7044,7588` 及 `D:646196,646214` 的 out 参数相符。没有在登记处看到只限麻痹的条件，默认是恒等变换，未证明修复有效或只影响显示。 |
| 商店饰品悬停描述 0.3.8 | 合成材料、已选槽、可合成项和商店品预览，清单提示先打开合成界面。 | `addon_info.json:3-4` 与 `使用说明.txt:96-110` 有出入。后者称 0.3.4 起有备用信息面板。`Source/gift_native.c:1,487-502,512-528,1276-1307` 文件头仍为 0.3.2，但有备用路径。0.3.8 安装 DLL 的实际行为未核实。组合槽继承 UISlot，`D:600840-600843` 确认基类事件。`C/Dungeon/Shop/MirrorDungeonShopItemSlot.cs:21,75` 是 MonoBehaviour，未核实直接声明指针事件。必须分别测商店与合成，不能以扫描候选当作命中。 |
| 舒适的摄像机 0.5.0 | 默认锁技能缩放、关震动。解锁后按百分比调整缩放，震动单独控制。 | `scr.py:40-87,131-164`、`README.md:24-25,43-47`。锁定还可能抑制焦点与平移。锁定和比例模式为不同分支，覆盖时间轴混合器、角色回调与三类震动。禁止固定引用链跨版沿用。 |
| 战斗UI开关 Native 1.8.8-native | F8 总开关，按操作界面、状态与理智、拼点与硬币、TOT 伤害、演出边框选择隐藏范围。 | `A/战斗UI开关 Native/scr.py:241-248,391-428`。DLL 有 BattleUIRoot、BattleEncounterDamageTypoController、SendWillRenderCanvases 字符串，对照 `D:1126813,1136038,2471858`。五个分组与渲染对象映射未核实，隐藏后交互是否仍命中也待测。 |
| ZylarMulti 0.4.5，engine 1.4.0 | 启动器皮肤、被动抓包与增量上传是三个独立行为。 | `README.md:1-14,46-63,83-116,158,184-208`、`scr.py:277-316,562-590`。可采到请求正文，排除下载域和记录截断均造成缺口。和旧 PacketDump 互斥不等于停止存量上传。README 称无关闭项，代码有启动参数和环境禁用分支。默认贡献有外发风险，只取本地摘要和审计思路。 |
| 精准胜率 0.1.1 | 将已有拼点比率格式化为一位小数百分比，面板另收状态事件。 | `README.md:12-24`、`scr.py:68-81,107,134-158` 使用完整名 UI.Utility.UITextMaker。`C/UI/Utility/UITextMaker.cs:469` 与 `D:1125943` 均为 float 入、string 出。百分比精度不保证预测质量。 |

### 2.3 旧版 LCTA 的变速与输入历史

| 证据 | 实际职责 | 可迁移的行为 |
|---|---|---|
| `L/webutils/function_speed.py:1-12,46-60,86-155,162-204,227-291` | OpenSpeedy 控制器懒加载，按 PID 查询进程与附着状态，全局倍率值与是否已启用分开。设速路径可尝试自动附着，另有停用、弹出和关闭。 | 同一会话共享状态，进程重启后清除旧回执。OpenSpeedy 的底层计时目标未核实。 |
| `L/webui/app_api/speed.py:14-45,57-87` | 提供状态、注入、弹出、设值、启停六类接口，区分进程不存在、权限、架构和倍率错误。 | 错误可见，失败时不能把编辑值显示成已生效。 |
| `L/webui/js/speed.js:7-8,69-116,178-198,263-279` | 2 秒轮询，滑块、输入、预设与应用分离；输入限制 0.1–10。后端报错文案给出 0.001–1000。 | 保留显式应用和还原，采用统一校验，页面使用事件回执。两个范围均不是安全范围。 |
| `L/launcher/speed_hotkey.py:54-120,174-206,240-256` | 前台游戏内 Ctrl+S 切换 1 倍与配置值，Ctrl+Shift+S 打开 0.1–10 倍选择器。窗口应用另改开关状态。 | 用真实状态同步快捷键与面板；释放时只移除本功能绑定。 |
| `V/使用说明.txt:87-88`、`T/Trainer.cs:1128,1423-1424,1837-1868` | Trainer 一次设置 Unity 全局 timeScale，说明警告退出战斗可能保持。RPG 另有移动速度接口。 | 统一“恢复”语义，区分进程计时、Unity 时间和探索速度。三者不可叠加推算。 |

输入反检测的三个提交按 Git 对象读取，下面只记录功能边界。

1. `235750d`（2026-08-07）首次加入原生模块、Python 管理器、网页、API 与测试。删除前的 `L旧/hooks/rawinput_hook.c:1-16`、`L旧/webutils/function_input_bypass.py:1-20,221` 表明它会干预输入来源统计，不能归作被动设备诊断。
2. `fdb28f1`（2026-08-10）只改前端。`L@fdb28f1/webui/js/input-bypass.js:28-53,94-97,200` 和提交说明显示，轮询曾用运行值覆盖未应用的选项。Neo 只借鉴编辑草稿、已保存设置、实际状态分离。
3. `8c2797c`（2026-12-27）与其他工具一起移除此功能。`L旧/tests/test_input_bypass.py:37-56,78,102,121,140,188` 覆盖结构、参数解析、配置与映射管理，没有证明游戏内效果或服务端处置。`H/REPORT-2026-10-29-084-script-detection-review.md:10-16` 反驳“采样失效”说法，`H/2026-12-04-simulated-input-and-macro-detection-analysis.md:13-28` 区分平台、统计与处置。历史研究不能证明当前不存在检测，也不能推断处罚规则。该能力排除。

## 3. Trainer 4.6 与 UI 解锁

### 3.1 样本和运行边界

`V/使用说明.txt:1-22,38-52,98-103` 列出工作台 4.6.0、插件 1.57.0、两种模式与快捷键。“稳定”会写回配置，隐藏并关闭部分功能，同一插件仍在。“合法”是原界面文案，不能据此定为增强。`T/Trainer.cs:426-479` 的插件默认文本甚至启用伤害倍率和热键，不能当作面板启动后的真实状态。

`V/plugins/LimbusTrainer.dll` 与 `V/UI解锁/LimbusUiUnlock.dll` 的 SHA-256 前 16 位为 `0fd8e59a006f5c2b` 和 `0171a8548460a1ad`，与 `H/2026-12-26-LimbusTrainer-v4.6-auth-analysis.md:13-19` 样本表相符。`H/2026-12-26-LimbusTrainer-xmod-bepinex-protected-metadata.md:9-29,37-46` 说明随包为定制 BepInEx 和预制 interop。只取样本、版本、行为与冲突证据，排除鉴权授权、更新分发、覆盖安装、节日主题和音乐。

### 3.2 插件内部的职责与反例

| 文件与行 | 可复核的结论 |
|---|---|
| `T/Plugin.cs:8-29`、`T/Trainer.cs:220,756,848-859,925-1017,1025,2448-2477` | BasePlugin 启动 Trainer，安装战斗、Dante 与 RPG 模块。后台循环处理请求、热键、出场队列、RPG、状态发布和单位过期。Neo 应按事件分发，避免复制 18 ms 常驻轮询。 |
| `T/Il2.cs:53-115,156,401,525-583,693,847-893,1063,1432` | 封装可读性、镜像和类查询、方法签名、继承及线程状态。仅按参数数量无法消除同名重载，跨版本只复用校验原则。 |
| `T/Faction.cs:3-8`、`T/Registry.cs:73-156,205-245,283,406-496,557` | 敌、友、未知三态。实例、类型、HP/SP 和最后出现时间共同维护快照。未知阵营不可默认判敌，换场后旧选择失效。 |
| `T/Hooks.cs:987-1034,1132-1201,1277-1294,1373-1459,1522-1617,3342-3357` | 分开处理损伤、死亡、SP、拼点、硬币。`T/Trainer.cs:504-522` 明确 Layer=2 未实现，会回退。另有 ChangeHpMode 的数据解释选项。`T/Hooks.cs:3457` 自检只看两个生命值挂点，无法证明其余功能就绪。 |
| `V/使用说明.txt:82`、`C/BattleUnitModel.cs:29027-29047`、`D:650110` | ChangeMp 形参是新值，方法体先做上下限约束。插件只对负参数做处理。“SP 不减”不能据此推断为阻止所有下降，尤其是正值到较小正值。 |
| `V/使用说明.txt:89-95`、`T/Trainer.cs:1080-1099,2122-2150`、`T/Hooks.cs:1132-1151,3162` | 说明称直接削血受限，实际请求可进入“下次受击”单次状态，持续必杀和登场即死另有状态。`D:650011` 第三个显式参数为 BATTLE_EVENT_TIMING，不能照录说明中的引用类型结论。面板按钮是否可点、实际结算均未核实。 |
| `T/Trainer.cs:58`、`T/AutoBattle.cs:50-116,134-167`、`T/Hooks.cs:2931-3017` | 存在回合、胜率选择与开战逻辑，但 AutoBattleOn 固定为 false，常规启动链未见启用。按停用代码记录，不能归到精准胜率。 |
| `T/Rpg.cs:179-222,265-308,395-446,805-938,1164-1277` | 分离恢复、改上限和现值、攻击加成、改攻击定义、探索速度以及补齐与堆叠饰品。`T/Rpg.cs:363-378,1196-1207` 明确先排队，执行完成后才能确认结果。`T/Trainer.cs:1143-1147,1345-1349,1383-1387` 另有设置 HP、攻击值和 Dante 次数的请求，前端入口未核实。 |
| `V/本版变更-v4.6_UI解锁.md:7-25,31-35`、`U/LimbusUiUnlock/Plugin.cs:45-102`、`U/LimbusOracle/Il2.cs:488,598,680-714` | UI 解锁为独立插件，干预本地皮肤拥有判定。变更记录只验证安装、占用和卸载；不证明服务端权益、所有皮肤或当前联网行为。与 ZylarMulti 的启动器外观无关。 |

`T/Trainer.cs:1200-1216` 的 EnhanceOff 只复位部分战斗开关和击杀状态，未涵盖全局速度、伤害倍率和 RPG 等。Neo 的总停用要逐项返回结果，已经结算的进度不能承诺撤回。

## 4. 出网相关性逐目录审阅

范围为 `M` 下 38 个一级目录，包括测试和共享代码。先筛请求、传输、战报、存档及外部服务引用，再对照入口、README 和调用点判断。排除构建缓存、第三方依赖、历史备份。根目录的导出表和解析产物不算模组。表内证据相对于 `M/目录名/`。**“未见”只适用于所查路径**，没有运行期流量证明。区分直接外发、仅观察、改变后续游戏动作或状态、局部显示四类，不能由目录名推断。

### 4.1 有网络职责、观测行为或服务边界的目录

| 目录 | 判定与依据 | 对功能范围的影响 |
|---|---|---|
| LetheOfficialSupport | **直接介入**。`README.md:6-16,55-62`、`Plugin.cs:38-51` 分列官方数据快照、内容注册、编队同步、业务请求、战报、本地结算及传输限制。 | 针对 Lethe 内容的专用实现。不能证明任意 Trainer 改动受保护；不复制上报改写。 |
| LetheRuntimePatcher | **间接改变网络栈**。`README.md:3-10` 在预加载阶段调整内存内 Lethe 的服务绑定与运行行为。 | 版本和模式改变了实际路径。只根据磁盘 DLL 名判断连接目标不可靠。 |
| LimbusPacketDump | **观察**。`README.md:1-16`、`CaptureCoordinator.cs:10`、`PassiveHooks.cs:26` 关联请求尝试与回包，记录过缺失、错误和版本拒绝。 | 旧 1.117.0 的登录验收不代表当前战斗覆盖。原始正文可能敏感，不引入全量落盘。 |
| MirrorAuto | **间接触发**。`README.md:6-14`、`Plugin.cs:27-37`、`PacketCapture.cs:4-9`。有头流程可推进到结算，采集已拆出，旧文件为兼容外壳。 | 会改变进度与操作时序，不能充当采集器。`MirrorAutoRunner.cs:43-48` 使用 F8/F9。 |
| BotQuixoteNative | **间接触发**。`README.md:18-21`、`src/handlers.cpp:108-153,272,338` 观察联网界面，也能驱动登录和领取。 | 只观察网络框和会发起业务行为要分别评估。 |
| GuestLogin | **身份与会话**。`README.md:1-6,69-71`、`Patches.cs:12-16` 涉及游客注册、续登、账号选择及本地管理。 | 不迁移身份操作，不引入凭据、票据或账号库。 |
| limto-preview | **本地模拟**。`README.md:3-5`、`src/Plugin.cs:19,45-54` 区分入口显示、本地服务与诊断。 | 能模拟一条链不等于整场无网，不能视作全局离线证明。 |
| LimbusMultiplayer | **独立外发**。`Pvp/Transport.cs:63-68,100-102` 为 Steam P2P，`Pvp/BattleLogHasher.cs:16` 涉及对局一致性。 | 与主 HTTP 请求、官服战报分开。对战中禁用影响双方一致性的功能。 |
| AutoTranslateLocale | **独立外发**。`Core/HttpTranslationBackend.cs:17-27,102` 走独立 HTTP 翻译后端。 | 文本可能离开本机，不属于游戏战报。 |
| CacheProbe | **观察**。`ProbePatches.cs:8-10,90-91` 记录缓存及下载请求。 | 可借用计数，不存完整 URL。 |
| CacheWarmer | **主动下载**。`Plugin.cs:46-47,92` 在后台预热目录和资源。 | 不计入玩法上报，需区分额外流量。 |
| DownloadConcurrency | **影响请求调度**。`README.md:3-6` 改变 Addressables 队列并发。 | 网络负荷会变，未见直接改写结算。 |
| KeepCachedVersions | **间接影响下载**。`README.md:3-5`、`Plugin.cs:29` 改变缓存版本保留和重下载条件。 | 与启动资源一致性相关，不作玩法安全措施。 |

### 4.2 主要是本地状态、显示、诊断或支持代码的目录

| 目录 | 判定 | 证据 |
|---|---|---|
| RetreatProbe | 只读记录撤退、返场、状态销毁，未见发包。 | `README.md:1-4` |
| RetreatBuffPreserve | 间接。返场保留效果可能改变战斗结果，区别于上项。 | `README.md:3-7` |
| RPGHelper | 地图分类和显示，读运行时位置。未见独立发送存档。 | `README.md:3-6,88-91`、`RpgApi.cs:43-50` |
| RPGHelper.Tests | 离线验证提交、取消、外部更新，不进入游戏。 | `Program.cs:3-4,20-33` |
| RpgMiniMap | 按楼层推导地图。与 RPGHelper 共享设置页，未见外发。 | `Plugin.cs:11-18`、`MapModel.cs:90,129` |
| RpgNoClip | 间接。通行限制改变可影响位置与事件顺序。 | `README.md:3-7` |
| RpgBlackSquad | 间接。增援 NPC 会影响击杀和进度。 | `README.md:3-7`、`Squad.cs:131-134` |
| RpgWeapons | 当前为武器探针，不能按目标描述当作已可操纵武器。 | `README.md:3-7`、`Plugin.cs:16,44-60` |
| SymbolicToolkitCN | 间接。含 RPG 能力、重战与跨层操作，不能仅按汉化归类。 | `SymbolicToolkit.All.cs:31-38,418-446,1233,3721` |
| LetheRpgStudio | 工程骨架，未见可运行网络组件。 | `README.md:3-6` |
| BattleSnapshot | 间接。存盘本地，恢复涉及重进和状态替换，不等于服务端回滚。 | `README.md:1-6`、`Api.cs:15` |
| DamageTimes10 | 间接。改伤害倍率，会改变对局。 | `DamagePatch.cs:13-32` |
| DisableResonanceLevelUp | 间接。共鸣等级提升被禁用。 | `README.md:3-5` |
| SanityOverflow | 间接。理智溢出转化改变战斗状态。 | `RecoverMpPatch.cs:7-11` |
| SinRegistry | 自定义罪孽标识与资源，与含自定义内容的存档或战报存在潜在关联。 | `README.md:3-6` |
| StrikeCoin | 间接。硬币规则会改变拼点，接收日志对象不证明自己上传。 | `README.md:3-7`、`Patches.cs:356` |
| limto-debug-unlock | 暴露调试操作，后续操作可能改状态，未见独立发送。 | `README.md:6-18` |
| limto-debug-cn | 调试 UI 汉化，软依赖解锁插件，未见直接网络职责。 | `README.md:3-4` |
| BattleBGMExtend | 战斗音频表现，未见业务请求。 | `README.md:1-6` |
| GenshinLoadAnimation | 替换 RPG 加载演出，未见业务请求。 | `README.md:3-7` |
| JealousyShadowRemove | 特定单位的信息呈现变化，未见独立外发。 | `Plugin.cs:23-28` |
| LangFontFallbackFix | 文本字形回退，未见独立外发。 | `README.md:3-6` |
| TypoDamageProbe | 诊断显示与实际伤害的差异，未见独立外发。 | `Plugin.cs:8-12` |
| VirtualPatchProbe | 虚方法兼容性试验，未见业务外发。 | `README.md:3-7` |
| _shared | 公用界面、日志与按键源码，无独立玩法入口。 | `LimbusModKit/Ui/UiKit.cs:12-16` |

### 4.3 SeedOfMirror-server 与资料之间的差别

本表路径相对于 `S/server/src/engine/`。只比较来源、可信程度和测试可用性，排除联机结果构造和回传。

| 分支 | 事实与用途 |
|---|---|
| 普通战斗 | `results.py:1-11` 明确结果由 worker 声明，含假设和不一致时中止条件。它没有观测真实的每次动作。 |
| 镜牢 | `mirror/battle_sim.py:1-6` 自称离线合成，`mirror/battlelog.py:1-5` 单列观测日志。`mirror/settlement.py:1-5` 处理结算和退出。不能把模型输出标为实测或把 HTTP 成功标为业务通过。 |
| 主线和剧情地牢 | `story/battle.py:1-7`、`story/battlelog.py:1-13` 区分模型载荷和日志。`story/rpg.py:1-7` 另有基于静态数据的增量存档状态机。 |
| 专项模式 | `bossraid_battlelog.py:1`、`walpurgis_battlelog.py:1` 各有合成模块。跨模式套用同一结论缺乏证据。 |
| 离线验证 | `fake_transport.py:1-15,34,87` 可作为隔离测试的设计参考。`gates.py:1-8` 的统一出口只能约束经过它的请求，不能替代对游戏与第三方进程的确认。 |

`S/docs/CONFIG-BATTLELOG-CHANNEL-2026-11-07.md:8-10` 与 `H/BATTLE_LOG.md:9-14` 表明战报与主 API 有不同通道。`H/2026-12-19-第十章RPG网络请求逻辑与SeedOfMirror集成可行性.md:12-18,34` 指出 RPG 有独立的进度存档，且某通道零命中不等于未发请求。`H/REPORT-2026-09-28-RPG-save-pipeline-and-mod-feasibility.md:37-63` 与 `X/rpg/RPG_Save.cs:24,116` 还可交叉看本地槽位、存档头和物品类型。**没有证据证明任何现成模组能完整覆盖修改造成的异常。** 安全方案约束本面板的功能启用与诊断数据，不修改游戏原始上报。

## 5. 其他直接影响设计的材料

| 证据 | 影响 |
|---|---|
| `H/LETHE_DLL_FUNCTION_ANALYSIS.md:49-88,117-145,181`、`H/2026-12-29-PortableLethe-标题无声与登录卡住.md:5-9` | Lethe 同时涉及服务、内容和运行期补丁。标题异常另有资源版本混用案例，诊断应分开记录资源、启动和功能状态。 |
| `X/mapping-report-steam-2026-08-04.json:2-6`、`H/2026-12-25-PortableLethe-Mapping交接.md:92-98` | 历史映射数量和开发机实验无法证明本版目标身份，更不能作为默认环境的依赖。 |
| `H/DEBUG_PANEL_MOD_DESIGN.md:1-7,95-109,157`、`H/IL2CPP_VIRTUAL_METHOD_PATCH_ANALYSIS.md:4-9` | 旧设计自述曾构建，本次 M 下未见 LimiNexDebug 目录。虚方法再分派可能导致递归，后续分析修正了旧文归因。只借用分组和单位查看思路。 |
| `H/2026-11-05-immortal-deathprevent-analysis.md:11-16`、`H/2026-11-05-battle-rng-panic-banner-analysis.md:11-20`、`H/2026-11-10-battle-rng-and-railway-seed-analysis.md:12-29` | 免死分层，锁血不能概括所有机制。历史研究发现部分表现和战斗共用随机流，铁路速度可复现也不保证掷骰可复现。动画降噪要验证不跳过逻辑更新，避免以同种子等同结果验收。 |
| `C/RandomLibrary/RandomUtils.cs:55-67`、`C/BattleUI/BattleUnit/TmproCharacterTypoTextEffect.cs:117`、`C/Logger/Battle/BattleLogger_V2.cs:15` | 核到随机入口、文字演出和战报类型。当前版本的全部调用关系和服务端判定未核实。 |
| `X/rpg_settings_ui/sisyphus_tree.txt:1-6`、`X/rpg_settings_ui/battle_settings_tree.txt:1-6`、`H/RPGHELPER_SETTINGS_INJECTION_ANALYSIS.md:81-84,105-125` | 页面存在层级与裁剪，隐藏控件仍可能被命中。优先使用 Neo 设置页。若后做外绘，要测切页、焦点、缩放与命中区域。 |

静态范围内未遇到权限、联网或资料访问阻塞。仍缺干净环境与现场共存的运行验证、若干闭源插件的精确回调及服务端行为证据。验收边界和排除决定见[矩阵](02-feature-matrix.md)。
