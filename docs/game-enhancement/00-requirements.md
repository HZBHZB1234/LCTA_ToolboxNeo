# 游戏增强 — 需求汇总

> 本文由派发者根据用户原话整理，供各阶段执行者阅读。用户原话中与实现无关的沟通性内容不再重复。

## 1. 总体目标

在 LCTA_ToolboxNeo 中新增一个「游戏增强」页面，通过向《Limbus Company》游戏进程注入原生代码，实现一批游戏增强效果。页面内容分为「增强」「修改」「安全」三块：

- **增强**：仅仅优化游戏效果，不改变游戏实际行为。
- **修改**：会对游戏的实际行为进行修改，具有一定风险。
- **安全**：可以增强使用这个面板本身的安全性。

面板中的控件应相对统一，且不需要复杂配置，但也不能单纯列表式排布导致视觉疲劳。页面布局与控件形态由实现者自行设计。

## 2. 技术约束

- 所有注入逻辑都应基于 `il2cpp_*` 函数的 native hook，需要有统一的入口。
- 需要基于事件。
- 需要兼容 PortableLethe：默认环境里没有 PortableLethe，实现不得依赖它；若环境里存在 PortableLethe，需要能与之共存。
- 没有 PortableLethe 时，需要一个自行实现的运行时函数地址解析层，参考 FaustLauncher 的实现（`E:\desktop\work\Mutip\FaustLauncher`、`D:\Video\FaustLauncher\addons`）。用户点名参考 FL 自行实现这部分兼容性定位，不依赖 PortableLethe 生成的文件。

## 3. 参考资料

- `D:\Video\FaustLauncher\addons` 下的增强类插件；启动器源码在 `E:\desktop\work\Mutip\FaustLauncher`。
- `E:\desktop\work\LCTA-Limbus-company-transfer-auto` 的变速功能；其 git 历史里的输入反检测功能（需大幅优化，不能直接照搬）。
- `E:\desktop\work\LimbusDecompile\LimbusTrainer_v4.6_UI解锁_2026` 及其分析（`E:\desktop\work\LimbusDecompile\_trainer_work`）：复刻其绝大部分需要的功能。
- `E:\desktop\work\LimbusDecompile` 中的部分模组用于出网净化；伪造逻辑参考 `E:\desktop\work\LimbusDecompile\SeedOfMirror-server`。
- `E:\desktop\work\LimbusDecompile\il2csharp` 下的导出文件（游戏类型/方法/字段导出树）是重要参考，鼓励去读；`auto_offset_pipeline` 下的 dump 与分析文档同样有价值。

## 4. 功能来源

1. `D:\Video\FaustLauncher\addons` 下的增强类插件。
2. `E:\desktop\work\LCTA-Limbus-company-transfer-auto` 中的变速功能。
3. `LimbusTrainer_v4.6` 中绝大部分需要的功能（只复刻功能行为；鉴权/授权体系不纳入）。
4. 出网净化（参考 `LimbusDecompile` 中的部分模组）；输入反检测（参考 LCTA git 历史里的旧实现，但需要大幅优化，不能直接上）；部分伪造逻辑参考 `SeedOfMirror-server`。
5. 自实现功能，包含两个来源：
   - 参考 `E:\desktop\work\LimbusDecompile` 目录里尚未实现的那个「控制面板模组」。
   - 在 B站搜索「巴士的终点站」，下载其视频并分析，实现其中的所有功能，但与「镜之种」（SeedOfMirror / Neo 的镜之种功能）重叠的部分除外。
6. 自行添加一些有用的功能。

## 5. 最终复核要求

在收尾阶段增加一次最终复核：确保「安全」里的出网净化能够完整覆盖「修改」类功能造成的异常（即修改功能运行时在游戏侧产生的、可能随出网请求上报的数据异常，都要被出网净化覆盖；列出核对表：每个修改功能 → 其可能影响的上报字段 → 对应净化项 → 是否覆盖）。

## 6. 环境与验证边界

- 仓库：`E:\desktop\work\LCTA_ToolboxNeo`（Tauri 2 + Vue 3 + Rust，当前 0.6.0）。git 工作区已有未提交改动，不要回退或覆盖与本任务无关的改动；不要提交 git。
- 游戏：`C:\Program Files (x86)\Steam\steamapps\common\Limbus Company`（Unity 6 IL2CPP；`GameAssembly.dll` 的导出名已被改写）。默认环境没有 PortableLethe，不要依赖它。
- 本阶段不启动游戏；以离线测试、静态分析与模拟验证为主，需要游戏内验证的项列入验收清单。
- 不修改游戏安装目录与参考目录；参考目录只读。
- 输出语言：中文；遵循仓库现有代码风格与构建脚本。
