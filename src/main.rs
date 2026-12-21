use emcraft::Project;
use std::io::{self, Read, Write};
use std::process::ExitCode;
const HELP: &str = "EMCraft · 独立天线仿真
  emcraft example                        输出可编辑工程 JSON
  emcraft adaptive <工程 | -> [新目录]   场驱动局部网格加密，可逐轮保存报告
  emcraft assess <报告 | -> [对照.json | .s1p]  评估七项精度指标
  emcraft deembed-s2p <夹具.s2p> <实测.s1p | ->  双端口夹具去嵌
  emcraft solve <project.emcraft | ->    扫频并输出 JSON
  emcraft fields <file | ->              PCB 扫频和目标频点的近场、表面电流与远场
  emcraft radiation <file | ->           导出 PCB 目标频点的复数远场供阵列分析
  emcraft settle-fields <file | ->       延长时窗并记录 PCB 场
  emcraft settle <file | ->              保持激励不变，延长 PCB 时域观察至多三倍
  emcraft converge <file | ->            对 PCB 的选定网格和前一档网格复算并比较
  emcraft compare <coarse.json> <fine.json>  比较已保存的两份相邻网格报告
  emcraft replane <report.json> <project.emcraft | ->  复用同一 PCB 的板端解并切换同轴参考面
  emcraft deembed <project.emcraft | coax.json> <trace.s1p | ->  同轴去嵌，输出单端口 Touchstone
  emcraft tune  <project.emcraft | ->    调总长使目标频点电抗过零，输出含新工程的报告
  emcraft s1p   <project.emcraft | ->    输出 Touchstone 单端口数据
  emcraft validate <file | ->           检查工程，不求解
  emcraft replay-mesh <报告 | ->         重建单轮 PCB 网格，定位铜区与间隙风险
  emcraft mesh <file | ->               查看 PCB 网格和时间步长
使用 - 从标准输入读取。PCB 三维时域求解需 macOS Metal。";

fn read_limited(input: impl Read, mib: usize, label: &str) -> Result<Vec<u8>, String> {
    let limit = mib * 1024 * 1024;
    let mut data = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > limit {
        return Err(format!("{label}大于 {mib} MiB"));
    }
    Ok(data)
}

fn report(path: &str) -> Result<serde_json::Value, String> {
    let data = if path == "-" {
        read_limited(io::stdin().lock(), 64, "求解报告")?
    } else {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        read_limited(file, 64, "求解报告")?
    };
    serde_json::from_slice(&data).map_err(|e| format!("求解报告格式有误，{e}"))
}

fn input_bytes(path: &str, label: &str) -> Result<Vec<u8>, String> {
    if path == "-" {
        read_limited(io::stdin().lock(), 16, label)
    } else {
        read_limited(
            std::fs::File::open(path).map_err(|e| e.to_string())?,
            16,
            label,
        )
    }
}
fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let write = |s: &str| -> Result<(), String> {
        writeln!(io::stdout(), "{s}").map_err(|e| e.to_string())
    };
    let (mode, path) = match args.as_slice() {
        [] => return write(HELP),
        [s] if s == "help" || s == "--help" || s == "-h" => return write(HELP),
        [s] if s == "--version" || s == "-V" => {
            return write(concat!("EMCraft ", env!("CARGO_PKG_VERSION")));
        }
        [s] if s == "example" => return write(include_str!("../examples/dipole.emcraft").trim()),
        [s, path] if s == "replay-mesh" => {
            return write(&emcraft::pcb::Pcb::replay_mesh(&report(path)?)?.to_string());
        }
        [s, fixture, measurement] if s == "deembed-s2p" => {
            if fixture == "-" && measurement == "-" {
                return Err("夹具与测量不可同时从标准输入读取".into());
            }
            let a = input_bytes(fixture, "双端口夹具")?;
            let b = input_bytes(measurement, "单端口测量")?;
            let out = emcraft::pcb::rf::deembed_s2p(
                std::str::from_utf8(&b).map_err(|_| "测量文件应为 UTF-8")?,
                std::str::from_utf8(&a).map_err(|_| "夹具文件应为 UTF-8")?,
            )?;
            return io::stdout()
                .write_all(out.as_bytes())
                .map_err(|e| e.to_string());
        }
        [s, path, extra @ ..] if s == "assess" && extra.len() <= 1 => {
            if path == "-" && extra.first().is_some_and(|x| x == "-") {
                return Err("报告和参考不可同时从标准输入读取".into());
            }
            let reference = extra
                .first()
                .map(|n| input_bytes(n, "对照文件"))
                .transpose()?;
            let result = emcraft::assessment::assess(&report(path)?, reference.as_deref())?;
            return write(&result.to_string());
        }
        [s, path, extra @ ..] if s == "adaptive" && extra.len() <= 1 => {
            let p: emcraft::pcb::Pcb = serde_json::from_slice(&input_bytes(path, "工程")?)
                .map_err(|e| format!("PCB 工程格式有误，{e}"))?;
            let data = p.adaptive(extra.first().map(std::path::Path::new))?;
            return write(&data.to_string());
        }
        [s, previous, project] if s == "replane" || s == "replane-cache" => {
            let p: emcraft::pcb::Pcb = serde_json::from_slice(&input_bytes(project, "工程文件")?)
                .map_err(|e| format!("PCB 工程格式有误，{e}"))?;
            return match p.replane(report(previous)?)? {
                Some(result) => write(&result.to_string()),
                None if s == "replane-cache" => write("null"),
                None => Err("报告与板端模型不一致，须重新求解".into()),
            };
        }
        [s, settings, trace] if s == "deembed" => {
            use emcraft::pcb::{
                Pcb,
                coax::{Coax, deembed_s1p},
            };
            if settings == "-" && trace == "-" {
                return Err("同轴设置和测量数据不能同时从标准输入读取".into());
            }
            let input = input_bytes(settings, "同轴设置")?;
            let c = match serde_json::from_slice::<Coax>(&input) {
                Ok(c) => c,
                Err(_) => {
                    let board: Pcb = serde_json::from_slice(&input)
                        .map_err(|e| format!("请提供有效同轴设置或 PCB 工程，{e}"))?;
                    board.validate()?;
                    board.coax.ok_or("工程没有同轴设置")?
                }
            };
            let data = input_bytes(trace, "Touchstone 文件")?;
            let text = std::str::from_utf8(&data).map_err(|_| "Touchstone 文件需要使用 UTF-8")?;
            return io::stdout()
                .write_all(deembed_s1p(text, &c)?.as_bytes())
                .map_err(|e| e.to_string());
        }
        [s, coarse, fine] if s == "compare" => {
            let result = emcraft::pcb::convergence::compare(&report(coarse)?, report(fine)?)?;
            return write(&result.to_string());
        }
        [s, p]
            if matches!(
                s.as_str(),
                "solve"
                    | "radiation"
                    | "fields"
                    | "settle-fields"
                    | "settle"
                    | "tune"
                    | "s1p"
                    | "validate"
                    | "mesh"
                    | "converge"
            ) =>
        {
            (s, p)
        }
        _ => return Err(HELP.into()),
    };
    let buf = input_bytes(path, "工程文件")?;
    let model: serde_json::Value =
        serde_json::from_slice(&buf).map_err(|e| format!("工程格式有误，{e}"))?;
    let mut value = if model["model"] == "pcb_fdtd" {
        let p: emcraft::pcb::Pcb =
            serde_json::from_slice(&buf).map_err(|e| format!("PCB 工程格式有误，{e}"))?;
        match mode.as_str() {
            "validate" => {
                p.plan()?;
                serde_json::to_value(&p)
            }
            "fields" => serde_json::to_value(p.fields()?),
            "radiation" => serde_json::to_value(p.fields()?.radiation()?),
            "settle-fields" => serde_json::to_value(p.settle_fields()?),
            "settle" => serde_json::to_value(p.settle()?),
            "converge" => return write(&p.converge()?.to_string()),
            "mesh" => return write(&p.plan()?.to_string()),
            "tune" => return Err("当前长度调谐仅支持对称偶极子".into()),
            _ => serde_json::to_value(p.solve()?),
        }
    } else {
        let p: Project = serde_json::from_slice(&buf).map_err(|e| format!("工程格式有误，{e}"))?;
        match mode.as_str() {
            "validate" => {
                p.validate()?;
                serde_json::to_value(&p)
            }
            "mesh" | "converge" | "settle" | "fields" | "settle-fields" | "radiation" => {
                return Err(format!("{mode} 只适用于 PCB 工程"));
            }
            "tune" => serde_json::to_value(p.tune()?),
            _ => serde_json::to_value(p.solve()?),
        }
    }
    .map_err(|e| e.to_string())?;
    if value["project"]["precision"].is_object() && mode != "s1p" {
        emcraft::assessment::attach(&mut value)?;
    }
    if mode == "s1p" {
        if value["converged"] == false {
            return Err("端口响应尚未衰减到阈值，未导出数据".into());
        }
        io::stdout()
            .write_all(
                value["touchstone"]
                    .as_str()
                    .ok_or("缺少端口数据")?
                    .as_bytes(),
            )
            .map_err(|e| e.to_string())
    } else {
        write(&value.to_string())
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("EMCraft: {e}");
            ExitCode::FAILURE
        }
    }
}
