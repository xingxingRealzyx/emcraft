# 对称偶极子与 NEC2 的数值交叉验证

在 EMCraft 根目录运行 `cargo test --locked --test nec_reference -- --nocapture`。测试读取[示例工程](../../examples/dipole.emcraft)，调用公开的 `Project::solve`，逐点比对两份 CSV。常规测试可以离线运行，无须安装 NEC2 或 Python。

## 对照条件

两种求解器都计算沿 Z 轴放置的自由空间理想导体圆线。线长 58.4 mm、半径 0.25 mm，中心施加 1 V 激励，端口参考阻抗为 50 Ω。NEC2 使用扩展细线核和 39 段等分线，在第 20 段中心馈电。EMCraft 0.1.0 在此尺寸下采用 38 段，馈点位于中间节点。不同离散方式及细线核会影响输入阻抗，特别是电抗。

- [频率扫描](reference_39.nec)从 2200 到 2700 MHz，每 5 MHz 采一个点。[扫频表](reference_39.csv)保留 NEC2 打印的阻抗和正侧方向增益。按 `20 log10 |(Z − 50 Ω) / (Z + 50 Ω)|` 计算 S11，保留五位小数。
- [方向图](angle_39.nec)固定 2450 MHz、方位角 φ = 0°，极角 θ 从 +Z 朝 −Z 每次增加 1°。[方向图表](angle_39.csv)保留 NEC2 的总功率增益。理想无耗模型下，该值可与 EMCraft 的方向性对比，不含端口失配损耗。测试按 `D峰值(dBi) + 10 log10(归一化功率)` 复原每个方向。NEC2 对轴向零点打印 −999.99，测试在两端直接检查归一化功率。

## 回归结果

2450 MHz 时，NEC2 的输入阻抗为 76.333 + j13.030 Ω，EMCraft 为 75.451 + j8.991 Ω。对应的 S11 分别为 −12.715 和 −13.367 dB，峰值方向性分别为 2.15 和 2.146 dBi。

| 对比项 | 采样点数 | 最大绝对差 | 最大差位置 | 回归上限 |
|---|---:|---:|---:|---:|
| 输入电阻 | 101 | 1.877029 Ω | 2700 MHz | 2 Ω |
| 输入电抗 | 101 | 4.434161 Ω | 2640 MHz | 5 Ω |
| S11 幅度的分贝值 | 101 | 0.730377 dB | 2335 MHz | 0.8 dB |
| 峰值方向性 | 101 | 0.008189 dBi | 2680 MHz | 0.01 dBi |
| 方向图，θ 从 1° 至 179° | 179 | 0.022446 dBi | 6°、174° | 0.03 dBi |
| 轴向归一化功率 | 2 | 0 | 0°、180° | 10⁻¹² |

上限按此算例的数值差异留出小幅余量，用于发现软件回归。NEC2 仅打印两位小数的增益，表中保留更多位数便于排查。以上均为两个求解器的数值比较，未经样品实测，不能推断其他尺寸、材料、环境或频段的精度。

## 重新生成对照数据

使用 Neoklis Kyriazis 维护的 NEC2 C 语言移植版 nec2c 1.3.1。下列命令在 EMCraft 根目录运行，从 [Debian 源码存档](https://deb.debian.org/debian/pool/main/n/nec2c/) 下载原始上游包，按 [Debian 源包清单](https://deb.debian.org/debian/pool/main/n/nec2c/nec2c_1.3.1-3.dsc) 校验 SHA-256。编译、原始输出和重建的 CSV 均保留在临时目录。

```sh
(
  set -eu
  work=$(mktemp -d)
  echo "$work"
  archive=nec2c_1.3.1.orig.tar.bz2
  curl -fsSL "https://deb.debian.org/debian/pool/main/n/nec2c/$archive" -o "$work/$archive"
  (
    cd "$work"
    echo "271bd2ea6037f896912139a66e3abb75981c72315bab5221fcf384a1736d0337  $archive" | shasum -a 256 -c -
    tar -xjf "$archive"
    cd nec2c-1.3.1
    ./configure
    make -j4
  )
  cd tests/reference
  cp reference_39.nec angle_39.nec "$work"
  (
    cd "$work"
    for deck in reference_39 angle_39; do
      ./nec2c-1.3.1/nec2c -i "$deck.nec" -o "$deck.out"
    done
  )
  python3 extract.py "$work/reference_39.out" > "$work/reference_39.csv"
  python3 extract.py --angle "$work/angle_39.out" > "$work/angle_39.csv"
  diff -u reference_39.csv "$work/reference_39.csv"
  diff -u angle_39.csv "$work/angle_39.csv"
)
```

在 macOS arm64 上用上述版本复算，两份 CSV 均逐字节一致。其他平台遇到差异时，可先检查原始输出的舍入、输入文件与程序版本。
