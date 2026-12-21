# PCB 电磁场分析

选择「PCB 天线」后可直接查看预计算的四层板。点击「远场」切换方向性、增益与实现增益。拖动旋转，滚轮缩放，指向表面可读离散角度。点击「近场」切换 |E|、|H| 或 |Jₛ|，选铜层后用指针或方向键读取采样点。下方端口曲线独立于场频率，改动目标频率后需要重新运行「电磁场分析」。内置示例的末两轮网格结果超出收敛限值，工作台会标明场结果仅供诊断。


```sh
EM=target/release/emcraft
"$EM" fields examples/patch.emcraft > patch.json
"$EM" fields examples/laminated-patch.emcraft > laminated.json
# 高 Q 结构在常规时窗结束后仍有明显振荡时
"$EM" settle-fields examples/series-load.emcraft > extended.json
```

`fields` 保留普通扫频的所有数据，增加一个独立的目标频率场解。`settle-fields` 使用相同源并延长记录，最多达到常规步数的三倍。`solve` 和 `converge` 可单独检查端口，省去频域场记录与远场积分。两份相邻网格的场报告可以用 `compare` 比较端口，输出保留较细档的场。网格通过条件见[网格检查](pcb.md)，方向图的网格敏感度仍需分开检查。

## 记录与单位

- 三维交错网格每步推进 E 和 H，再完成集总支路修正。在目标频率做离散傅里叶变换。以居中的端口采样时刻为零，E 用 n + 1/2、H 用 n，采用 exp(+jωt) 约定。时间抽样步距为 1 至 8 个时步，步距选择以最高扫频频率每周期 64 点为目标。源和端口使用每个时步。估计场强时乘以抽样步距，并除以源在同一频率的复谱。
- 所有场按**板端入射 1 W** 归一化，显示正弦峰值复幅度的模。Thevenin 源的开路电压峰值为 √(8 Z₀)。板端复反射系数 Γ 给出接受功率 1 − |Γ|² W。修改同轴去嵌量只变更报告的端口读数，不能把仪器端曲线代入板端功率关系。有限宽端口使用加权合成电压，非均匀激励引起的其他模式可能影响功率。接受功率减辐射功率还包含加载、端口和数值误差，不能直接视作介质损耗。
- `fields.planes` 以铜层深度标识观察平面。X、Y 采样位置单位为 mm，数据按 Y 行、X 列排列，X 索引变化最快。E 和 H 插值到铜层上方相邻网格中心，最底面的铜层取下方相邻中心。E 单位 V/m，H 和 Jₛ 单位 A/m。表面电流为板面切向金属边两侧的磁场差 n × (H上 − H下)，再做单元平均。结果仅代表平面净面电流，不显示孔壁轴向体电流。铜边界附近会出现部分覆盖的单元。
- 热图限每轴 224 点，各层每种物理量合计最多约 21 万点。大模型会抽取单元，显示的峰值来自记录样点。积分面始终使用每个面元。不能用热图中的峰值估算单根过孔载流能力。

## 近远场变换

在包围基板和全部外部物体的六个自由空间面上采样。积分面避开吸收层，并为交错场插值留出空间。每个面元的 E、H 在同一位置求值，H 的法向插值按两侧网格宽度加权。由表面等效电流 J = n × H、磁流 M = −n × E 计算向外辐射。设 r 为单位观察方向，位置 x 的相位项为 exp(+jk r·x)。积分得到的等效源分别记为 N、L，则

```text
U(r) = k² |η₀ [N − r(r·N)] − r × L|² / (32 π² η₀)
P_rad = ∫ U dΩ
P_flux = ½ Re ∮ (E × H*) · n dS
D = 4π U / P_rad
G = 4π U / P_accepted
G_realized = 4π U / P_incident
```

`fields.theta_deg` 从 +Z 极角 0° 到 180°，`phi_deg` 从 +X 朝 +Y 旋转 0° 到 355°，步距均为 5°。三个方向图数组以极角为行、方位角为列，单位 dBi。球面积分使用每个极角环真实覆盖的立体角，包含极帽。离散峰值会受到角度分辨率的限制。辐射效率为 P_rad / P_accepted。包含失配的总效率为 P_rad / P_incident。

`flux_w` 是闭面坡印廷通量。`power_error_pct` 为 |P_rad − P_flux| / P_rad 的百分数。功率差超过 5%、通量非正、效率高于 100%、端口时窗未衰减或几何未通过时，保留原始值并标记 `reliable=false`。该标志只用于本档的内部自检。即使功率一致，端口模型和几何仍可能使频率响应偏离实测。

## 导出单端口复场

```sh
target/release/emcraft radiation examples/patch.emcraft > target/patch-radiation.json
../arraycraft/target/release/arraycraft antenna target/patch-radiation.json > target/single.json
```

`radiation` 只接受 PCB 工程，输出[器件库 radiation 模型](https://github.com/xingxingRealzyx/pcbcraft-library/blob/main/models/README.md)的 data 部分。可送入 ArrayCraft 0.4 的「天线阵列」，也可作为阵列请求中的一个模型。这是本地仿真数据，不附带器件审核记录。普通 `fields` 报告保持原有字段及大小范围。复场必须在计算时保留，无法从旧的 dBi 表还原。

当前取 PCB 顶面左下角为相位参考原点，`phase_center_mm` 为 [0,0,0]，未拟合实物相位中心。表面等效电流与磁流在投影前已包含单元内部的空间相位。在 exp(+jωt) 约定下，横向矢量乘以 −jk exp(−jkr)/(4πr)，投影到 θ 和 φ 基底。计算中 k 为 rad/mm，传播距离为 1000 mm，最终按 1 m 换算为 V/m。以板端 1 W 入射归一化，各分量为复峰值 [实部, 虚部]，俯仰为 90° 减极角，频率为目标频点换算的 Hz。重复安装同一单元时，只施加安装原点的相位平移。方法参考[表面等效与近远场变换](https://www.support.remcom.com/xfdtd/users-guide/antenna-design/near-to-far-field-transform.html)。

端口未衰减或场解的内部检查未通过时停止导出。若启用独立射频探针，另要求全频最大源残差和独立 S₁₁ 差模均不超过 0.001。使用 `fields` 可以保留被拒绝工程的诊断报告。这些检查无法证明网格收敛、实物精度或相邻单元之间的互耦。

## 验证与参考

[单元测试](../src/pcb/radiation.rs)检查各向同性积分、短电流元的正弦平方方向图与 1.5 线性方向性、等效源的前后消零及半波相消。[Metal 集成测试](../tests/fields.rs)核对场监视器不影响端口、功率换算和同轴参考面切换。[独立贴片](../tests/patch_openems/README.md)和 openEMS 对照。

场等效法参考 [Schneider, Understanding the FDTD Method 第 14 章](https://eecs.wsu.edu/~schneidj/ufdtd/ufdtd.pdf#page=359)。功率定义参见 [Ansys HFSS 接受功率](https://ansyshelp.ansys.com/public/views/secured/electronics/v251/en/subsystems/hfss/content/HFSS/AcceptedPower.htm) 和 [openEMS 矩形贴片远场示例](https://docs.openems.de/en/stable/octave/Tutorials/Simple_Patch_Antenna.html)。
