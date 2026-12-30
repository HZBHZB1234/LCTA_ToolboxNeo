# P2 游戏显示增强完成报告

2026-12-30 · Neo 0.6.0 · Windows x64 · [功能进度与限制](06-implementation.md#6-p2-功能进度与限制) · [架构补充](03-architecture.md#8-p2-显示功能的接入契约2026-12-30)

**02 矩阵的 12 项增强中，9 项有可用代码路径，2 项部分实现，1 项阻塞。** 另核对 05 最终清单的 7 项增强来源。已实现指功能代码已接入并有离线测试，实际游戏内可用性仍待确认。未启动游戏，未向游戏或参考目录写入，未提交 Git。未新增第三方依赖、网络请求或插件安装步骤。

## 交付范围

| 编号 | 结果 | 验证证据与缺口 |
|---|---|---|
| E01 精准胜率 | 已实现 | 合成方法表经 MemberResolver、HookRegistry 和 EventBus，0.5 返回一位小数格式，重配后订阅仍只有一份，关闭恢复原函数结果。实机命中未测 |
| E02 减震 | 已实现 | 三类 CamShake 共用强度调整。合成字段测试 0、50、100% 和外部接管。不跳过原函数，未证实游戏内随机流、动效提示不变 |
| E03 锁定 | 已实现，限定角色特写 | 默认值插值和互斥测试。待测战斗、拼点、特殊演出和镜头返回 |
| E04 比例 | 已实现，限定角色特写 | 恒等值、非有限输入和页面切换测试。未核实所有场景都经 BattleCamManager.Zoom |
| E05 合成悬停 | 已实现，详情在 Neo 展示 | 校验槽位及等级。原生提示框会改变焦点，未调用。需实测材料、已选、可合成子类及本地化说明 |
| E06 商店悬停 | 已实现，详情在 Neo 展示 | 售罄、超时逻辑测试。需实测父级组件路径、首次进入、原地刷新和购买确认 |
| E07 分组显隐 | **未实现** | 页面禁用，测试中与 E01 同时请求时单独拒绝。缺少五组渲染对象、点击区域、销毁重建和还原的对应证据，无法保证操作不变 |
| E08 Auto 解限 | 已实现 | 核对 MainUI/SettingsPanelGraphic.cs 手动和自动分支。测试索引、冲突、原值恢复计划。待测手动切换、已有垂直同步及无主循环时的恢复 |
| E09 单位查看 | 已实现，限所选详情 | 只读阵营、实例、HP/SP 与时效，点击可导出当前快照。测试过期及浏览器导出链接，未在桌面 WebView 验证文件落地 |
| E10 地图标注 | 部分实现 | 交互特效与 Renderer 双重筛选，五类点位。已测类别逻辑。缺地面掉落物、完整 NPC 子类和多相机可见性证据 |
| E11 小地图 | 部分实现 | 自适应点位图、坐标边界和退出清理测试。缺已探索格与楼层切换凭据，未展示完整地形 |
| E12 启动器主题 | 已实现 | Neo 自有配色，Playwright 验证开关与离页还原。无需游戏进程 |

| 05 增强来源 | 结果 | 未完成或限制 |
|---|---|---|
| A15 战况 | 部分实现 | 回合与本面板状态，无修改类倍率或完整进出战斗判据 |
| A16 单位卡片 | 部分实现 | 已显示所选单位护盾、速度，无多单位持续刷新 |
| A22 按单位看状态 | 部分实现 | 详情按归属清空，按名称去重，未覆盖所有状态和逐帧增减 |
| A23 词条搜索 | 已实现 | 运行时元数据只读检索，需实测重命名后可读性 |
| A26 持有物 | 部分实现 | 仅显示游戏背包实际浏览的数字条目，未读取全量物品 |
| B14 探索读数 | 部分实现 | 当前 HUD 生命与精神。未确认全量攻击定义与背包统计的只读入口；不执行增发或叠加物品来生成统计 |
| B15 图式周进度 | 已实现，手动输入 | 以参考收益向上取整，零收益不推算。仅估算，不接账号 |

矩阵中的优先级未用作筛选条件。变速、剧情跳过、计算改写、资源或权益变化等归属修改，输入反检测、出网上报改写、结果伪造等也不属于本轮仅优化显示的范围。本次没有实施这些行为，也没有提供上报覆盖结论。05 的面板导航、偏好复用 P1，外观对应 E12。未重复镜之种任务、余额、登录和资源读取。

## 改动文件

以下均为相对仓库路径。P1b 的文件本来就有未提交内容，本表只描述 P2 增量。

| 目录 | 文件与用途 |
|---|---|
| `crates/game-enhancement/src/` | `display.rs` 新增有界功能参数、回执、面板数据与校验，`lib.rs` 扩展 Options、Snapshot，保留离线 C ABI |
| `native/game-enhancement/src/` | `lib.rs` 注册模块，`bindings.rs` 增加可选 API，`events.rs` 增加显示事件，`hooks.rs` 增加浮点文本适配、回调内恢复和对齐入口更新，`members.rs` 补假 API 端到端测试，`real.rs` 整合显式应用、暂停、停止与修订检查 |
| `native/game-enhancement/src/features/` | 新增 `mod.rs` 处理订阅、失效、局部错误，`access.rs` 封装元数据和受限调用，`precise.rs` 负责 E01，`camera.rs` 负责 E02–04，`gifts.rs` 负责 E05–06，`frames.rs` 负责 E08，`inspect.rs` 负责 E09 及 A 类读数，`rpg.rs` 负责 E10–11、B14 |
| `src-tauri/src/game_enhancement/` | `mod.rs` 实机会话选择、按安装校验与演练隔离，`real.rs` 回读、独立缓存、过期处理与嵌入分支测试 |
| `frontend/` | `App.vue` 区分标题栏急停按钮。下列文件位于 `game-enhancement/`，`bridge.ts` 类型，`useGameEnhancement.ts` 会话与许可，`GameEnhancementPage.vue` 主面板，新增 `DisplayModules.vue` 与 `LocalTools.vue` |
| `tests/` | `game-enhancement.spec.ts` 增加实机桥模拟、互斥、失败回执、主题与估算 |
| `docs/game-enhancement/` | `03-architecture.md` 先行更新，`06-implementation.md` 第 6 节进度与已知限制，`10-p2-report.md` 本报告 |

## 执行命令与结果

在仓库根目录以 PowerShell 执行。使用 Get-Content、Get-ChildItem、Select-String 和只读 Python 搜索核对 00–06、09、FaustLauncher 安装副本、RPGHelper 说明和 il2csharp 的 r4_final_1229 导出树。Context7 网络查询失败，未在线核实 Unity 文档。运行时只使用现有本地依赖。

| 命令 | 结果 |
|---|---|
| `git status --short`、`git diff --check` | 前后核对已有修改，差异检查退出码 0，部分已有文件提示换行转换。未跟踪文件另查 |
| `cargo test --locked --offline --release -p neo-game-native -p neo-game-enhancement --lib` | 分阶段运行。两条相同合成函数在 release 被合并，触发 AlreadyInstalled；使样本行为不同后复测通过，最终数字见脚本 |
| `$env:CARGO_NET_OFFLINE='true'` 后运行 `./native/game-enhancement/build.ps1 -Check` | 成功。共享库 11、解析器集成 15、原生库 45，共 71 项通过。仍有未使用成员等编译警告 |
| `cargo test --locked --offline --release -p lcta-neo game_enhancement::real::tests` | 原测试在未嵌入构建错误期待文件错误，实际先返回 native_unavailable。按构建条件修正断言后 5 项通过 |
| `$env:NEO_GAME_NATIVE_DLL=(Resolve-Path 'target/x86_64-pc-windows-msvc/release/neo_game_native.dll').Path` 后运行 `cargo test --locked --offline --release -p lcta-neo --features game-enhancement-embedded game_enhancement:: -- --skip inject::` | 9 项通过。覆盖许可、主机失效、快照分离、过期、缓存、配置和急停队列，未执行跨进程装载测试 |
| `npm run build` | vue-tsc 与 Vite 生产构建通过 |
| `npm test -- tests/game-enhancement.spec.ts` | 开发模式 13 项通过，含 2 项新增测试 |
| `$env:NEO_TEST_DIST='1'` 后运行同一 Playwright 命令 | 生产构建 12 项通过，1 项开发专用预览按设计跳过 |
| `npx --no-install prettier --write` 和 `rustfmt +stable --edition 2021 --config skip_children=true`，限定改动源文件 | 已格式化。仓库指定的工具链没有 rustfmt，使用已安装 stable 格式化，编译仍使用项目工具链 |

最终原生 DLL 的 SHA-256 为 `DC38AEAC8FD23C5E1535C53ABE5FBDF31BC9089DD791A394BCDF6F8B99A338F6`。未发布或复制到游戏目录。没有运行完整单文件 EXE 冒烟、全工作区或实机测试。

## 游戏内验收前的阻塞与风险

1. 不启动游戏的约束下无法确认加载时机、真实方法和回调覆盖。需分别验证无框架、BepInEx、PortableLethe 两种模式及同类插件冲突，确认没有重复写入。入口原子更新降低半写风险，无法保证在途执行线程安全。
2. 按逐项表复测。重点核对镜头随机流、操作命中、原始战斗结果、换场、设置切换、已售商品、短暂悬停和退出恢复。当前代码不保证每种路径都完全还原。E08 依赖 FixedUpdate，线程不再运行、失联或第三方接管时应核查 restore_incomplete。DLL 停用后按 P1b 保留透传至退出。
3. 实机显示快照是临时缓存，异常退出可能留下最后一帧。状态文件含会话配置与功能回执，界面日志按当前修订展示，不提供长期逐帧历史。未验证账号、联网安全或上报一致性。
