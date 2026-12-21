# 同轴馈线与单端口去嵌

同一块板在板端和仪器端的复数 S₁₁ 可能不同。EMCraft 将均匀同轴线作为连接这两个参考面的传输线网络。只改电缆或去嵌长度时，可用已有板端报告直接重算。测量数据需要同时包含反射幅值与相位，单独的回波损耗曲线无法去嵌。

## 选择参考面

在 PCB 工程中配置可选的 `coax` 对象。未配置时直接使用板端。下列对象也可单独保存成 `coax.json`，六个字段都需要填写。示例电缆长 100 mm，去嵌 40 mm 后还保留板端起算的 60 mm。

```json
{
  "length_mm": 100,
  "inner_diameter_mm": 0.5,
  "shield_inner_diameter_mm": 1.674,
  "er": 2.1,
  "loss_db_per_m": 1,
  "deembed_mm": 40
}
```

- `inner_diameter_mm` 是金属内导体的直径，须为正。`shield_inner_diameter_mm` 是屏蔽层的内径，须大于内导体直径。两者均以 mm 计。
- `er` 是同轴填充介质的相对介电常数，至少为 1。`loss_db_per_m` 是非负的单程衰减，单位 dB/m。当前按全频段常量处理。
- `length_mm` 为总长。`deembed_mm` 从仪器端向板端计量，允许 0 到总长。设为 0 时查看仪器端，设为总长时返回板端。零总长且零去嵌在数值上等同直连。

上述几何对应约 49.996 Ω 的特性阻抗，单程时延约 483.38 ps。应按实际电缆填写几何和损耗。计算允许电缆与端口失配。

## 真实仪器数据

打开「馈电与装配」中的同轴设置，选择 TEM 同轴，按实物填写参数。在「VNA 实测去嵌」中选取 .s1p 并另存。编辑器使用当前六个输入和数据文件的参考阻抗。即使没有运行 PCB 仿真也可以转换。这个操作不会将草稿应用到板上，也不会把选取的文件作为仿真曲线。要保留仿真设置，再点「应用设置」。原始文件、它的符号链接和硬链接均不能用作输出。输入上限 16 MiB。


## 命令行

`replane` 读取原有 PCB 报告和调整了馈线设置的完整工程。保持原板几何、端口、扫频和网格不变。将第二个参数换成 `-` 可从标准输入读取工程。

```sh
emcraft replane board-report.json revised.emcraft > revised-report.json
```

`deembed` 读取仪器端 Touchstone v1 单端口 S 参数，按 `deembed_mm` 向板端移动参考面。第一个参数可传含 `coax` 的工程文件或上述独立对象。第二个参数接收文件名或标准输入。输出文件与输入分开保存，避免覆盖原始测量数据。

```sh
emcraft deembed coax.json measured.s1p > shifted.s1p
emcraft deembed revised.emcraft - < measured.s1p > shifted-from-project.s1p
```

数据文件采用[IBIS Touchstone 规范第 6–8、14–15 页的 v1 规则](https://ibis.org/touchstone_ver2.1/touchstone_ver2_1.pdf#page=6)。下面是一个 75 Ω 文件片段，演示大小写、科学计数法和行尾注释。

```text
! Instrument plane
# GHz S RI R 75
1.000   2.5e-1  -0.50
1.025   0.18    -0.32  ! second sample
```

首个非空非注释行须以 `#` 开头。首条选项行生效，空选项行默认 GHz、S、MA、50 Ω。支持 Hz、kHz、MHz、GHz 及 RI、MA、DB。RI 的两个分量为实部和虚部。MA 和 DB 的第二分量为角度，单位为度，第一分量分别为线性幅值和 $20\log_{10}|S_{11}|$。每行仅含一个频率和一对分量，频率非负并严格递增。缺列、多端口、非有限数值、v2 关键字或非 S 参数会报错。

输出统一写成 MHz 和 RI，保持频点、注释及**输入文件的参考阻抗**。不会重采样或平移频率。逆向去嵌会放大测量噪声，输出的反射幅度有可能超过 1。程序保留这些数值，便于排查标定、参数或有源负载。遇到数值奇点或无法可靠逆转的强衰减时会明确报错。

## 计算方法

设屏蔽层内径为 $D$、内导体直径为 $d$。取非磁性、单一介质及实数特性阻抗，使用[同轴线 TEM 公式](https://eng.libretexts.org/Bookshelves/Electrical_Engineering/Electro-Optics/Book%3A_Electromagnetics_I_%28Ellingson%29/03%3A_Transmission_Lines/3.10%3A__Coaxial_Line)与 [CODATA 常数](https://physics.nist.gov/cuu/pdf/JPCRD2022CODATA.pdf#page=45)。长度 $l$ 以米计，频率 $f$ 以 Hz 计。

$$
Z_c=\frac{376.730313412\,\Omega}{2\pi\sqrt{\varepsilon_r}}\ln(D/d),
\qquad \tau_l=\frac{l\sqrt{\varepsilon_r}}{299792458\,\mathrm{m/s}}.
$$

在实参考阻抗 $R$ 下记 $q=(Z_c-R)/(Z_c+R)$。先将反射系数归一到线阻抗，再施加[有损传输线的往返传播因子](https://eng.libretexts.org/Bookshelves/Electrical_Engineering/Electronics/Microwave_and_RF_Design_II_-_Transmission_Lines_%28Steer%29/02%3A_Transmission_Lines/2.05%3A_The_Lossy_Terminated_Line)，最后恢复到参考阻抗 $R$。令 $A_l$ 为该段电缆的单程损耗，单位 dB。

$$
u=\frac{\Gamma-q}{1-q\Gamma},
\qquad P_l=10^{-A_l/10}e^{-j4\pi f\tau_l},
\qquad \Gamma_{\mathrm{out}}=\frac{q+P_l u}{1+qP_l u}.
$$

- `Coax::embed` 使用电缆全长，从板端推到仪器端。
- `Coax::deembed` 对指定去嵌段取逆。实现通过复数分子、分母成对传播，反向只将分母乘以 $P_l$，避免先求开路负载阻抗或直接计算指数增益。
- `Coax::residual` 从已知板端沿剩余长度正向传播。全长去嵌直接返回原板端结果，避免先衰减再反演的精度损失。

匹配且无损的馈线只改变相位。失配时不同参考面上的幅频曲线也可能变化。这个模型不包含屏蔽层外壁共模电流、连接器寄生、焊接过渡、邻近天线的线缆散射或多模传播。去嵌无法消除这些效应。

## 验证

在仓库根目录执行 `cargo test --offline --test coax`。测试用独立的电压电流 ABCD 矩阵比较多种参考阻抗、开路、短路、复负载和部分去嵌。另核对已知四分之一波长变换、匹配线的双程损耗、Touchstone 格式转换和无效输入。详见[测试代码](../tests/coax.rs)。


## 结果与复用

`solve` 和 `replane` 把选定参考面的复数反射、阻抗、驻波比、最低点和 Touchstone 写在顶层。启用同轴后，`feed_planes` 另存板端与仪器端的独立扫频和目标点。目标点即使位于两个频率样点之间也有独立解。软件不会从 dB 幅度合成相位。

`replane` 只允许变更工程名和同轴设置，始终从板端复数数据计算。有相邻网格时同步变换两组频谱，重新判断差异，保留原有时间衰减记录。报告中的 `version` 和 `elapsed_s` 描述原始场解，`postprocess_version` 描述此次端面换算。任何几何、贴片、端口、材料或采样更改均需重新求解。应用缓存仅在当前会话有效，还可使用内置示例的原板解。
