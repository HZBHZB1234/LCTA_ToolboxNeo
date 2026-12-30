# P0-1 功能矩阵与验收建议

2026-12-30 · Neo 0.6.0 · [来源与证据](01-source-analysis.md) · [需求](00-requirements.md)

**共 54 项，增强 12 项、修改 29 项、安全 13 项。** 其中 23 项排入 P0–P2，15 项限 P3 离线评估，16 项排除。建议先做兼容性诊断、按会话停用、精准胜率文本、减震、合成与商店悬停。先验收独立运行和已有插件时的行为。所有修改默认关闭。没有证据支持把“稳定模式”或“已净化”显示为联网安全。

### 读表规则

- 仅下表带编号的行为计数。每个编号按一项验收，界面入口、同一行为的目标范围和多套参考后端不重复计数。WarpHook、PaneLib 和加载器只作工程参考。
- **增强**限定在显示、易用性或只读观察。**修改**包括时间、自动操作、计算、资源与权益判定。**安全**保护本面板、用户信息与本地会话。风险列列出可观察变化或失败方式，无法推断服务器检测算法、处罚概率或安全倍率。
- **P0** 是启用功能前的安全条件，**P1** 是第一批显示功能，**P2** 需要扩展验证，**P3** 只评估隔离环境中的行为，**排除** 不安排实现。小为单一交互或单个稳定声明，中为多个状态或可逆性验证，大为跨场景、版本、网络或多个子系统。排除项估算的是复刻范围。
- `A` 安装插件，`F` 启动器，`L` 旧 LCTA，`L旧` 为删除前 `d01ee01`，`V` 工作台包，`T` Trainer 反编译目录，`U` UI 插件反编译目录，`M` 模组，`S` SeedOfMirror-server，`H` 分析文档。完整根目录见[来源表](01-source-analysis.md#1-范围与复查方式)。
- `D:行` 指 `auto_offset_pipeline/run_20261224_110317/dump/dump.cs`。`C/` 指 `il2csharp/out/limbus/r4_final_1229/Assembly-CSharp/`。**已给 C 或 D 行号只表示核到声明或可读方法体**。推断的绑定、版本差异、未启用代码均另注。没有游戏侧目标的宿主功能写“不适用”。所有功能都未经本轮游戏内验证。
- 表中“原生”统一指需求指定的 `il2cpp_*` native hook 入口。“事件”指游戏或宿主状态变化驱动，回到 Vue 时只传快照。内存读写为参考行为分类，不隐含允许直接照搬地址或调用约定。所有新增策略为调研建议。

## 一、基础条件与安全功能

| 编号与优先级 | 归属 | 功能与一句话说明 | 参考来源 | 游戏声明与证据 | 建议实现方式 | 风险与检测面 | 共存冲突 | 工作量 |
|---|---|---|---|---|---|---|---|---|
| S01 P0 | 安全 | 环境检查。显示构建、加载器痕迹和当前会话的可信状态。 | `F/functions/base/runtime/il2cpp_exports.py:219-258` `G/doorstop_config.ini:3-4` | 宿主只读文件，不适用游戏类 | 事件，读取文件身份和版本摘要 | 旧安装残留会误判，界面分开“存在”和“已加载” | Lethe、BepInEx、Trainer 同目录不能推定已启用 | 中 |
| S02 P0 | 安全 | 启动等待。未确认引擎完成初始化前保持等待。 | `H/2026-12-28-PortableLethe-FaustLauncher-启动页崩溃.md:5-9,50-55` `A/WarpHook/src/warp_ready.c:21-42` | IL2CPP 初始化生命周期，可靠就绪事件未核实 | 事件，等待正向证明，超时跳过本次会话 | 初始化前调用可导致启动崩溃 | PortableLethe 选择页和 WarpHost 提前探测冲突 | 大 |
| S03 P0 | 安全 | 版本与能力检查。按功能报告导出或签名不可用。 | `F/functions/base/runtime/il2cpp_exports.py:161-199` `A/WarpHook/README.md:91-95` | il2cpp_* 和目标程序集声明，运行地址未核实 | 原生入口前独立校验双 DLL 和基准表身份，拒绝歧义 | 同数异序、同名重载和旧缓存会误绑定 | 不依赖 Lethe 映射，不共享 WarpHook 缓存 | 大 |
| S04 P0 | 安全 | 冲突隔离。相同入口或独占资源重复使用时停用相关项。 | `A/WarpHook/README.md:109-111,213-217` `H/IL2CPP_VIRTUAL_METHOD_PATCH_ANALYSIS.md:4-9` | GlobalGameManager.FixedUpdate，D:613256，第三方占用状态未核实 | 事件，按会话登记来源、目标、读写权和拒绝原因 | 重复回调、递归、误卸载外部代码 | WarpHost 命令泵、Trainer 与 Lethe 补丁可能同点 | 大 |
| S05 P0 | 安全 | 总停用和恢复。逐项显示已还原、需重启或无法撤销。 | `T/Trainer.cs:1200-1216` `A/WarpHook/warphook/service.py:774-787` `A/PaneLib/scr.py:624` | 宿主及各项原目标，无独立游戏方法 | 事件，取消自有订阅、清理排队动作、校验恢复值 | 清开关后速度仍可能残留，已结算进度不可撤回 | 不能卸载外部宿主或恢复覆盖其他插件的新值 | 大 |
| S06 P0 | 安全 | 模式与会话隔离。未知环境或联网时拒绝高风险修改。 | `V/使用说明.txt:38-52` `S/server/src/engine/gates.py:1-8` | 宿主策略，无通用离线标志，真实隔离未核实 | 事件，能力白名单，切换模式先停用再更新控件 | 隐藏开关仍运行，私服标识不足以证明离线 | Trainer 模式与 Lethe 模式各自独立 | 中 |
| S07 P0 | 安全 | 前台热键与冲突提示。只向当前游戏会话分派已启用指令。 | `L/launcher/speed_hotkey.py:54-120` `T/Trainer.cs:1666-1729` `V/使用说明.txt:98-103` | 宿主窗口焦点，不适用游戏类 | 事件，检查前台、重复绑定和修饰键，失焦停发 | 误触、抢焦点、重复执行 | F8 同时见于战斗 UI、Trainer、MirrorAuto，F7/F9 与 RPGHelper 重叠 | 中 |
| S08 P0 | 安全 | 配置草稿与生效状态。支持重载并保留尚未应用的编辑。 | `L@fdb28f1/webui/js/input-bypass.js:28-53,200` `M/RPGHelper.Tests/Program.cs:20-33` `T/Trainer.cs:483,1278` | 宿主配置，不适用游戏类 | 事件，区分草稿、已保存值和运行回执 | 轮询覆盖编辑，旧进程回执误更新 | PaneLib 和 Trainer 配置仅作外部状态，禁止双写 | 小 |
| S09 P0 | 安全 | 本地诊断与隐私。仅记录功能、状态、错误类别和计数，可预览导出。 | `A/ZylarMulti/README.md:184-208` `M/LimbusPacketDump/README.md:8-14` | Neo 自身事件，不适用游戏类 | 事件，本地白名单摘要，不收正文、身份和绝对路径 | 日志或崩溃包泄密，脱敏字段遗漏 | 不能替 ZylarMulti 停止上传或替第三方日志脱敏 | 中 |
| S10 P2 | 安全 | 数据影响提示。显示生效修改可能涉及的业务域和未覆盖状态。 | `H/BATTLE_LOG.md:9-14` `H/2026-12-19-第十章RPG网络请求逻辑与SeedOfMirror集成可行性.md:12-18,34` | Logger.Battle.BattleLogger_V2，C/Logger/Battle/BattleLogger_V2.cs:15，实际发送未核实 | 事件，按启用项关联静态风险表，不采集载荷 | 漏观测不等于无流量，不能显示已净化 | 与 LOS、PacketDump、ZylarMulti 数据边界不同 | 中 |
| S11 P2 | 安全 | 输入状态诊断。展示面板快捷键来源、焦点和失败原因。 | `H/2026-12-04-simulated-input-and-macro-detection-analysis.md:13-28` `L/launcher/speed_hotkey.py:54-68` | 仅面板自身事件，不适用游戏类 | 事件，计数不记原始按键，不干预游戏统计 | 隐私、平台差异与误归因 | 不复用旧反检测模块，不抢第三方监听器 | 小 |

## 二、增强候选

| 编号与优先级 | 归属 | 功能与一句话说明 | 参考来源 | 游戏声明与证据 | 建议实现方式 | 风险与检测面 | 共存冲突 | 工作量 |
|---|---|---|---|---|---|---|---|---|
| E01 P1 | 增强 | 精准胜率。将拼点预测文本显示为一位小数的百分比。 | `A/精准胜率/scr.py:75-86,134` `C/UI/Utility/UITextMaker.cs:469` | UI.Utility.UITextMaker.GetSuccessRateToText(float)，D:1125943 | 原生，限制在文本格式化，保留原值供回退 | 舍入、越界、翻译及文本溢出，不保证命中率 | WarpHook 同名插件会重复格式化，Trainer 改数值会影响输入 | 小 |
| E02 P1 | 增强 | 减弱震动。分别验证普通、细节与旋转震动均可关闭和恢复。 | `A/舒适的摄像机/scr.py:71-86,148-151` | CharacterAppearanceMarker_CameraShaker 及 _Detail、_Rotation 的 CamShake，D:727867,727891,727909 | 原生，限显示层，按场景恢复 | 可能影响演出提示或随机流，未核实副作用 | WarpHook 舒适镜头、Lethe 自定义演出可能同管相机 | 中 |
| E03 P2 | 增强 | 锁定技能缩放。限制剧烈变焦，检查焦点与平移是否受影响。 | `A/舒适的摄像机/scr.py:64-69,139-141` `C/SD/CharacterAppearance.cs:6527,6563,6681` | BattleCameraZoomMixer 和 OnBattleCamZoomMixerBehaviour 的 ProcessFrame，D:725890,730267，另有角色 Zoom 回调 | 原生，按镜头开始与结束事件恢复视觉参数 | 剧情特写、镜头切换可能卡在错误倍率 | 与 E04 互斥，WarpHook 和 Lethe 时间轴也可能接管 | 中 |
| E04 P2 | 增强 | 按比例缩放。解锁镜头后可单独调节技能变焦幅度。 | `A/舒适的摄像机/README.md:43-47` `A/舒适的摄像机/scr.py:142-147` | OnBattleCamZoomClip.CreatePlayable 与 SD.CharacterAppearance.OnTimelineClip_Camera_ZoomV2Begin，D:730135,1210622，字段链未核实 | 原生加临时参数处理，100% 保持原状 | 共享片段被累乘，时间轴版本漂移 | 锁定时禁用，与其他相机倍率插件互斥 | 大 |
| E05 P1 | 增强 | 合成饰品悬停。对材料、已选槽和候选项展示名称、等级与说明。 | `A/商店饰品悬停描述/Source/gift_native.c:487-502,1276-1307` `C/EGOGift/EgoGiftTooltip.cs:40,130` | EgoGiftCombineSlot、EgoGiftCombineConfirmSlot 继承 UISlot，D:788246,787227,600840-600843，EgoGiftTooltip.SetUpDataAndOpen，D:789447 | 原生事件，指针进入和退出绑定提示，关闭面板清空 | 空槽、复用槽、升级级别和提示残留 | 与 GiftHoverNative 及 Lethe 自定义饰品 UI 同点 | 中 |
| E06 P1 | 增强 | 商店饰品悬停。浏览商品时显示详情，不触发购买。 | `A/商店饰品悬停描述/使用说明.txt:96-110` `A/商店饰品悬停描述/Source/gift_native.c:512-528,1279-1307` | Dungeon.Shop.MirrorDungeonShopItemSlot.SetData，C/Dungeon/Shop/MirrorDungeonShopItemSlot.cs:75，DungeonShopProduct_EgoGift._egoGiftData，D:1225041，直接悬停回调未核实 | 事件加只读商品快照，优先验证首次未开合成页的行为 | 价格和售罄刷新后指向旧商品 | GiftHoverNative 重复提示，Lethe 商品子类可能缺字段 | 中 |
| E07 P2 | 增强 | 战斗 UI 分组显隐。一次切换 HUD、状态、拼点、总伤害和演出边框的选定组合。 | `A/战斗UI开关 Native/scr.py:241-248,391-428` `C/BattleUI/UIRoot/BattleBasicUIController.cs:189` | BattleUIRoot、BattleEncounterDamageTypoController、Canvas.SendWillRenderCanvases，D:1126813,1136038,2471858，DLL 实际绑定未核实 | 事件，分组保存显隐快照，提供无条件恢复入口 | 透明按钮仍可点，误遮字幕与重要提示 | Trainer 与 MirrorAuto 均占 F8，Lethe 可能增添 UI 节点 | 大 |
| E08 P2 | 增强 | Auto 帧率解限。仅对自动档解除限制并允许恢复垂直同步。 | `A/FrameUnlocker/addon_info.json:3` `A/FrameUnlocker/scr.py:330-338,379` `C/GlobalGameManager.cs:761-778` | LocalGameOptionData._battleFrameRate 与 _battleFrameRateIndex，D:762615-762617，Application.targetFrameRate 和 QualitySettings.vSyncCount，D:1761586,1766962，DLL 回调未核实 | 场景及设置事件，变更前保存两项原值 | 功耗、撕裂、帧相关演出和随机消耗，影响玩法则重新分类 | 停用其他限帧写入时才接管，禁止与 FrameUnlocker 双写 | 中 |
| E09 P2 | 增强 | 战斗单位查看。显示阵营、实例、HP/SP 和快照时效，可本地导出。 | `T/Registry.cs:84-156,205-224,496` `T/Faction.cs:3-8` `T/Trainer.cs:2062-2121` | BattleUnitModel.InstanceID、Hp、MaxHp、Mp、GetMaxMp，D:647681,649873-649888,650026 | 只读内存和事件快照，换场清空，仅展示可见信息 | 过期引用、未知阵营、导出超量信息 | Trainer 已有单位表，Lethe 自定义类型需保留未知态 | 中 |
| E10 P2 | 增强 | RPG 地图标注。按类别显示可交互对象，退出地图时隐藏。 | `M/RPGHelper/README.md:3-6,88-91` `M/RPGHelper/RpgApi.cs:43-50` | RPGSystem.RpgHub.Get、RpgStaticDataManager.GetAllAny、RpgSystemManager.SetRpgVisual，C/RPGSystem/RpgHub.cs:57、C/RPGSystem/RpgStaticDataManager.cs:1502、C/RPGSystem/RpgSystemManager.cs:166 | 楼层事件加只读快照，复用面板分类开关 | 遮挡、剧透和场景切换后残留 | 现场已有 RPGHelper，禁用重复叠层和设置页注入 | 大 |
| E11 P2 | 增强 | RPG 小地图。显示当前楼层几何和可见标记。 | `M/RpgMiniMap/Plugin.cs:11-18` `M/RpgMiniMap/MapModel.cs:90,129` | RPGSystem.TileMap.TileMapDataRuntime.GetTileData，C/RPGSystem/TileMap/TileMapDataRuntime.cs:426,452 | 只读地图，换层重建，位置事件更新 | 未探索区域泄露、世界坐标与格坐标偏差 | RpgMiniMap 同功能，RPGHelper 共享设置区域 | 大 |
| E12 P2 | 增强 | 启动器外观预览。只在 Neo 内预览和撤销自有主题。 | `A/ZylarMulti/README.md:40-63` `A/ZylarMulti/scr.py:144,255-287` | 宿主主题，不适用游戏类 | 其它，使用 Vue 样式变量和本地偏好，不导入第三方资源 | 误删用户主题或错误暗示已取得游戏皮肤 | 与 UI 解锁无共享目标，不写 Faust 的皮肤目录 | 小 |

## 三、修改行为对照

`B` 在以下各行均指 `BattleUnitModel`，`RPG` 命名空间为 `RPGSystem`。同一方法可能在其他类中另有声明。这里核对的是功能语义，不给出联机修改方案。P3 的建议验收限隔离的离线模型，未能独立证明隔离时不开放执行。

| 编号与优先级 | 归属 | 功能与一句话说明 | 参考来源 | 游戏声明与证据 | 建议实现方式 | 风险与检测面 | 共存冲突 | 工作量 |
|---|---|---|---|---|---|---|---|---|
| M01 P3 | 修改 | 剧情自动跳过。进入剧情时请求跳过，离开场景或取消后停止。 | `A/剧情跳过/scr.py:2-10,305-324,421-456,544-551` | GlobalGameManager.sceneState 和 SCENE_STATE.Story，D:613044,612537，原生跳过方法未核实 | 场景事件，离线验证确认、取消与去重，不抢焦点 | 误跳选择、重复按键和输入来源统计 | WarpHook 剧情插件及 MirrorAuto 可能同时动作 | 中 |
| M02 P3 | 修改 | 全局变速与复位。提供预设、显式应用、前台切换和一键恢复。 | `L/webutils/function_speed.py:227-291` `L/webui/app_api/speed.py:57-87` `L/webui/js/speed.js:69-116` `L/launcher/speed_hotkey.py:68-115` `T/Trainer.cs:1423-1424,1837` | UnityEngine.Time.set_timeScale(float)，D:1787476，OpenSpeedy 底层目标未核实 | 统一事件，隔离评估 Unity 时间属性，不引入第二套计时后端 | 操作节奏、演出、冷却与会话残留 | Trainer、OpenSpeedy、RPG 移速可能叠加 | 大 |
| M03 排除 | 修改 | 麻痹胜率修正。参考代码可改变两类计算返回值，默认无数值变化。 | `A/麻痹修复补丁/README.md:12-35` `A/麻痹修复补丁/scr.py:65-89` | BattleActionModel.GetExpectedCalculation 和 GetParryingCalculation，C/BattleActionModel.cs:7044,7588，D:646196,646214 | 原生参考，只做离线公式对照，不上线 | 非麻痹也可能受影响，预测与实际分歧 | WarpHook 同插件、Trainer 拼点和 E01 显示一起影响解释 | 大 |
| M04 P3 | 修改 | 己方伤害倍率。比较我方攻击造成的伤害变化。 | `V/使用说明.txt:81` `T/Hooks.cs:1188-1201,1614-1617` | B.GiveHpDamage、TakeAttackHpDamage、ChangeHp，D:649627-649630,650011 | 原生参考，离线伤害事件对照 | 伤害、击杀、回合与战报不一致 | Trainer、DamageTimes10、Lethe 技能倍率可能重复 | 大 |
| M05 P3 | 修改 | 受伤倍率。独立评估我方承受的伤害。 | `T/Trainer.cs:433-438,500-504` `T/Hooks.cs:1198,1614` | B.TakeAttackHpDamage、ChangeHp，D:649627,650011 | 原生参考，离线区分攻击、持续伤害和友伤 | 生命轨迹与触发状态异常 | Trainer 受伤、无敌和 Lethe 自定义受击有顺序冲突 | 大 |
| M06 P3 | 修改 | 伤害结算层选择。区分自动与血量结算，标明未实现的技能专用层。 | `T/Trainer.cs:504-515` `T/Hooks.cs:504-508,1188` | B.TakeAttackHpDamage、ChangeHp，D:649627,650011，独立技能层未核实 | 其它，离线分支测试，拒绝无实现枚举 | 多次计入同一伤害，配置与实际不同 | 与 M04、M05、Trainer 和 DamageTimes10 共享计算 | 中 |
| M07 P3 | 修改 | 我方生命保护。区分常规失血、死亡和脚本推进。 | `V/使用说明.txt:80` `T/Hooks.cs:987-1018,1162` `H/2026-11-05-immortal-deathprevent-analysis.md:11-16` | B.Die、ChangeHp，D:649666,650011，特殊死亡覆盖未核实 | 原生参考，离线生命周期模拟 | 死亡条件、阶段推进和回合快照异常 | Trainer、Lethe 免死脚本与 M05 重叠 | 大 |
| M08 P3 | 修改 | 全体回血。一次性恢复当前有效友方单位。 | `T/Trainer.cs:1886-1926` `T/Registry.cs:406-496` | B.RecoverFullHp，C/BattleUnitModel.cs:27099，D:649921 | 事件，离线核对有效人数、失效与未知对象 | 治疗来源缺失、误选敌方或退场单位 | Trainer、RetreatBuffPreserve 和自定义治疗回调叠加 | 中 |
| M09 P3 | 修改 | SP 消耗保护。核对负参数处理与真正不减之间的差异。 | `V/使用说明.txt:82` `T/Hooks.cs:1277-1294` | B.ChangeMp(int newMp)，C/BattleUnitModel.cs:29027-29047，D:650110 | 原生参考，离线测试正降、跨零、负升三种情况 | 可能错误抬高负 SP 或漏掉正常下降 | Trainer、SanityOverflow 与恐慌脚本改变理智语义 | 中 |
| M10 P3 | 修改 | 指定或全体 SP。一次设置目标值并报告成功、跳过与失败。 | `T/Trainer.cs:1121,1167,1929-2051` | B.InstanceID、Mp、GetMaxMp、ChangeMp，D:647681,649888,650026,650110 | 事件，离线检查范围、阵营与旧实例失效 | 越界、理智与恐慌状态不一致 | M09、Trainer 和 SanityOverflow 同时生效会改变回读 | 中 |
| M11 P3 | 修改 | 拼点判定加成。对比预测和实际拼点判定。 | `V/使用说明.txt:83-84` `T/Hooks.cs:1373-1400,3342-3347` | B.GetParryingResultAdder 与 GetExpectedParryingResultAdder，D:649060,649063 | 原生参考，离线比较预测与结算 | 胜负分布和后续战斗轨迹异常 | Trainer、麻痹补丁与 Lethe 技能修正可能叠加 | 大 |
| M12 P3 | 修改 | 硬币威力加成。评估硬币对拼点和伤害的双重影响。 | `V/使用说明.txt:85-86` `T/Hooks.cs:1431-1458,3352-3357` | B.GetCoinScaleAdder 与 GetExpectedCoinScaleAdder，D:649045,649048 | 原生参考，离线比较正负币和边界值 | 溢出、伤害和判定同时改变 | Trainer、StrikeCoin、Lethe 自定义币互相影响 | 大 |

### 敌方、资源与 RPG

| 编号与优先级 | 归属 | 功能与一句话说明 | 参考来源 | 游戏声明与证据 | 建议实现方式 | 风险与检测面 | 共存冲突 | 工作量 |
|---|---|---|---|---|---|---|---|---|
| M13 排除 | 修改 | 敌方单次削血。记录指定剩余生命和下一击清空两种命令的共同状态。 | `V/使用说明.txt:94-95` `T/Trainer.cs:1097-1099,2122-2150` `T/Hooks.cs:1132-1149` | B.ChangeHp，D:650011，直接按钮可用性未核实 | 原生参考，仅离线区分单次与常驻语义 | 目标错位、跳阶段、伤害和剩余生命矛盾 | Trainer 的单次和持续必杀共享状态 | 大 |
| M14 排除 | 修改 | 后续伤害必杀。记录受击才触发的持续清空行为。 | `V/使用说明.txt:89` `T/Hooks.cs:1132-1151` | B.ChangeHp，D:650011，特殊目标实际效果未核实 | 原生参考，不交付写入 | 击杀来源和伤害分布异常，可能卡关 | M13 和 Trainer、Lethe 免死及反击脚本冲突 | 大 |
| M15 排除 | 修改 | 敌方登场即死。敌人登记后延迟处理，无需出手。 | `V/使用说明.txt:90` `T/Hooks.cs:671-708,830,1915` `T/Trainer.cs:951` | B.OnAddUnit、InstantDeath，D:647747,650200，排队实际延时未核实 | 事件队列参考，不调度击杀 | 波次、出生演出和胜利判定错序 | Trainer 及 Lethe 多阶段首领存在重复或跳阶段风险 | 大 |
| M16 排除 | 修改 | 光之树苗不消耗。记录 Dante 能力次数保持行为。 | `V/使用说明.txt:91` `T/Hooks.cs:2306-2361,2662-2750` | DanteAbilityManager.GetRemainedCount、UseCount、CanUseAbility，D:128342-128363 | 原生参考，不操作资源 | 使用历史和剩余次数可能不一致 | Trainer 与自定义能力规则同点 | 大 |
| M17 排除 | 修改 | 指定树苗次数。插件另有设定次数命令，面板入口未核实。 | `T/Trainer.cs:1383-1387` `T/Hooks.cs:2606-2634` | DanteAbilityManager._sRemainedCount，C/DanteAbilityManager.cs:22，当前存储布局未核实 | 内存写入参考，排除 | 持久资源不一致，跨版写入损坏 | 与 M16、Trainer 对同一资源的管理冲突 | 大 |
| M18 排除 | 修改 | 胜率自动战斗。观察回合自动选牌与开战的停用代码。 | `T/Trainer.cs:58` `T/AutoBattle.cs:87-116,134-167` `T/Hooks.cs:2931-3017` | SinManager.AutoSelectByWinRate、NewOperationAutoSelectManager.SetWinRateToggle、BattlePhaseManager.BeginBattle，D:212456,1143197,22207，启动未核实 | 仅记录事件设计，固定关闭 | 连续自动操作、误开战、回合时序异常 | MirrorAuto、BotQuixoteNative 或手动选择重复 | 大 |
| M19 P3 | 修改 | RPG 全队恢复。按当前生命上限恢复探索角色。 | `T/Trainer.cs:1091-1093` `T/Rpg.cs:848-885` | RpgPlayerRuntimeData.RestoreToFull，D:971651 | 事件，只评估离线角色快照 | 治疗与关卡资源来源异常，可能进入存档 | Trainer、SymbolicToolkitCN 和生命监听器重复刷新 | 中 |
| M20 P3 | 修改 | RPG 指定生命。插件可同时调整最大和当前生命，面板入口未核实。 | `T/Trainer.cs:1143-1147` `T/Rpg.cs:805-845` | RpgPlayerRuntimeData.SetCurrentHpDirect 与 SetMaxHpDirect，D:971660,971666 | 事件，离线验证上限与当前值一致性 | 关卡平衡、存档范围和界面值可能不一致 | 与 M19 及 Trainer 上限管理互相影响 | 中 |
| M21 P3 | 修改 | RPG 攻击加成。比较追加值对现场攻击和饰品计算的影响。 | `T/Rpg.cs:395-446,522-560` `T/Trainer.cs:1285-1288,1329-1340` | RpgFieldAttackExecutor.ResolveTargetAttackPower、RpgArtifactEffectManager.GetAdditionalAttackPowerAdd，D:948466,964789，所选分支未核实 | 原生参考，离线分支对照 | 重复加成、击杀与探索进度异常 | Trainer、RPG 饰品和自定义武器可能叠加 | 大 |
| M22 排除 | 修改 | RPG 攻击值覆盖。直接改攻击定义，区别于临时加成。 | `T/Trainer.cs:1345-1349` `T/Rpg.cs:1164-1186` | RpgAttackTypeData.attackPower，C/RPGSystem/RpgAttackTypeData.cs:26，工作台入口未核实 | 内存写入参考，禁止写共享定义 | 波及多单位，无法确认完整恢复 | M21、Trainer 和 Lethe 内容可共用定义 | 大 |
| M23 排除 | 修改 | RPG 饰品全满。参考先补缺失物品再叠已有栈。 | `T/Trainer.cs:1400-1402` `T/Rpg.cs:1210-1277,1289-1311` | RpgInventoryManager.AddItem、RpgItemStack.Count、RpgItemData.maxStack，C/RPGSystem/RpgInventoryManager.cs:338、C/RPGSystem/RpgItemStack.cs:15、C/RPGSystem/RpgItemData.cs:16 | 事件和背包写入参考，排除 | 物品来源、数量和存档异常，遍历范围可能超过饰品 | 与 Trainer、SymbolicToolkitCN、Lethe 自定义物品冲突 | 大 |
| M24 P3 | 修改 | RPG 探索移速。独立于全局时间调节移动倍率。 | `T/Trainer.cs:1370-1374` `T/Rpg.cs:894-948` | RpgPlayerManager.SetDebugSpeedMultiplier，D:967519，C/RPGSystem/RpgPlayerManager.cs:6186 | 事件，仅离线验证换层、重建与恢复 | 移动轨迹和事件触发顺序改变 | 与 M02、RpgNoClip 或 Trainer 倍率叠加 | 中 |
| M25 排除 | 修改 | 全部 UI 皮肤解锁。独立插件改变本地拥有判定。 | `V/本版变更-v4.6_UI解锁.md:7-25` `U/LimbusUiUnlock/Plugin.cs:45-102` | UserUISkinData.HasUISkin，D:758299,758310，实际联网影响未核实 | 原生参考，不实现权益绕过 | 拥有权和本机选择不一致，卸载不保证恢复偏好 | 与同名插件和 Lethe 外观逻辑冲突，和 E12 无关 | 中 |

## 四、敏感能力与不纳入项

这里按行为归属。即使历史界面称为安全，干预统计或上报仍归修改。X 项只计入调研总量。

| 编号与优先级 | 归属 | 功能与一句话说明 | 参考来源 | 游戏声明与证据 | 建议实现方式 | 风险与检测面 | 共存冲突 | 工作量 |
|---|---|---|---|---|---|---|---|---|
| X01 排除 | 修改 | 输入反检测。历史组件会干预游戏输入来源统计。 | `L旧/hooks/rawinput_hook.c:1-16` `L旧/webutils/function_input_bypass.py:1-20` `L旧/tests/test_input_bypass.py:37,140,188` | CommonLib 输入统计子系统，当前绑定未核实，不列绕过点 | 不移植，仅保留 S08 和 S11 的界面经验 | 统计失真、合规及账号风险，旧测试不能证明安全 | 可能与其他输入监听或辅助组件冲突 | 大 |
| X02 排除 | 修改 | 出网上报改写。参考守卫涉及内容标识、战报和结算处理。 | `M/LetheOfficialSupport/README.md:6-16,55-62` `H/BATTLE_LOG.md:9-14` | 业务、战报和进度域，完整覆盖未核实，不列干预点 | 不改原始请求，采用 S06 的功能限制与 S10 的影响提示 | 改写破坏数据完整性，漏报、回包不一致和账号风险 | LOS、Lethe 路由、采集插件可能观察到不同状态 | 大 |
| X03 排除 | 修改 | 伪造战斗结果或日志。模型可生成模拟材料，不能代表真实对局。 | `S/server/src/engine/results.py:1-11` `S/server/src/engine/mirror/battle_sim.py:1-6` `S/server/src/engine/story/battle.py:1-7` | 独立服务端模型，不适用本地游戏挂点 | 仅区分模拟和观测材料，禁止用于真实提交 | 伪造结算、进度污染与封禁风险 | 与真实客户端、镜之种任务及日志证据混淆 | 大 |
| X04 排除 | 安全 | 全量抓包与后台贡献。区分本机采集和另一条外发链。 | `A/ZylarMulti/README.md:83-116,165-208` `A/ZylarMulti/scr.py:582-590` `M/LimbusPacketDump/README.md:1-14` | UnityWebRequest 和外部上传器，本版全通道覆盖未核实 | 不收集正文、不接上传，仅保留 S09 | 会话数据、请求正文和用户标识可能外泄 | PacketDump、ZylarMulti 与旧采集插件有重复风险 | 大 |
| X05 排除 | 修改 | 游客登录与账号管理。改变登录流程或切换用户。 | `M/GuestLogin/README.md:1-6,69-71` `M/GuestLogin/Patches.cs:12-16` | 历史 LoginSceneManager，当前身份流程未核实 | 不接管登录，不读取凭据 | 账号混用、隐私和进度归属错误 | 与 Steam、GuestLogin、Lethe 登录路径冲突 | 大 |
| X06 排除 | 安全 | 全量探针与 UI 文本追踪。参考可导出类型、方法和界面文本。 | `T/Trainer.cs:1103-1106,2162-2252,2313` `T/Hooks.cs:2769-2788,2835-2839` | TMPro.TMP_Text.set_text 是插件候选，安装链及实际命中未核实 | 不用通用追踪，只保留 S03 与 S09 的最小诊断 | 正文泄露、高频回调、输出体积无界 | 与翻译、字体修复和 Lethe 文本回调叠加 | 大 |

## 五、建议优先级与验收顺序

| 顺序 | 范围 | 完成判据 |
|---|---|---|
| 1 · P0（9 项） | S01–S04 → S05–S06 → S07–S09 | 同一功能两次启用只登记一次。未知版本、初始化未完成、签名歧义、写入冲突分别有原因。旧会话的消息不能使新会话显示已启用。 |
| 2 · P1（4 项） | E01 → E02 → E05 → E06 | 先验文本，再验相机与两种饰品界面。每项独立关闭后恢复原显示，失败不影响其他三项。 |
| 3 · P2（10 项） | S10–S11 → E03–E04 → E07–E09 → E10–E11 → E12 | 明确未覆盖状态。逐项证明只影响显示或面板，发现操作、数值或结算差异时回到修改类。E12 与游戏无直接关联，最后评估。 |
| 4 · P3（15 项） | M01–M02、M04–M12、M19–M21、M24 | 只在无网络传输的模型中核对行为、互斥和恢复。不得据此标为联机已验证。 |
| 排除（16 项） | M03、M13–M18、M22–M23、M25、X01–X06 | 分别涉及效果未证、跳过战斗或资源规则、停用代码、共享定义和背包写入、权益、上报完整性、隐私及身份。具体理由见各行。 |

工作台鉴权与授权、安装器、第三方插件下载、热更新、节日音频、第三方素材不计为产品行为。自动刷牢和镜之种已有的任务执行不重复立项。其余模组只有可直接迁移的显示行为及安全边界进入矩阵，逐目录判断见[来源分析第 4 节](01-source-analysis.md)。

### 安全措施能覆盖什么

下表按行为列举**需要再验证的影响范围**。这些都是风险假设，并未确认每项会发送哪些数据。S06 是启用限制，S09 只管面板自身日志，S10 只说明风险。未实现或验证任何游戏上报净化。需求汇总第 5 节的最终逐字段复核仍未完成。

| 修改编号 | 潜在影响 | 本阶段建议 | 游戏上报净化覆盖 |
|---|---|---|---|
| M01、M18 | 操作时序、场景推进、自动选择 | M01 仅离线评估，M18 排除 | 未核实，按未覆盖处理 |
| M02、M24 | 全局时间、探索移动和事件顺序 | S06 禁止联网启用，S05 单独核对恢复 | 未覆盖 |
| M03、M11–M12 | 预测、胜负、硬币及后续状态 | M03 排除，其余只做离线对照 | 未覆盖 |
| M04–M10、M13–M15 | 生命、理智、伤害、击杀与波次 | 隔离模型对照，排除强制削血或击杀 | 未覆盖 |
| M16–M17、M25 | 次数、使用记录和本地外观选择 | 排除，不推断服务端拥有状态 | 未核实，按未覆盖处理 |
| M19–M23 | RPG 生命、攻击、物品与独立存档 | 不允许改动真实存档，排除共享定义与背包写入 | 未覆盖 |
| X01–X03、X05 | 统计、上报完整性与账号归属 | 排除，不接管第三方流量和身份 | 不提供改写 |

### 后续验收清单

- [ ] **无加载器**。在不提供 PortableLethe 生成物的独立样本上验证可识别版本、缺失文件、重复签名和无就绪证据四种情况。失败时面板应显示具体原因，游戏能继续运行。
- [ ] **已有加载器**。分别验证仅 BepInEx、PortableLethe 原版与模组模式、另有 WarpHost、另有 Trainer。按历史报告建议在模式页停留至少 90 秒，确认初始化前不调用 IL2CPP。测试指标为能正常进入大厅、无重复事件、外部配置不变。90 秒是测试时长，不能作为就绪判据。
- [ ] **首批显示**。用 0%、50%、100% 和无效比率验证 E01。E02 覆盖三类震动和剧情切换。E05/E06 覆盖空槽、已购、换页、关闭、首进商店和开过合成页两条路径。验证焦点、原按钮、购买确认和结果均未改变。
- [ ] **异常退出**。在等待、运行、切场景、失焦、进程重启时触发停用。核对绑定回收、过期实例清除、编辑值保留、恢复失败提示及重复操作幂等性。
- [ ] **隐私与隔离**。用人工构造的无敏感内容样例检查本地日志字段白名单。无权限、无证据或只有部分通道观测时，界面不得宣称已覆盖。测试不向真实游戏服务发送模拟数据。

以上是后续验收条件。本轮未启动游戏，也未运行这些场景。
