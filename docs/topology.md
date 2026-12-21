# 追查铜区离散风险

运行 `emcraft mesh examples/guarded-patch.emcraft` 检查基础网格。使用 `replay-mesh` 复核自适应求解的任意一轮。两个命令都只使用 CPU，无需重新扫频。以下命令读取内置屏蔽环贴片算例的末轮结果。

```sh
target/debug/emcraft replay-mesh examples/guarded-patch-report.json > patch-mesh.json
```

复核读取单个报告的 `project` 和 `grid`，自适应报告还需提供 `adaptive.extra_mm` 的三组累计坐标。程序重新构建网格并检查三轴节点数，忽略旧报告中的验收结论。尺寸一致本身无法说明各轴位置或材料相同，复现实验须保存原工程、报告和求解器版本。

## 如何定位

网格和 PCB 求解报告均增加顶层 `topology`。原始计数和验收仍由 `geometry` 提供。平面坐标和层深用 mm 表示，所有数组下标从 0 起算。

- `layers[].layer` 对应工程 `layers` 数组，`polygon` 指向该层的 `polygons`。只列出存在缺失、断裂或共享节点的层。
- `missing` 给出未保留电场边的多边形和原图包围盒 `source_bounds_mm`，两点为左下、右上。`split` 列出原图包围盒及离散后各片段的首个实际节点、范围和节点数。比较 `component_count` 与 `components` 长度可查出截断的片段。
- `shared` 给出原先 `shared_nodes` 计入的铜区对、首个共用节点、共用范围和节点数。三块以上铜相交时只记录首个占用者与后续各片的配对。原图允许实际接触，须继续核实连接意图。
- `unresolved` 来自同深度铜区并集，排除了过孔、短接柱及已重开槽口。每组标有截线方向 `axis`、层深、两侧边界 `walls`、首末截线端点、宽度范围和截线数。多边形的 `ring=0` 表示外轮廓，正数表示 `holes[ring-1]`，`edge` 是该轮廓边的起点下标。矩形用 `top_mm` 或 `bottom_mm` 及 `rect` 对应下标识别，从左下角逆时针编号。重叠边取有效横墙最长者，再按来源顺序打破平局。
- `reasons` 对每条截线只记第一项原因。`short_or_sloped_wall` 表示有效横墙过短或过斜，`conductor_at_risk` 表示开槽会擦除相邻金属，`adjacent_slot` 表示与前一条开槽相邻。
- 相同方向、相同两侧边且相邻端点相隔不超过较大网格节距 1.5 倍的连续截线合为一段。为方便追查圆弧折线，再将同深度、两侧边分别相同或相邻、两端对应距离均不超过较大网格节距 1.5 倍的邻近段归入同一 `region`，允许换向。相同方向、相同两侧边的中断段不会直接合并。邻域仅用来浏览，不代表独立短路数。
- 全板最多保留 512 段，`omitted_scanlines` 记录未显示的截线数。每层最多保留 512 个共享对，缺失与断裂片段共用 512 项预算。另见 `omitted_pairs` 和 `omitted_polygons`。计数及验收不受截断影响。
