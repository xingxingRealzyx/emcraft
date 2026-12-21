# 从制造文件生成 EMCraft 导体几何或 PCB 工程

[convert.py](convert.py) 将矩形板的各层正片 Gerber 和可选的 Excellon 通钻文件转换为毫米坐标的 `layers`、`vias_mm`。层名、深度、板框、坐标配准和钻孔属性均由清单指定。提供现有 PCB 工程模板后，脚本可沿用模板的仿真设置并生成完整的 `.emcraft` 文件。转换过程不读取实测值。

## 运行

在仓库根目录执行。已在 Python 3.12 上验证。依赖只供离线几何转换与核验使用。

```sh
work=$(mktemp -d)
python3.12 -m venv "$work/venv"
py="$work/venv/bin/python"
"$py" -m pip install -r tools/gerber/requirements.txt
"$py" -m unittest discover -s tools/gerber -v
"$py" tools/gerber/convert.py manifest.json manufacturing.zip "$work/geom.json"
```

第二个参数也接受解压后的目录。每个 `file` 都是相对目录或 ZIP 根目录的路径。默认输出只含导体几何，无法直接求解。

## 从模板生成完整工程

用 `--project` 指定已有的 `emcraft/1` 格式 `pcb_fdtd` 工程。选用新的输出路径。脚本拒绝覆盖清单、模板、ZIP 和清单引用的输入文件，包括它们的符号链接和硬链接。其他同名输出会被替换。

```sh
"$py" tools/gerber/convert.py manifest.json manufacturing.zip "$work/board.emcraft" --project template.emcraft
target/release/emcraft validate "$work/board.emcraft" > /dev/null
```

板宽和板高必须与清单 `size_mm` 一致，板厚必须等于最后一层深度。参考深度必须对应顶面以下的一个铜层。脚本保留模板中的工程名称、基板材料、端口、扫频、网格和环境，清空 `top_mm`、`bottom_mm`、`shorts_mm`，用新导体整体替换 `layers` 和 `vias_mm`。它不会迁移馈点或推断新材料。转换前请核对端口及环境坐标，转换后用 [EMCraft 命令行](../../docs/pcb.md) 的 `validate` 验证端口与铜面的接触以及工程约束。

## 清单

下面是手写双层测试板的清单。

```json
{
  "origin_mm": [10, 15],
  "size_mm": [10, 6],
  "tolerance_mm": 0.005,
  "layers": [
    {"name": "front", "file": "top.gbr", "depth_mm": 0},
    {"name": "back", "file": "back.gbr", "depth_mm": 1.52}
  ],
  "drills": [{
    "file": "board.drl",
    "unit": "mm",
    "format": [3, 3],
    "suppressed": "leading",
    "origin_mm": [1, 0],
    "tools": {
      "1": {"diameter_mm": 0.6, "plated": true},
      "2": {"diameter_mm": 1.0, "plated": false}
    }
  }]
}
```

- 所有图层共用正视坐标系，X 向右，Y 向上。板框左下角在原始图中的毫米位置为 `origin_mm`。每个钻孔文件有自己的原点。脚本不自动镜像底层、旋转或猜测偏移。
- `layers` 自顶面起按深度严格递增。用实际铜层厚度方向的位置。首层为零，最后一层是通孔的终点。
- `drills` 可省略。每份文件的 `unit` 取 `mm` 或 `inch`。`format` 为整数位数和小数位数，显式小数点优先。`suppressed` 指省掉的零，`leading` 对应 Excellon 的 TZ，`trailing` 对应 LZ。刀具键去掉前导零。钻头直径一律填毫米，镀孔属性按制造资料填写。
- `tolerance_mm` 是几何离散化目标。圆弧和圆缓冲各分配四分之一，保拓扑简化分配一半。坐标量化到 0.00001 mm。请独立核对最窄的短接、缝隙和环宽，随后在求解器中检查网格收敛。
- 旧式每行一条指令的文件可设 `"legacy_modal": true`，允许在明确的 D01 操作之后跨插补模式省略 D01。默认关闭。

## 输出与边界

每个铜面保存外环 `outer` 和内环数组 `holes`。环用 `[x, y]` 顶点序列表示，末端隐式闭合。所有钻孔均从铜面扣除，只有镀通孔会增加 `vias_mm` 记录，依次为 X、Y、直径、起始深度和结束深度。

转换使用 Gerbonara 解析 RS-274X，按曝光顺序用 Shapely 对铜区并集、挖空和裁剪。支持圆形实心笔画的直线和圆弧、区域、常用焊盘及可化为上述图元的宏。闪射孔径本身的透明区保留此前的铜。负曝光操作 LPC 会移除覆盖的铜。整幅负片 IPNEG、非圆笔画、未知 Gerber 指令和有歧义的旧式绘制会报错。钻孔只支持绝对坐标、圆形通钻和单轴坐标继承。暂不处理盲埋孔、槽孔、重复钻指令、铣边或异形板框。转换器不会根据制造文件建立钻孔内空气、阻焊、器件或测试夹具。
