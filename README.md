# EMCraft

[English](README.en.md) · [安装与校验](INSTALL.md) · [GitHub Releases](https://github.com/xingxingRealzyx/emcraft-public/releases) · [贡献指南](CONTRIBUTING.md)

[GPL-3.0-only](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md) · [官网](https://pcbcraft.ai/) · [PCBCraft](https://github.com/xingxingRealzyx/pcbcraft-public) · [CircuitCraft](https://github.com/xingxingRealzyx/circuitcraft) · [ArrayCraft](https://github.com/xingxingRealzyx/arraycraft)

EMCraft 是独立的天线仿真应用。macOS 工作台与命令行共用本地求解器，可以离线使用。所有文件保存在用户选定的位置。首次启动自动计算 [2.45 GHz 对称偶极子示例](examples/dipole.emcraft)。

## 从源码计算偶极子

使用 Git、Rust 1.88 或更高版本和平台编译工具，macOS 需 Xcode 命令行工具。本仓库的 `main` 是公开开发主线。首次构建会下载依赖，下面的示例无需访问私有器件库。Apple 芯片 Mac 可按[安装指南](INSTALL.md)使用公开预览包。

```sh
git clone https://github.com/xingxingRealzyx/emcraft-public.git
cd emcraft-public
cargo build --release --locked
target/release/emcraft solve examples/dipole.emcraft > target/sweep.json
target/release/emcraft s1p examples/dipole.emcraft > target/dipole.s1p
```

打开 `target/sweep.json`，`target.s11_db` 在 2,450 MHz 处约为 **−13.37 dB**。101 个频率采样中的最低点在 2,400 MHz，约为 −15.15 dB。此例使用 CPU 求解，PCB 时域场解另需 Metal。

![EMCraft 桌面工作台](docs/desktop.png)

点击工具栏导出按钮左侧的调节图标，或按 `⌘,` 打开[外观与语言](docs/ui-ux/Native-Appearance.figcraft)。浅色、深色、跟随系统和简体中文、English 均可即时切换。偏好按应用保存在本机，不写入工程，也不会触发重新计算。

## 当前进展与后续计划

**0.7.0 · 公开预览**。可在 macOS 上用 Metal 对单端口多层 PCB 进行全波仿真，比较反射、阻抗、近场和三维远场，供天线设计与布局筛选使用。自动长度调谐目前仅适用于对称偶极子。

**实物预测精度尚未通过专业级验收。** [数值验证报告](tests/professional/README.md)记录了六种由本项目建立的 PCB 模型和一组偶极子算例。其中五个 PCB 算例可与 openEMS 独立仿真对照，偶极子使用 NEC2 对照。没有同条件实测数据时，请将这些结果用于数值回归和方案筛选。

## 公开版的数据范围

公开源码包含求解器、工作台、自建示例和数值回归数据。未纳入第三方参考板制造文件、按其重建的工程、数字化实测曲线、相关的仿真和对照报告，也未纳入展示这些内容的设计稿或截图。自建结构的独立数值结果由本项目运行上述工具产生，参见[对照条件和重算方法](tests/professional/README.md#复核)。用户可以在本地导入有权使用的 S1P、S2P 或参考 JSON 文件。

## 接下来

- **P2 建立实测基准。** 复核公共库的射频无源参数和有效频段，确保基准板与仿真采用相同装配、叠层和参考面，保存 VNA 原始数据、去嵌结果与辐射测量条件。
- **P3 改进求解与联动。** 已可[回放网格并按铜区断裂、缺失、共享节点和窄缝优先加密](docs/topology.md)，向 ArrayCraft [导出单端口复远场](docs/fields.md)。后续需复核整板三维网络，跟踪跨网格的多谐振模态，开发多端口求解、嵌入方向图和全波互耦验证。
- **P4 验证分发流程。** 先验证 macOS 签名安装与升级，其他平台的 PCB 场解还需解决 Metal 后端依赖。

分阶段计划沿用[精度改进清单](TODO.md)的验收标准。候选筛选和专业实测验证可以并行推进。

## PCB 全波仿真

点击左上「PCB 天线」打开[四层屏蔽环贴片](examples/guarded-patch.emcraft)和[预计算报告](examples/guarded-patch-report.json)。贴片基板为 16 × 16 × 1 mm，两道内层屏蔽环以四个过孔接到底层地，端口宽 0.8 mm。6–10 GHz 共 81 点，目标频率为 8 GHz。三轮自适应求解的端口响应已衰减，但相邻网格最大复反射差约为 0.119，超过 0.02 的限值。该示例供排查收敛和查看近远场使用，没有配套实测曲线。

![四层屏蔽环贴片及网格收敛提示](docs/guarded-patch.png)

可以逐层查看铜图、切换点源或有限宽端口，设置材料、扫频、金属和介质环境体。点击「网格诊断」可查看步距、加密轮次和窄缝处理情况。点击「检查网格收敛」会依次运行两档，分别给出端口时域衰减和空间网格差异。也可以从[三层贴片与介质盖板](examples/loaded-patch.emcraft)或[基础矩形贴片](examples/patch.emcraft)开始。

在「精度分析」中配置共形轮廓、耦合端口、自动加密、工作频段与迭代次数。程序会保留各轮记录，逐项列出七个指标。支持 S2P 夹具去嵌、板端 S1P 和含方向图的 JSON 对照。应用内不需要安装 openEMS、NEC 或 Python。缺少同条件实测时，结果仅供评估。

[精度分析与数据格式](docs/precision.md) · [共形离散](docs/conformal.md) · [射频端口与 S2P](docs/rf.md) · [七个算例与精度判定](tests/professional/README.md) · [精度改进清单](TODO.md)

选择「电磁场分析」会同时计算 S₁₁ 和指定目标频点的场。内置案例已附带场解，可以直接切换到「远场」旋转三维方向图，或切换到「近场」逐层查看电场、磁场与表面电流。图上的频率固定在求解目标，拖动扫频游标只改变端口读数。要录入多层介质、铜箔和两面阻焊，请打开「叠层与环境」中的「材料与阻焊」。

[电磁场分析与单位](docs/fields.md) · [叠层及制造参数](docs/fabrication.md) · [三段介质层示例](examples/laminated-patch.emcraft)

[PCB 建模与命令行](docs/pcb.md) · [制造文件转换](tools/gerber/README.md) · [局部加密与亚网格窄缝](docs/adaptive.md)

### 馈电与装配

在「同轴馈线」里设置几何、介质、损耗和去嵌长度，切换到「端面对比」查看相位及反射。VNA 的单端口 Touchstone 文件可直接去嵌后另存。仅改同轴设置时可复用板端场解。打开「贴片」放置串联 RLC 或 0 Ω 跳线，应用后重新计算。内置示例采用板端直连工况，可比较最后两轮的板端曲线。

[同轴和实测去嵌](docs/coax.md) · [器件建模](docs/components.md) · [小型示例](examples/series-load.emcraft)

## 对称偶极子快速使用

从源码构建后可打开 `dist/EMCraft.app`。本地构建使用当前 Mac 架构与临时签名，尚未公证。工程后缀为 `.emcraft`，内容为 UTF-8 JSON。文件只保存模型和工况，打开后重新计算。

1. 在左侧填写总长、半径、参考阻抗、扫频和目标频率。点击顶部名称可改名。按 ⌘R 求解。
2. 在 S₁₁ 图上单击、拖动或用左右方向键选择频点。右侧读数和上方方向图同步刷新。橙色虚线为 −10 dB 参考线。悬停底部频点数可查看采样最低值与目标频点的粗细网格差。
3. 拖动方向图旋转，用滚轮缩放，双击或按 Home 复位。半径表示归一化场幅，颜色表示相对功率的 dB 值，低于 −20 dB 的位置共用色标下限。
4. 点击「自动调谐」用总长调整目标频点的输入电抗。可用状态栏的「撤销调谐」恢复上一次尺寸。保存工程用 ⌘S。导出单端口 Touchstone 文件用 ⌘E。修改参数会使先前结果失效。

## 当前范围

0.7.0 的 PCB 模型由 Metal 三维时域有限差分求解，支持有限矩形分层基板、理想导体和等效有损铜箔、正反面均匀阻焊、开窗、圆柱过孔、短接柱、单端口、均匀 TEM 同轴、串联 RLC 支路、0 Ω 跳线和外部金属或介质长方体，输出频域反射、阻抗、目标频率的近场图、辐射效率与三维远场。长度调谐适用于偶极子模型。GUI 不直接读取其他 CAD 工程，无需外部电磁求解器。PCB 结果尚不适合实物匹配验收。

以下限制适用于自由空间理想导体对称偶极子。两臂沿 Z 轴排列，中心馈电，圆截面。

目标频率和扫频范围均以 MHz 为单位。扫描起止频率在 1 至 100000 MHz 内，3 至 501 个等距点。总长与半径以 mm 为单位，两者之比须在 96 至 100000 之间。全频段总长限定为 0.1 至 0.8 倍波长。参考阻抗为 1 至 1000 Ω 的实数。超出模型适用范围时，求解器返回错误，不会自动改写输入。

## 构建与命令行

Rust 1.88 或更新版本可编译命令行。PCB 时域求解目前需要带 Metal 的 Mac。macOS 应用还使用 Xcode 命令行工具、系统 AppKit 与 WebKit，部署目标为 macOS 13 及以上版本。首次编译需要获取 Cargo.lock 中锁定的依赖。依赖已缓存时，可设置 `export CARGO_NET_OFFLINE=true` 完成离线编译和测试。

```sh
cargo build --release --locked
app/build.sh
open dist/EMCraft.app
```

```sh
EM=./target/release/emcraft
"$EM" adaptive examples/guarded-patch.emcraft > guarded-patch-report.json
"$EM" fields examples/laminated-patch.emcraft > patch-fields.json
"$EM" radiation examples/patch.emcraft > patch-radiation.json
"$EM" adaptive examples/patch.emcraft > adaptive.json
"$EM" assess adaptive.json tests/professional/references/patch.json
"$EM" example > demo.emcraft
"$EM" solve demo.emcraft > sweep.json
"$EM" s1p demo.emcraft > sweep.s1p
"$EM" tune demo.emcraft > tune.json
python3 -c 'import json,sys; json.dump(json.load(sys.stdin)["project"],sys.stdout,ensure_ascii=False,indent=2)' < tune.json > tuned.emcraft
"$EM" solve - < tuned.emcraft > tuned.json
```

`solve` 与 `tune` 只写标准输出，失败时诊断写到标准错误并返回非零状态。报告中的 `project` 可原样另存为新工程。偶极子每个采样点提供复阻抗、复反射系数、S₁₁ 幅度的 dB 值、驻波比、峰值方向性、考虑失配的峰值实现增益、功率平衡误差和 181 个极角的归一化功率。目标频点单独求解，若它不在等距序列上，界面会增加可选标记，单端口导出仍保留原定采样点数。导出采用 MHz、复数实部和虚部及工程的实参考阻抗，参见 [IBIS Touchstone 规范](https://ibis.org/touchstone_ver2.0/touchstone_ver2_0.pdf)。

## 验证

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
tests/macos.sh
```

已安装 Playwright 和 Chromium 时，运行 `node tests/appearance.cjs` 验证中英文切换、系统外观、工程状态与紧凑窗口。

运行 `tests/professional/reproduce.sh` 可以逐轮复核当前报告。

`tests/macos.sh` 在有图形登录会话的 Mac 上重建应用，通过临时宿主运行 WebKit 和内置 CLI，检查数值、绘图、选点、调谐、撤销、参数失效、PCB 结果、进度和停止。环境变量 `EMCRAFT_SCREENSHOT`、`EMCRAFT_PCB_SCREENSHOT`、`EMCRAFT_STACK_SCREENSHOT`、`EMCRAFT_MESH_SCREENSHOT` 和 `EMCRAFT_DIAGNOSTICS_SCREENSHOT` 分别指定偶极子、PCB 频点、叠层环境、网格对比和网格诊断截图的输出路径。使用 `EMCRAFT_FAR_SCREENSHOT`、`EMCRAFT_SURFACE_SCREENSHOT`、`EMCRAFT_MATERIALS_SCREENSHOT` 保存 PCB 三维远场、表面电流及材料编辑器实机画面。

[数值方法与限制](docs/numerics.md) · [NEC2 独立对照与复现](tests/reference/README.md) · [可编辑 FigCraft 源稿](docs/design/EMCraft.figcraft) · [设计预览](docs/design/EMCraft.png)

设计预览中的读数为示意。上方桌面截图取自实际算例。偶极子按 NEC2 做数值回归。

## 许可证

Copyright © 2026 EMCraft contributors

本项目自研代码采用 [GNU General Public License 第 3 版](LICENSE)，仅限此版本（SPDX `GPL-3.0-only`）。软件按现状提供，不附带任何担保。第三方依赖和素材保留各自的许可与署名，详见[第三方声明](THIRD_PARTY_NOTICES.md)。单独获取的器件库、厂商模型和外部数据集不在本项目的授权范围内。
