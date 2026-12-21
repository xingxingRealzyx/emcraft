//! Three-dimensional nonuniform Yee FDTD for planar PCB antenna models.
mod components;
mod fabrication;
mod geometry;
mod precision;
mod radiation;
pub use precision::Precision;
pub mod rf;
pub use fabrication::{Copper, DielectricLayer, Fabrication, Mask};
pub use geometry::Geometry;
pub use radiation::{FieldPlane, Fields, Radiation};
pub mod convergence;
mod mesh;
mod planes;
pub use planes::FeedPlanes;
pub mod coax;
pub use coax::Coax;
pub use components::{Component, ComponentMesh};
mod stack;
use mesh::Grid;
use num_complex::Complex64 as Complex;
use serde::{Deserialize, Serialize};
pub use stack::{Body, Kind, Layer, Polygon};
use std::f64::consts::TAU;
use std::time::Instant;
const C: f64 = 299.792458;
fn zero(x: &f64) -> bool {
    *x == 0.
}
type Rect = [f64; 4];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pcb {
    pub format: String,
    pub model: String,
    pub name: String,
    pub substrate: Substrate,
    pub top_mm: Vec<Rect>,
    pub bottom_mm: Vec<Rect>,
    pub shorts_mm: Vec<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vias_mm: Vec<[f64; 5]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environment: Vec<Body>,
    #[serde(default, skip_serializing_if = "zero")]
    pub port_width_mm: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coax: Option<Coax>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fabrication: Option<Fabrication>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<Precision>,
    pub port_mm: [f64; 2],
    pub mesh: Mesh,
    pub z0_ohm: f64,
    pub start_mhz: f64,
    pub stop_mhz: f64,
    pub points: usize,
    pub target_mhz: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Substrate {
    pub width_mm: f64,
    pub height_mm: f64,
    pub thickness_mm: f64,
    pub reference_depth_mm: f64,
    pub er: f64,
    pub loss_tangent: f64,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mesh {
    Preview,
    Standard,
    Fine,
    Ultra,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Config {
    nx: u32,
    ny: u32,
    nz: u32,
    port_xy: u32,
    low: u32,
    high: u32,
    step: u32,
    min_steps: u32,
    drive: f32,
    count: u32,
    loss: f32,
    dz: f32,
    extra_loss: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Point {
    pub mhz: f64,
    pub r_ohm: f64,
    pub x_ohm: f64,
    pub s11_db: f64,
    pub s11_re: f64,
    pub s11_im: f64,
    pub vswr: f64,
}

#[derive(Debug, Serialize)]
pub struct Observation {
    pub nominal_steps: usize,
    pub limit_steps: usize,
    pub nominal_tail_db: Option<f64>,
    pub tail_history: Vec<[f64; 2]>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation: Option<Observation>,
    pub project: Pcb,
    pub geometry: Geometry,
    pub(crate) topology: mesh::Topology,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<Fields>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rf: Option<rf::RfReport>,
    pub solver: &'static str,
    pub version: &'static str,
    pub steps: usize,
    pub grid: [u32; 3],
    pub step_ps: f64,
    pub min_cell_mm: [f64; 3],
    pub max_snap_mm: f64,
    pub cpml_cells: usize,
    pub discretization: mesh::Diagnostics,
    pub elapsed_s: f64,
    pub tail_db: f64,
    pub converged: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub component_mesh: Vec<ComponentMesh>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed_planes: Option<FeedPlanes>,
    pub samples: Vec<Point>,
    pub target: Point,
    pub min_s11_index: usize,
    pub touchstone: String,
}

impl Pcb {
    pub fn validate(&self) -> Result<(), String> {
        if self.format != "emcraft/1"
            || self.model != "pcb_fdtd"
            || self.name.trim().is_empty()
            || self.name.chars().count() > 90
            || self.name.chars().any(char::is_control)
        {
            return Err("无效的 PCB 工程名称或模型版本".into());
        }
        let s = &self.substrate;
        if !(1.0..=300.).contains(&s.width_mm)
            || !(1.0..=300.).contains(&s.height_mm)
            || !(0.1..=8.).contains(&s.thickness_mm)
            || !(0.08..=s.thickness_mm).contains(&s.reference_depth_mm)
            || (s.thickness_mm != s.reference_depth_mm
                && s.thickness_mm - s.reference_depth_mm < 0.04)
        {
            return Err(
                "请检查板材尺寸及参考层深度，参考层须在板内或底面，底部剩余介质至少 0.04 mm".into(),
            );
        }
        if !(1.0..=25.).contains(&s.er) || !(0.0..=0.25).contains(&s.loss_tangent) {
            return Err("相对介电常数范围 1–25，损耗角正切范围 0–0.25".into());
        }
        if !(100.0..=20000.).contains(&self.start_mhz)
            || !(self.start_mhz + 0.01..=20000.).contains(&self.stop_mhz)
            || !(self.start_mhz..=self.stop_mhz).contains(&self.target_mhz)
            || self.stop_mhz > 3. * self.start_mhz
            || !(3..=1001).contains(&self.points)
            || !(1.0..=1000.).contains(&self.z0_ohm)
        {
            return Err(
                "请检查扫频、目标频率和阻抗，须在 100–20000 MHz 内，频率比不超过 3，采样 3–1001 点"
                    .into(),
            );
        }
        if self.top_mm.len() + self.bottom_mm.len() > 400 || self.shorts_mm.len() > 128 {
            return Err("单次最多支持 400 个铜矩形和 128 个短接柱".into());
        }
        for &[a, b, x, y] in self.top_mm.iter().chain(&self.bottom_mm) {
            if !(0.0..=s.width_mm).contains(&a)
                || !(0.0..=s.height_mm).contains(&b)
                || !(a + 0.02..=s.width_mm).contains(&x)
                || !(b + 0.02..=s.height_mm).contains(&y)
            {
                return Err("铜区须位于板内，矩形宽高至少 0.02 mm".into());
            }
        }
        if let Some(c) = &self.coax {
            c.validate()?;
        }
        if let Some(settings) = &self.precision {
            settings.validate(self)?;
        }
        self.check_stack()?;
        self.check_fabrication()?;
        self.check_components()
    }

    pub fn plan(&self) -> Result<serde_json::Value, String> {
        self.mesh_plan(Grid::new(self)?)
    }

    /// Reconstruct the mesh of one archived pass, never trusting cached gate results.
    pub fn replay_mesh(report: &serde_json::Value) -> Result<serde_json::Value, String> {
        let pcb = Self::deserialize(&report["project"])
            .map_err(|e| format!("缺少有效的 PCB 工程，{e}"))?;
        let extra = if let Some(data) = report.get("adaptive") {
            let lines = <[Vec<f64>; 3]>::deserialize(&data["extra_mm"])
                .map_err(|_| "自适应报告须包含累计三轴坐标")?;
            if lines.iter().map(Vec::len).sum::<usize>() > 1900 {
                return Err("加密线过多".into());
            }
            lines
        } else {
            Default::default()
        };
        let g = Grid::refined(&pcb, &extra)?;
        if report["grid"] != serde_json::json!([g.cfg.nx, g.cfg.ny, g.cfg.nz]) {
            return Err("重建网格尺寸与原报告不符".into());
        }
        pcb.mesh_plan(g)
    }

    fn mesh_plan(&self, g: Grid) -> Result<serde_json::Value, String> {
        Ok(
            serde_json::json!({"geometry":Geometry::audit(self,&g),"topology":g.topology,"component_mesh":g.loads.mesh,"grid":[g.cfg.nx,g.cfg.ny,g.cfg.nz],"min_cell_mm":g.min_step,
            "discretization":g.diagnostics,"connectivity":g.connectivity,"apertures":g.apertures,"steps":g.steps,"max_snap_mm":g.max_snap,"step_ps":g.dt*1000.}),
        )
    }

    pub fn solve(&self) -> Result<Report, String> {
        self.solve_segment(0)
    }
    pub fn solve_segment(&self, half: u32) -> Result<Report, String> {
        self.solve_window(half, false, false)
    }
    /// Opt-in extended observation for slow, weakly damped field solutions.
    pub fn settle(&self) -> Result<Report, String> {
        self.solve_window(0, true, false)
    }
    pub fn fields(&self) -> Result<Report, String> {
        self.solve_window(0, false, true)
    }
    pub fn settle_fields(&self) -> Result<Report, String> {
        self.solve_window(0, true, true)
    }
    fn solve_window(&self, half: u32, extend: bool, capture: bool) -> Result<Report, String> {
        self.solve_grid(Grid::new(self)?, half, extend, capture)
    }
    fn solve_grid(
        &self,
        grid: Grid,
        half: u32,
        extend: bool,
        capture: bool,
    ) -> Result<Report, String> {
        let start = Instant::now();
        let cfg = grid.cfg;
        let coupled_z0 = if self.precision.as_ref().is_some_and(|v| v.coupled_port) {
            self.z0_ohm as f32
        } else {
            0.
        };
        let fc = (self.start_mhz + self.stop_mhz) / 2000.;
        let mut source: Vec<f32> = (0..grid.steps)
            .map(|n| {
                let t = (n as f64 + 0.5) * grid.dt - 5. * grid.pulse_sigma;
                ((-0.5 * (t / grid.pulse_sigma).powi(2)).exp() * (TAU * fc * t).sin()) as f32
            })
            .collect();
        if extend {
            let slices = if coupled_z0 > 0. {
                4
            } else {
                (cfg.high - cfg.low) as usize * cfg.count as usize
            };
            let limit = (3 * grid.steps).min(32_000_000 / slices);
            if limit <= grid.steps {
                return Err("端口采样缓冲区不足以延长时窗".into());
            }
            source.resize(limit, 0.);
        }
        let geometry = Geometry::audit(self, &grid);
        let mut probes = if capture {
            radiation::Probes::prepare(self, &grid)?
        } else {
            radiation::Probes::default()
        };
        probes.make_phases(self, &grid, source.len());
        let (voltage, probe) = propagate(&grid, &source, half, &mut probes, coupled_z0)?;
        let peak = |v: &[f64]| v.iter().map(|u| u.abs()).fold(0., f64::max);
        let max = peak(&voltage);
        if !voltage.iter().all(|v| v.is_finite()) || !(1e-10..=10.).contains(&max) {
            return Err("时域响应异常，未得到稳定的端口电压".into());
        }
        let tail = |n: usize| {
            20. * (peak(&voltage[n * 9 / 10..n]) / peak(&voltage[..n]).max(1e-30))
                .max(1e-15)
                .log10()
        };
        let tail_db = tail(voltage.len());
        let observation = extend.then(|| {
            let mut history: Vec<[f64; 2]> = (grid.steps..voltage.len())
                .step_by((grid.steps / 10).max(1))
                .map(|n| [n as f64, tail(n)])
                .collect();
            history.push([voltage.len() as f64, tail_db]);
            Observation {
                nominal_steps: grid.steps,
                limit_steps: source.len(),
                nominal_tail_db: (voltage.len() >= grid.steps).then(|| tail(grid.steps)),
                tail_history: history,
            }
        });
        let sample = |mhz: f64| -> Result<Point, String> {
            let step = Complex::from_polar(1., -TAU * mhz * grid.dt / 1000.);
            let mut phase = Complex::ONE;
            let (mut v, mut vs) = (Complex::ZERO, Complex::ZERO);
            for (&u, &e) in voltage.iter().zip(&source) {
                v += phase * u;
                vs += phase * f64::from(e);
                phase *= step;
            }
            if vs.norm() < 1e-8 {
                return Err(format!("{mhz:.2} MHz 激励能量不足"));
            }
            Point::from_gamma(mhz, v * 2. / vs - 1., self.z0_ohm)
        };
        let rf = probe
            .as_ref()
            .map(|a| a.analyse(self, &voltage, &source[..voltage.len()], grid.dt))
            .transpose()?;
        let (samples, target) = if let Some(r) = &rf {
            (r.board_samples.clone(), r.board_target.clone())
        } else {
            let target = sample(self.target_mhz)?;
            let samples = (0..self.points)
                .map(|i| {
                    sample(
                        self.start_mhz
                            + (self.stop_mhz - self.start_mhz) * i as f64
                                / (self.points - 1) as f64,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            (samples, target)
        };
        let fields = if capture {
            Some(probes.process(
                self,
                &grid,
                &target,
                &source[..voltage.len()],
                tail_db,
                &geometry,
            )?)
        } else {
            None
        };
        let sweep = self.sweep(samples, target)?;
        Ok(Report {
            rf,
            fields,
            geometry,
            topology: grid.topology,
            observation,
            project: self.clone(),
            component_mesh: grid.loads.mesh,
            solver: "yee-fdtd-metal-cpml",
            version: env!("CARGO_PKG_VERSION"),
            grid: [cfg.nx, cfg.ny, cfg.nz],
            steps: voltage.len(),
            step_ps: grid.dt * 1000.,
            min_cell_mm: grid.min_step,
            max_snap_mm: grid.max_snap,
            cpml_cells: grid.pml,
            discretization: grid.diagnostics,
            elapsed_s: start.elapsed().as_secs_f64(),
            converged: tail_db < -40.,
            tail_db,
            samples: sweep.samples,
            target: sweep.target,
            feed_planes: sweep.feed_planes,
            min_s11_index: sweep.min_s11_index,
            touchstone: sweep.touchstone,
        })
    }
}

#[cfg(target_os = "macos")]
fn propagate(
    g: &Grid,
    wave: &[f32],
    half: u32,
    probes: &mut radiation::Probes,
    coupled_z0: f32,
) -> Result<(Vec<f64>, Option<rf::Traces>), String> {
    use std::ffi::{CStr, CString, c_char};
    unsafe extern "C" {
        fn run_metal(
            source: *const c_char,
            p: Config,
            material: *const f32,
            axis: *const f32,
            ports: *const f32,
            loss: *const f32,
            branches: *const components::Branch,
            nbranches: u32,
            edges: *const f32,
            nedges: u32,
            nominal_steps: u32,
            steps: u32,
            wave: *const f32,
            trace: *mut f32,
            coupled_z0: f32,
            indices: *const u32,
            nindices: u32,
            phasors: *const f32,
            interval: u32,
            fields: *mut f32,
            progress: extern "C" fn(u32, u32),
            error: *mut c_char,
        ) -> i32;
    }
    extern "C" fn progress(done: u32, total: u32) {
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), "EMCRAFT_PROGRESS {done} {total}");
    }
    extern "C" fn first(done: u32, total: u32) {
        progress(done, total * 2)
    }
    extern "C" fn second(done: u32, total: u32) {
        progress(total + done, total * 2)
    }
    let shader = CString::new(include_str!("fields.metal")).unwrap();
    let mut error = [0 as c_char; 2048];
    let slices = if coupled_z0 > 0. {
        4
    } else {
        (g.cfg.high - g.cfg.low) as usize * g.cfg.count as usize
    };
    let mut trace = vec![0f32; slices * wave.len()];
    // SAFETY: Config is repr(C). Each axis node owns two float4 coefficients,
    // each material node owns one, and trace reserves a row per time step.
    // The Objective-C bridge waits for every GPU batch before returning.
    let rc = unsafe {
        run_metal(
            shader.as_ptr(),
            g.cfg,
            g.coeff.as_ptr().cast(),
            g.axis.as_ptr().cast(),
            g.ports.as_ptr().cast(),
            g.extra_loss.as_ptr().cast(),
            g.loads.branches.as_ptr(),
            g.loads.branches.len() as u32,
            g.loads.edges.as_ptr().cast(),
            g.loads.edges.len() as u32,
            g.steps as u32,
            wave.len() as u32,
            wave.as_ptr(),
            trace.as_mut_ptr(),
            coupled_z0,
            probes.indices.as_ptr(),
            probes.indices.len() as u32,
            probes.phasors.as_ptr().cast(),
            probes.interval,
            probes.values.as_mut_ptr().cast(),
            match half {
                1 => first,
                2 => second,
                _ => progress,
            },
            error.as_mut_ptr(),
        )
    };
    if rc <= 1 {
        // SAFETY: failed() always writes a NUL-terminated string into 2048 bytes.
        return Err(unsafe { CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy()
            .into_owned());
    }
    trace.truncate(rc as usize * slices);
    rf::decode(&trace, slices, coupled_z0)
}

#[cfg(not(target_os = "macos"))]
fn propagate(
    _g: &Grid,
    _wave: &[f32],
    _half: u32,
    _probes: &mut radiation::Probes,
    _coupled_z0: f32,
) -> Result<(Vec<f64>, Option<rf::Traces>), String> {
    Err("当前 PCB 求解后端需要 macOS 和 Metal".into())
}
