# EMCraft

[简体中文](README.md) · [Install](INSTALL.md) · [Contribute](CONTRIBUTING.md) · [Website](https://pcbcraft.ai/en/) · [Releases](https://github.com/xingxingRealzyx/emcraft-public/releases)

EMCraft is a local antenna design tool. A thin-wire method of moments models a center-fed dipole in free space. A separate 3D finite-difference time-domain (FDTD) solver handles single-port PCB structures on a Mac with Metal. The macOS workbench and CLI use the same Rust engine.

![Dipole sweep and radiation pattern in the macOS workbench](docs/desktop.png)

## Run a dipole sweep

See the [installation guide](INSTALL.md) for the Apple silicon preview. To build from source, use Git, Cargo and Rust 1.88 or newer. On macOS, also install the Xcode command-line tools. The first build downloads locked dependencies. This example uses the CPU and requires no external solver or private model library.

```sh
git clone https://github.com/xingxingRealzyx/emcraft-public.git
cd emcraft-public
cargo build --release --locked
target/release/emcraft solve examples/dipole.emcraft > target/sweep.json
target/release/emcraft s1p examples/dipole.emcraft > target/dipole.s1p
```

The [58.4 mm dipole](examples/dipole.emcraft) is sampled at 101 frequencies from 2.2 to 2.7 GHz with a 50 Ω reference. In `sweep.json`, `samples[min_s11_index]` is the lowest sampled reflection, about **−15.15 dB at 2,400 MHz**. The design target is evaluated separately in `target`, about −13.37 dB at 2,450 MHz. The Touchstone file contains the complex reflection coefficient in real/imaginary format.

## Open the workbench

On macOS 13 or newer, run these commands from the source root.

```sh
app/build.sh
open dist/EMCraft.app
```

The workbench opens the dipole example. Press **⌘R** after editing the dimensions. Select a point on the sweep to update the impedance and radiation plots. **⌘E** exports an S1P file. Automatic length tuning applies to the dipole model only. Projects use the `.emcraft` suffix and store model inputs in UTF-8 JSON.

## Check a PCB solution

The PCB example loads a [four-layer guarded patch](examples/guarded-patch.emcraft) and its [precomputed report](examples/guarded-patch-report.json). The time-domain signal has decayed, yet the largest change in complex reflection between meshes is about **0.119**, above the configured limit of **0.02**. Use the example to inspect mesh refinement and warnings. It has no corresponding laboratory measurement.

![Guarded patch with a convergence warning](docs/guarded-patch.png)

To work with the [rectangular patch](examples/patch.emcraft) on a Metal-capable Mac, run the following from the repository root.

```sh
target/release/emcraft mesh examples/patch.emcraft > target/mesh.json
target/release/emcraft radiation examples/patch.emcraft > target/radiation.json
```

The second command exports single-port complex far fields for use in [ArrayCraft](https://github.com/xingxingRealzyx/arraycraft/blob/main/docs/antenna.md). Check the frequency, reference plane, phase center and convergence before using a field in an array.

## What the results cover

| Task | Notes and examples |
| --- | --- |
| Specify substrate, copper, mask and stackup | [Board inputs](docs/pcb.md) · [Fabrication model](docs/fabrication.md) |
| Inspect and refine narrow gaps and lost connections | [Topology](docs/topology.md) · [Local refinement](docs/adaptive.md) |
| Set a reference plane or compare measurements | [Coax and de-embedding](docs/coax.md) · [RF ports](docs/rf.md) |
| Review near fields, far fields and convergence | [Fields and units](docs/fields.md) · [Accuracy assessment](docs/precision.md) |

The [numerical regression set](tests/professional/README.md) includes six project-authored PCB geometries and one dipole. Some have independent openEMS or NEC2 comparisons. These checks support screening and regression testing. Matching to physical hardware still requires corresponding measurements. The source tree excludes third-party board manufacturing files and measurement-derived projects. See [numerical limits](docs/numerics.md) and [remaining validation work](TODO.md) for details.

## Development and licensing

The `main` branch of [this public repository](https://github.com/xingxingRealzyx/emcraft-public) is the development branch for EMCraft. See [Contributing](CONTRIBUTING.md) for test commands and the review process. Use a small, redistributable example in public reports. Keep private projects, restricted supplier data and credentials out of issues and pull requests.

Original code is released under [GNU GPL version 3 only](LICENSE) (`GPL-3.0-only`), without warranty. Dependencies and third-party assets retain their own terms. See the [third-party notices](THIRD_PARTY_NOTICES.md). Separately obtained part libraries, models and datasets are outside this license.

[PCBCraft](https://github.com/xingxingRealzyx/pcbcraft-public) · [CircuitCraft](https://github.com/xingxingRealzyx/circuitcraft) · [ArrayCraft](https://github.com/xingxingRealzyx/arraycraft)
