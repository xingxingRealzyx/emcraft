"use strict";
const $ = id => document.getElementById(id);
const icons = {
  add:"M12 3v18 M3 12h18",
  folder:"M3 18a2 2 0 0 1-1-2V5h7l3 3h8v3M2 19l4-8h16l-4 8Z",
  save:"M3 3h13l5 5v13H3ZM8 3v6h8V3M8 21v-8h8v8",
  export:"M12 2v13 M6 9l6 6 6-6 M3 15v5h18v-5",
  run:"M5 3l15 9-15 9Z",
  stop:"M4 4h16v16H4Z",
  clock:"M17.5 11a8 8 0 1 1-16 0 8 8 0 1 1 16 0M9.5 6.5V11l3.5 2M19 14v7m-3.5-3.5h7",
  settings:"M2 6h5m6 0h9M2 18h10m6 0h4M7 6a3 3 0 1 0 6 0 3 3 0 1 0-6 0M12 18a3 3 0 1 0 6 0 3 3 0 1 0-6 0",
  target:"M12 1v5m0 12v5M1 12h5m12 0h5M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M9 12a3 3 0 1 0 6 0 3 3 0 1 0-6 0",
  cube:"M3 7l9-5 9 5v10l-9 5-9-5ZM3 7l9 5 9-5m-9 5v10",
  reset:"M2 4v6h6M2 10a9 9 0 1 1 1 7",
  stack:"M1 7l11-6 11 6-11 6ZM1 12l11 6 11-6M1 17l11 6 11-6",
  close:"M5 5l14 14M5 19L19 5",
  grid:"M2 2h20v20H2ZM9 2v20M15 2v20M2 9h20M2 15h20",
  wave:"M1 12h5l5-10 5 20 3-10h4"
};
for (const item of document.querySelectorAll("[data-icon]")) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg","svg");
  svg.setAttribute("viewBox","0 0 24 24");
  svg.setAttribute("class","icon");
  svg.setAttribute("aria-hidden","true");
  const path = document.createElementNS(svg.namespaceURI,"path");
  path.setAttribute("d",icons[item.dataset.icon]);
  svg.append(path); item.prepend(svg);
}

const initial = {format:"emcraft/1", name:"2.45 GHz 对称偶极子",model:"free_space_pec_dipole",
  length_mm:58.4,radius_mm:0.25,z0_ohm:50,start_mhz:2200,stop_mhz:2700,points:101,target_mhz:2450};
const inputs = Array.from(document.querySelectorAll("#name,.controls input,.controls select"));
const fields = () => inputs.filter(input=>!input.closest(pcb()?".wire-only":".pcb-only")
  &&input.id!=="port-mode"&&input.id!=="port_width_mm");
const isBoard = p=>p?.model==="pcb_fdtd";
const pcb = ()=>isBoard(project);
const board=window.createBoard($("board"),$("zoom-top"),$("zoom-full"),$("copper-layer"));
const solveButton=document.querySelector('[data-command=solve]');
const values=$("point-values");
let project=initial, reference=null, comparison=null, marker=null, preview=false;
let running=null, validation="", view="point", planes=null, passiveFailure=null;
const actions = Array.from(document.querySelectorAll("[data-command]"));
const host = window.webkit?.messageHandlers?.emcraft;
const requests = new Map();
const pattern = window.createPattern($("pattern"));
const sweep = window.createSweep($("curve"),displayMarker);
const monitor=window.createPCBFields(()=>{if(pcb()) pcbReadout(current()?marker:null);});
const serialize = p => JSON.stringify(p, null, p.layers?.length?0:2);
const fmt = (x,n=2) => x.toFixed(n).replace("-","−");
const mhz = f => +f.toPrecision(10);
let nextId=0, busy=false, report=null, saved=null, beforeTune=null, pending=null;

function reading(id, value, unit) {
  const small=document.createElement("small");
  small.textContent=unit;
  $(id).replaceChildren(value,small);
}
function impedance(p) {
  const x = Math.abs(p.x_ohm)<.05 ? 0 : p.x_ohm;
  return fmt(p.r_ohm,1)+(x<0?" − j":" + j")+fmt(Math.abs(x),1);
}
function displayMarker(p) {
  marker=p;
  const f = String(mhz(p.mhz));
  $("badge").textContent=f+" MHz";
  reading("frequency",f,"MHz");
  $("frequency").classList.toggle("compact", f.length>8);
  if (pcb()) return pcbReadout(p);
  reading("directivity",fmt(p.directivity_dbi),"dBi");
  const z=impedance(p);
  $("impedance").classList.toggle("compact",z.length>13);
  reading("impedance",z,"Ω");
  $("vswr").textContent=fmt(p.vswr);
  reading("s11",fmt(p.s11_db),"dB");
  pattern.update(p.normalized_power);
}

function request(action,text="",name="") {
  return new Promise((resolve,reject)=>{
    if (!host) return reject(new Error("请在 EMCraft 桌面应用中打开此工作台。"));
    const id = String(++nextId);
    requests.set(id,{resolve,reject});
    host.postMessage({id,action,text,name});
  });
}
window.emcraftReceive = response => {
  const job = requests.get(response.id);
  if (!job) return;
  requests.delete(response.id);
  if (response.ok || response.cancelled) job.resolve(response);
  else job.reject(new Error(response.text.replace(/^EMCraft: /,"")));
};

// Coordinates, shorting posts and noneditable board properties round-trip
// through the project. Only fields for the selected antenna are written back.
const aliases = {"port-z0":"z0_ohm","port-target":"target_mhz"};
function fieldAddress(p,input) {
  if (p.substrate && Object.hasOwn(p.substrate,input.id)) return [p.substrate,input.id];
  return [p,aliases[input.id]||input.id];
}
// An untouched built-in title is a display alias, not a project edit. Once
// renamed or opened from disk, names are always shown exactly as supplied.
let exampleName=null;
function setExampleName(name) {
  exampleName=name;
  if(name) $("name").value=emT(name);
}
window.addEventListener("appearancechange",()=>setExampleName(exampleName));
$("name").addEventListener("input",()=>{exampleName=null;});
function read() {
  const p={...project};
  if (pcb()) {
    p.substrate={...project.substrate};
    if ($("port-mode").value==="width") p.port_width_mm=$("port_width_mm").valueAsNumber;
    else if (Object.hasOwn(project,"port_width_mm")) p.port_width_mm=0;
  }
  for (const input of fields()) {
    const [container,key]=fieldAddress(p,input);
    container[key]=input.id==="name"&&exampleName&&input.value===emT(exampleName) ? exampleName :
      input.type==="number" ? input.valueAsNumber : input.value;
  }
  return p;
}
function put(p) {
  if(exampleName!==p.name) exampleName=null;
  project=p;
  document.body.classList.toggle("pcb",pcb());
  $("switch-pcb").setAttribute("aria-pressed",String(pcb()));
  $("switch-dipole").setAttribute("aria-pressed",String(!pcb()));
  $("points").max=pcb()?"1001":"501";
  if(pcb()) {
    $("port-mode").value=p.port_width_mm?"width":"point";
    $("port_width_mm").value=p.port_width_mm||"";
    for(const id of ["thickness_mm","reference_depth_mm"]) {
      $(id).readOnly=!!p.layers?.length;
      $(id).title=p.layers?.length?"深度由工程中的铜层和过孔确定":"";
    }
  }
  $("sim-label").textContent=pcb()?"仿真":"S₁₁";
  $("solver-name").textContent=pcb()?"三维全波 FDTD":"细线矩量法";
  for (const input of fields()) {
    const [container,key]=fieldAddress(p,input);
    input.value=input.id==="name"&&exampleName?emT(exampleName):container[key];
  }
}
function dirty() { return !sameModel(read(),saved,true); }
// A rename needs saving but does not invalidate an expensive computation.
function sameModel(a,b,includeName=false) {
  if(!a||!b) return false;
  // Omitted optional fields have the same meaning as their defaults. The
  // solver may drop empty arrays when serializing a validated legacy file.
  function normalized(p) {
    const v={...p};
    if(!includeName) delete v.name;
    if(isBoard(p)) {
      v.port_width_mm??=0;
      for(const key of ["layers","vias_mm","environment","components"]) v[key]??=[];
      if(v.fabrication) {
        const f={...v.fabrication};
        if(!f.dielectrics?.length) delete f.dielectrics;
        for(const key of ["copper","top_mask","bottom_mask"]) if(!f[key]) delete f[key];
        v.fabrication=Object.keys(f).length?f:null;
      }
      if(!v.fabrication) delete v.fabrication;
      if(v.coax==null) delete v.coax;
      if(v.precision) {
        v.precision={conformal:true,coupled_port:true,passes:3,refine_pct:6,delta_s:.02,...v.precision};
        if(v.precision.band_mhz==null) delete v.precision.band_mhz;
      } else delete v.precision;
    }
    return v;
  }
  function same(x,y) {
    // Geometry is immutable and typically shared during interactive editing.
    if(x===y) return true;
    if(!x||!y||typeof x!=="object"||typeof y!=="object") return false;
    const keys=Object.keys(x);
    return keys.length===Object.keys(y).length&&keys.every(k=>Object.hasOwn(y,k)&&same(x[k],y[k]));
  }
  return same(normalized(a),normalized(b));
}
function validPort() {
  const width=$("port_width_mm").valueAsNumber;
  return !pcb()||$("port-mode").value==="point"||(width>=0.1&&width<=10);
}
function current() { return validPort()&&sameModel(read(),report?.project); }
// A non-passive frequency can abort the ordinary solve before any report
// exists. Offer a retry only for those exact inputs, never for another PCB.
function canSettle(valid) {
  if(!pcb()||!validPort()) return false;
  if(!valid) return sameModel(read(),passiveFailure?.project);
  return !report.convergence&&!report.adaptive&&report.converged===false&&!atWindowLimit(report);
}
function atWindowLimit(r) {
  return Number.isFinite(r.observation?.limit_steps)&&r.steps>=r.observation.limit_steps;
}
function tailSummary(r) {
  if(!Number.isFinite(r.tail_db)) return "";
  const first=r.observation?.nominal_tail_db;
  return " · 尾部 "+(Number.isFinite(first)?fmt(first,1)+" → ":"")+fmt(r.tail_db,1)+" dB";
}
function status(message,warn=false) {
  const format=typeof message==="function"?message:()=>emT(message);
  emLabel($("state"),format);
  emLabel($("state"),format,"title");
  $("state").classList.toggle("warn",warn);
}
function resultStatus(label=preview?"已载入示例结果":"仿真完成") {
  const fieldNotes=report?.fields?.warnings?.join("。");
  if(pcb() && report?.converged===false) {
    status((atWindowLimit(report)?"已达时窗上限 · ":"")+"端口响应未充分衰减"+tailSummary(report)+
      (report.fields?" · 场结果仅供诊断":"")+" · 禁止导出",true);
  }
  else if(pcb() && report?.adaptive) {
    const a=report.adaptive;
    const prefix=preview?"已载入示例结果":"自适应求解完成";
    const caution=report.fields?.reliable===false;
    status(prefix+" · "+a.passes.length+" 次迭代"+(!a.converged?" · 未收敛":caution?" · 场结果仅供诊断":""),!a.converged||caution);
    $("state").title=a.stop_reason;
  } else if (pcb() && report?.convergence) {
    const c=report.convergence;
    status(label+" · "+meshStatus(c),!c.passed);
  } else if(report?.fields?.reliable===false) {
    status("场结果仅供诊断"+(fieldNotes?" · "+fieldNotes:""),true);
  } else if(pcb()&&report?.geometry?.pass===false) {
    status(label+" · 几何检查未通过，请查看网格诊断",true);
  } else status(pcb()?label+(report.observation?tailSummary(report):"")+" · 已检查时域衰减，尚未比较网格":label);
  if(fieldNotes) $("state").title=fieldNotes;
}
const meshNames={preview:"预览",standard:"标准",fine:"精细",ultra:"超精细"};
const adaptivePair=c=>!!(c&&(c.adaptive||report?.adaptive));
const meshPair=c=>adaptivePair(c)?["上轮","本轮"]:[meshNames[c.coarse_mesh],meshNames[c.fine_mesh]];
const pairCount=c=>adaptivePair(c)?"两轮":"两档";
function meshStatus(c) {
  if(c.passed) return pairCount(c)+"网格检查通过";
  if(c.interior_minima===false) return "最低点在边界，需扩展频段";
  if(c.geometry_ok===false) return pairCount(c)+"几何检查未通过";
  if(c.max_complex_delta>c.limit_complex) return "复数 S₁₁ 差过大";
  if(c.spatial_ok&&!c.temporal_ok) return "时域响应未充分衰减";
  return "网格未收敛";
}
const formatPitch=mm=>String(Number(mm.toFixed(4)));
function gridInfo(mesh,grid,d) {
  let text=meshNames[mesh]+"网格 "+grid.join(" × ");
  if (Number.isFinite(d?.xy_pitch_mm)) text+=" · 目标平面步距 "+formatPitch(d.xy_pitch_mm)+" mm";
  if (Number.isInteger(d?.refinement_passes)) text+=" · 面内加密 "+d.refinement_passes+" 轮";
  if (Number.isInteger(d?.refined_lines)) text+=" · 新增锚线 "+d.refined_lines;
  if (Number.isInteger(d?.slot_edges)) text+=" · 保留的窄缝截线 "+d.slot_edges;
  if (Number.isInteger(d?.reopened_gaps)) text+=" · 其中从闭合恢复 "+d.reopened_gaps;
  if (Number.isInteger(d?.compensated_edges)) text+=" · 其中补偿电容 "+d.compensated_edges+"（两项可重叠）";
  if (Number.isInteger(d?.unresolved_gaps)) text+=" · 仍合并的窄缝截线 "+d.unresolved_gaps;
  if (Number.isInteger(d?.collapsed_spans)) text+=" · 合并的铜区截线 "+d.collapsed_spans;
  if (Number.isInteger(d?.subcell_vias)) text+=" · 用单边近似的过孔 "+d.subcell_vias;
  if (Number.isInteger(d?.port_edges)) text+=" · 端口采样边 "+d.port_edges;
  return text;
}
function temporalStatus(c) {
  return c.temporal_ok?pairCount(c)+"均已衰减":"存在未充分衰减的响应";
}

// Diagnostics describe sampled geometry. Only the solver's convergence
// report can establish whether two adjacent grids met the response limits.
function openDiagnostics() {
  if (busy||!pcb()||!current()) return;
  const c=report.convergence;
  const columns=[];
  $("diagnostics-coarse").hidden=!c;
  if(c) {
    $("diagnostics-coarse").textContent=meshPair(c)[0];
    columns.push({...c.coarse_discretization,geometry:c.coarse_geometry,grid:c.coarse_grid,min_cell_mm:c.coarse_min_cell_mm,tail_db:c.coarse_tail_db});
  }
  $("diagnostics-fine").textContent=c?meshPair(c)[1]:meshNames[report.project.mesh];
  columns.push({...report.discretization,geometry:report.geometry,grid:report.grid,min_cell_mm:report.min_cell_mm,tail_db:report.tail_db});
  $("diagnostics-status").textContent=c?(c.spatial_ok&&!c.passed?"收敛检查未通过":meshStatus(c)):"单档仿真 · 未检查网格收敛";
  $("diagnostics-time").textContent=c?temporalStatus(c):report.converged?"端口响应已衰减":"端口响应未充分衰减";
  $("diagnostics-banner").className=c?(c.passed?"pass":"warn"):report.converged&&report.geometry?.pass!==false?"single":"warn";
  const hasGeometry=columns.some(col=>col.geometry);
  $("geometry-note").textContent=hasGeometry?"几何检查关注丢失、断裂、共用节点、未分开窄缝和亚网格过孔。":
    "此报告未提供几何精度数据。";
  const checks=[];
  if(typeof c?.geometry_ok==="boolean") checks.push(pairCount(c)+"几何检查"+(c.geometry_ok?"通过":"未通过"));
  if(Number.isFinite(c?.max_complex_delta)&&Number.isFinite(c?.limit_complex)) {
    checks.push("复数 S₁₁ 最大差 "+formatPitch(c.max_complex_delta)+"，限值 "+c.limit_complex);
  }
  $("geometry-checks").hidden=!checks.length;
  $("geometry-checks").textContent=checks.join(" · ");
  $("geometry-checks").title=Number.isFinite(c?.max_complex_delta)?"复数 S₁₁ 最大差 "+c.max_complex_delta:"";
  $("geometry-checks").classList.toggle("warn",c?.geometry_ok===false||c?.max_complex_delta>c?.limit_complex);
  let missing=false;
  for(const row of $("diagnostics-table").tBodies[0].rows) {
    const geometry=row.dataset.geometry;
    const key=geometry||row.dataset.metric;
    while(row.cells.length>1) row.deleteCell(-1);
    row.hidden=!!geometry&&!hasGeometry;
    if(row.hidden) continue;
    for(const column of columns) {
      const cell=row.insertCell();
      // The geometry audit uses the same unresolved scanline count as the
      // discretization diagnostics. Show it only once, including older reports.
      const value=geometry?column.geometry?.[key]:key==="unresolved_gaps"?
        column.geometry?.unresolved_gaps??column.unresolved_gaps:column[key];
      if(key==="grid"&&Array.isArray(value)) cell.textContent=value.join(" × ");
      else if(key==="pass"&&typeof value==="boolean") {
        cell.textContent=value?"通过":"未通过";
        if(!value) cell.className="unresolved";
      } else if(geometry&&key.endsWith("_mm")&&Number.isFinite(value)) cell.textContent=formatPitch(value);
      else if(key==="xy_pitch_mm"&&Number.isFinite(value)) cell.textContent=formatPitch(value);
      else if(key==="min_cell_mm"&&Array.isArray(value)&&value.length>=2&&value.slice(0,2).every(Number.isFinite))
        cell.textContent=value.slice(0,2).map(formatPitch).join(" / ");
      else if(key==="tail_db"&&Number.isFinite(value)) cell.textContent=fmt(value);
      else if(Number.isInteger(value)&&value>=0) {
        cell.textContent=String(value);
        if(value>0&&(geometry||key==="unresolved_gaps"||key==="subcell_vias")) cell.className="unresolved";
      } else {
        missing=true;
        cell.textContent="—";
        cell.setAttribute("aria-label","报告未提供");
      }
    }
  }
  $("diagnostics-missing").hidden=!missing;
  $("diagnostics").querySelector(".diagnostics-body").scrollTop=0;
  $("diagnostics").showModal();
}
function meshReadout(c) {
  const summary=$("mesh-summary");
  summary.textContent=meshStatus(c)+(!c.spatial_ok&&report.converged&&c.interior_minima!==false?" · 可导出单次结果":"");
  summary.classList.toggle("warn",!c.passed);
  $("temporal").textContent=temporalStatus(c);
  $("temporal").classList.toggle("warn",!c.temporal_ok);
  $("mesh-pair").textContent=meshPair(c).join(" → ");
  $("temporal").title=[c.coarse_tail_db,report.tail_db].every(Number.isFinite)?
    "端口尾部幅度 "+fmt(c.coarse_tail_db,1)+" → "+fmt(report.tail_db,1)+" dB":"";
  $("mesh-pair").title=c.coarse_grid?gridInfo(c.coarse_mesh,c.coarse_grid,c.coarse_discretization)+"\n"+
    gridInfo(c.fine_mesh,report.grid,report.discretization):"";
  $("limit-mhz").textContent="|差| ≤ "+Number(c.limit_mhz.toPrecision(5))+" MHz";
  $("limit-db").textContent="≤ "+c.limit_db+" dB";
  reading("mesh-shift",String(mhz(c.delta_mhz)).replace("-","−"),"MHz");
  $("mesh-shift").title=mhz(c.coarse_min_mhz)+" → "+mhz(c.fine_min_mhz)+" MHz";
  $("mesh-shift").classList.toggle("warn",Math.abs(c.delta_mhz)>c.limit_mhz+1e-9 || c.interior_minima===false);
  reading("mesh-max",fmt(c.max_delta_db),"dB");
  $("mesh-max").classList.toggle("warn",c.max_delta_db>c.limit_db);
  reading("mesh-mae",fmt(c.mae_db),"dB");
}
function drawSweep(next="point",focus) {
  const c=report.convergence;
  view=next==="mesh"&&c?"mesh":next==="feed"&&planes?"feed":"point";
  if (view==="mesh") {
    meshReadout(c);
    const trace=c.coarse_samples;
    const db=new Map(trace.map(p=>[p.mhz,p.s11_db]));
    sweep.update(report,{trace,mesh:true,at:f=>db.get(f)},focus);
  } else sweep.update(report,view==="feed"?planes:comparison,focus);
}
function phase(p) {
  if(!p||!Number.isFinite(p.s11_re)||!Number.isFinite(p.s11_im)||(!p.s11_re&&!p.s11_im)) return "—";
  return fmt(Math.atan2(p.s11_im,p.s11_re)*180/Math.PI,1)+"°";
}
function planeReadout(p) {
  $("readings-label").textContent="端面对比";
  $("selected-label").textContent="所选 · "+planes.selected;
  reading("feed-frequency",String(mhz(p.mhz)),"MHz");
  $("feed-frequency").classList.toggle("compact",String(mhz(p.mhz)).length>8);
  for(const [id,point] of [["feed-selected",p],["feed-connector",planes.connector.at(p.mhz)],["feed-board",planes.board.at(p.mhz)]]) {
    const el=$(id);
    if(!point) {el.textContent="—";continue;}
    reading(id,fmt(point.s11_db),"dB");
    const angle=document.createElement("span");
    angle.textContent=phase(point);
    angle.title="S₁₁ 相位";
    el.append(angle);
  }
  reading("feed-zc",fmt(report.feed_planes.zc_ohm),"Ω");
  reading("feed-delay",fmt(report.feed_planes.delay_ps),"ps");
}
function pcbReadout(p) {
  const grid=view==="mesh"&&!!p;
  const feed=view==="feed"&&!!p;
  values.hidden=grid||feed;
  $("mesh-values").hidden=!grid;
  $("feed-values").hidden=!feed;
  $("connector-label").hidden=!feed||planes.atConnector;
  $("board-label").hidden=!feed||planes.atBoard;
  $("coarse-label").hidden=!grid;
  $("view-point").setAttribute("aria-pressed",String(!grid&&!feed));
  $("view-mesh").setAttribute("aria-pressed",String(grid));
  $("view-feed").setAttribute("aria-pressed",String(feed));
  $("measured").hidden=grid||feed||!comparison||!p;
  $("sim-label").textContent=grid?meshPair(report.convergence)[1]:
    feed?(planes.atBoard||planes.atConnector?"所选 · "+planes.selected:"所选"):"仿真";
  if(p&&monitor.reading()) {
    values.hidden=$("mesh-values").hidden=$("feed-values").hidden=true;
    return;
  }
  if(feed) return planeReadout(p);
  if (grid) {
    $("readings-label").textContent="收敛检查";
    $("coarse-label").textContent=meshPair(report.convergence)[0];
    return;
  }
  $("sim-title").textContent=p&&planes?planes.selected+" S₁₁":"仿真 S₁₁";
  const labels=comparison ? ["实测 S₁₁","仿真 − 实测","最低点频差","平均绝对误差"]
    : ["输入阻抗","电压驻波比","最低点频率","最低 S₁₁"];
  const rows=["m","diff","min","mae"];
  values.classList.toggle("comparing",!!comparison);
  $("readings-label").textContent=comparison?"频点对比":"频点读数";
  for (const [i,row] of rows.entries()) {
    $(row+"-label").textContent=labels[i];
    $(row+"-value").replaceChildren();
    $(row+"-value").title="";
  }
  $("sim").replaceChildren();
  $("sim").title="";
  if(!p) {
    $("frequency").replaceChildren();
    return;
  }
  reading("sim",fmt(p.s11_db),"dB");
  $("sim").title=impedance(p)+" Ω · VSWR "+fmt(p.vswr)+" · S₁₁ 相位 "+phase(p);
  if(comparison) {
    const db=comparison.at(p.mhz);
    if (Number.isFinite(db)) {
      reading("m-value",fmt(db),"dB");
      reading("diff-value",fmt(p.s11_db-db),"dB");
    }
    $("m-value").title=emSource($("measured"),"title");
    if (!Number.isFinite(db)) $("m-value").title="超出 实测频率范围";
    const {sim,meas,count,mae}=comparison;
    reading("min-value",String(mhz(sim.mhz-meas.mhz)).replace("-","−"),"MHz");
    $("min-value").title="仿真 "+mhz(sim.mhz)+" MHz，实测 "+mhz(meas.mhz)+" MHz。按共同频段内的仿真采样点比较。";
    reading("mae-value",fmt(mae),"dB");
    $("mae-value").title=count+" 个共同频点，实测曲线按 dB 线性插值";
  } else {
    const best=report.samples[report.min_s11_index];
    reading("m-value",impedance(p),"Ω");
    reading("diff-value",fmt(p.vswr),"");
    reading("min-value",String(mhz(best.mhz)),"MHz");
    reading("mae-value",fmt(best.s11_db),"dB");
  }
  $("m-value").classList.toggle("compact",!comparison && impedance(p).length>13);
}

function syncBoard(valid) {
  const p=read();
  const adaptive=running?.action==="adaptive";
  precision.sync(valid&&!running?report:null,busy,adaptive);
  monitor.update(valid&&!running?report:null);
  $("fields").hidden=!!running;
  const sub=p.substrate;
  const f=p.fabrication,dielectrics=f?.dielectrics;
  const layered=!!dielectrics?.length;
  $("er").closest("label").hidden=$("loss_tangent").closest("label").hidden=layered;
  $("core-info").hidden=$("process-info").hidden=!layered;
  $("core-info").querySelector("output").textContent=(dielectrics?.length||0)+" 层 · "+sub.thickness_mm+" mm";
  const coating=f?.top_mask&&f?.bottom_mask?"双面阻焊":f?.top_mask?"顶面阻焊":f?.bottom_mask?"底面阻焊":"无阻焊";
  const process=(f?.copper?"铜 "+f.copper.thickness_um+" µm":"理想导体")+" · "+coating;
  $("process-info").querySelector("output").textContent=$("process-info").title=process;
  $("stack-open").title=process;
  $("size").textContent=+sub.width_mm.toFixed(3)+" × "+(+sub.height_mm.toFixed(3))+" mm";
  const variant=window.exampleVariant(reference,p);
  const changed=!!variant?.changes.length;
  $("pcb-badge").textContent=variant?.title||"PCB";
  $("pcb-badge").classList.toggle("changed",changed);
  $("pcb-badge").title=changed ? "与示例不同的参数有 "+variant.changes.join("、")
    : variant ? "四层贴片仿真示例，无实测对照" : "自定义 PCB 模型";
  board.update(p,false,variant?reference.viewport_mm:null);
  $("layer-count").textContent=board.layers.length+" 层"+(p.environment?.length?" · "+p.environment.length+" 个环境体":"");
  $("stack-open").disabled=$("coax-open").disabled=$("components-open").disabled=busy;
  $("coax-open").classList.toggle("enabled",!!p.coax);
  $("coax-open").title=p.coax?"TEM 同轴 · 从仪器端去嵌 "+p.coax.deembed_mm+" mm":"板端直连，点击配置同轴馈线";
  $("components-open").textContent="贴片 · "+(p.components?.length||0);
  $("components-open").classList.toggle("enabled",!!p.components?.length);
  $("view-feed").hidden=!p.coax;
  $("view-feed").disabled=busy||!valid||!planes;
  $("view-feed").title=valid&&planes?"对比所选参考面、仪器端与板端的 S₁₁ 和相位":"需要带同轴端面数据的有效结果";
  $("port_width_mm").disabled=busy||$("port-mode").value==="point";
  const lowest=p.mesh==="preview";
  $("converge").disabled=busy||lowest;
  $("converge").querySelector("span").textContent=lowest?"需标准及以上":"检查网格收敛";
  $("converge").title=lowest?"预览是最粗网格，没有更粗的网格可供对比":
    "对同一模型依次运行"+(p.mesh==="ultra"?"精细和超精细":p.mesh==="fine"?"标准和精细":"预览和标准")+"两档网格。时域衰减不代表网格收敛。";
  $("view-mesh").disabled=busy||!valid||!report?.convergence;
  $("view-point").disabled=busy||!valid;
  $("diagnostics-open").disabled=busy||!valid;
  $("view-mesh").title=$("view-mesh").disabled?"请先检查网格收敛":"对比"+pairCount(report.convergence)+"网格，独立于实测曲线";
  $("pending-pcb").hidden=valid&&!running;
  $("curve").inert=!$("pending-pcb").hidden;
  $("progress").hidden=!running||adaptive;
  if (!valid||running) {
    pcbReadout(null);
    if(!running) {
      const failed=!valid&&canSettle(valid);
      $("progress-message").textContent=validation||(failed?passiveFailure.message:"请运行仿真以查看当前模型的频率响应");
      $("elapsed").textContent=failed?"若端口响应衰减较慢，可以延长时窗并重新计算。":"全波求解可能需要数分钟，可随时停止";
    }
  } else if (marker) displayMarker(marker);
  if(valid&&!running) {
    const c=report.convergence;
    const passes=report.adaptive?.passes;
    const duration=passes?.length?"共 "+fmt(passes.reduce((sum,p)=>sum+p.elapsed_s,0),1)+" s":Number.isFinite(c?.coarse_elapsed_s)?
      "两档共 "+fmt(report.elapsed_s+c.coarse_elapsed_s,1)+" s":fmt(report.elapsed_s,1)+" s";
    const details=[report.samples.length+" 个频点",meshNames[p.mesh]+"网格 "+report.grid.join(" × "),report.steps+" 步"];
    const description=document.createElement("span");
    description.textContent=details.join("  ·  ")+"  ·  ";
    $("detail").replaceChildren(description,duration);
    $("detail").title=$("detail").textContent+" · "+(report.converged?"端口响应已衰减":"端口响应未充分衰减")
      +tailSummary(report)+(report.observation?
        "\n时窗 "+report.observation.nominal_steps+" → "+report.steps+" 步，允许上限 "+report.observation.limit_steps+" 步":"")+
      (report.discretization?"\n"+gridInfo(p.mesh,report.grid,report.discretization):"");
  } else $("detail").textContent=$("detail").title="";
}

function sync() {
  const valid=current();
  $("version").textContent=valid?
    (pcb()?"场解 ":"EMCraft ")+report.version+(report.postprocess_version?" · 后处理 "+report.postprocess_version:""):"EMCraft";
  host?.postMessage({action:"dirty",value:dirty()});
  for (const el of [...actions,...inputs,$("undo")]) el.disabled=busy;
  $("settle").hidden=$("settle-note").hidden=!!running||!canSettle(valid);
  $("settle").disabled=busy||$("settle").hidden;
  $("export").disabled=busy||!valid||(pcb()&&!report.converged);
  $("export").title=pcb()&&valid&&!report.converged?"端口响应未充分衰减，不能导出":
    pcb()&&valid&&report.convergence?.passed===false?"收敛检查未通过，仅导出所选网格单次结果 ⌘E":"导出 Touchstone 单端口数据 ⌘E";
  if(pcb()&&valid&&planes&&report.converged) $("export").title+=" · "+planes.selected;
  $("undo").hidden=pcb()||!beforeTune||!valid;
  solveButton.hidden=!!running;
  $("stop").hidden=!running;
  $("cover").hidden=pcb()||valid;
  $("results").inert=!pcb()&&!valid;
  if(pcb()) return syncBoard(valid);
  monitor.update(null);
  values.hidden=false;
  $("mesh-values").hidden=$("feed-values").hidden=true;
  $("connector-label").hidden=$("board-label").hidden=true;
  $("coarse-label").hidden=true;
  $("curve").inert=false;
  $("measured").hidden=true;
  $("readings-label").textContent="频点读数";
  $("dimension").textContent=(+$("length_mm").valueAsNumber.toPrecision(6)||"—")+" mm";
  if (!valid) $("cover").firstElementChild.textContent=busy?"求解中…":validation||"参数已变更，请重新运行仿真";
  $("detail").textContent=valid ? report.samples.length+" 个频点  ·  "+report.segments+" 段":"";
}
function show(data,example=false,next="point",focus) {
  report=data;
  passiveFailure=null;
  preview=example;
  put(data.project);
  monitor.update(pcb()?data:null,next==="fields"?"far":"board");
  comparison=pcb()?window.compareExample(reference,report):null;
  planes=pcb()?window.feedTraces(report):null;
  drawSweep(next==="point"&&planes?"feed":next,focus);
  if(!pcb()) {
    const best=data.samples[data.min_s11_index];
    $("detail").title="采样点最低 S₁₁ "+fmt(best.s11_db)+" dB @ "+mhz(best.mhz)+" MHz。目标频点粗细网格阻抗差 "+fmt(data.target_mesh_delta_ohm)+" Ω";
  }
  if(next==="fields") resultStatus("电磁场分析完成");
  else resultStatus();
}
function check() {
  if(!validPort())
    throw new Error("端口宽度应为 0.1 至 10 mm");
  for (const input of fields()) {
    if (!input.checkValidity()) {
      const label=input.closest("label")?.firstChild;
      throw new Error((label?emSource(label):"工程名称")+" 数值无效");
    }
  }
}
async function solve(text,action="solve") {
  const response=await request(action,text);
  return response.cancelled||!response.text?null:JSON.parse(response.text);
}
async function example() {
  if(!reference) reference=await solve("","pcbExample");
  return reference;
}
async function reuseBoard(p,focus) {
  const data=await solve(serialize(p),"replane");
  if(!data) return false;
  if(!sameModel(p,data.project)) throw Error("返回的参考面与当前工程不匹配");
  show(data,false,"point",focus);
  resultStatus("已复用板端结果 · "+(planes?planes.selected:"板端直连"));
  return true;
}
async function loadProject(text,builtin=false) {
  if (isBoard(JSON.parse(text))) {
    const verified=await solve(text,"validate");
    try {await example();} catch { /* Custom projects remain usable without the reference package. */ }
    if (sameModel(verified,reference?.project)) show({...reference,project:verified},true);
    else if (!verified.coax||!await reuseBoard(verified)) {
      report=null;marker=null;comparison=null;preview=false;planes=null;view="point";passiveFailure=null;
      put(verified);status("已载入工程，等待仿真");
    }
    board.update(verified,true);
  } else {
    show(await solve(text));
    pattern.reset();
  }
  setExampleName(builtin?project.name:null);
  if(!builtin) $("name").value=project.name;
  document.querySelector(".controls").scrollTop=0;
  saved=read();beforeTune=null;
}

function startRun(action) {
  $("progress").removeAttribute("value");
  $("stop").disabled=false;
  const extending=action==="settle";
  const adaptive=action==="adaptive";
  if(adaptive) precision.progress({fraction:0,pass:1});
  const fieldRun=adaptive||action==="fields"||extending&&(current()?report.fields:passiveFailure?.fields);
  $("progress-message").textContent=extending?"延长时窗 · 正在重新计算":
    adaptive?"正在建立初始网格":action==="converge"?"正在检查相邻网格":fieldRun?"电磁场分析 · 正在计算":"正在运行全波仿真";
  const start=performance.now();
  const tick=()=>{
    const seconds=Math.floor((performance.now()-start)/1000);
    $("elapsed").textContent=(extending?"激励不变，时窗最长 3 倍  ·  ":fieldRun?"目标频点 "+$("port-target").value+" MHz  ·  ":"")+"已用时 "+Math.floor(seconds/60).toString().padStart(2,"0")+":"+
      (seconds%60).toString().padStart(2,"0")+"  ·  可随时停止";
  };
  tick();
  running={action,timer:setInterval(tick,500)};
  status(extending?"正在延长时窗 · 单档重新计算":adaptive?"正在运行自适应求解":fieldRun?"电磁场分析 · 求解中":"求解中",extending);
}
window.emcraftProgress=event=>{
  if (!running || $("stop").disabled) return;
  const {fraction,message}=event;
  if (Number.isFinite(fraction)) $("progress").value=fraction;
  if(running.action==="adaptive") precision.progress(event);
  $("progress-message").textContent=message||"正在运行全波仿真";
};
$("stop").onclick=async()=>{
  if (!running) return;
  $("stop").disabled=true;
  $("progress-message").textContent="正在停止…";
  try { await request("cancel"); }
  catch (error) { status(error.message,true);$("stop").disabled=false; }
};
function discard() {return !dirty() || confirm(emT("放弃当前工程未保存的更改？"));}
async function run(action,text,builtin=false) {
  if (document.querySelector("dialog[open]")) {
    if(action==="file") pending=text;
    return;
  }
  if(action==="converge"&&(!pcb()||$("mesh").value==="preview")) return;
  if((action==="fields"||action==="adaptive")&&!pcb()) return;
  if(action==="settle"&&!canSettle(current())) return;
  if (busy) {
    if (action==="file") pending=text;
    return;
  }
  if ((action==="dipole"&&!pcb())||(action==="pcb"&&pcb())) return;
  if (["file","new","open","dipole","pcb","restore"].includes(action) && !discard()) return;
  const p=read();
  validation="";
  if (["solve","settle","converge","fields","adaptive","save","tune"].includes(action)) {
    try {check();} catch (e) {validation=e.message;sync();status(e.message,true);return;}
  }
  busy=true;
  if(pcb()&&["solve","settle","converge","fields","adaptive"].includes(action)) startRun(action);
  sync();
  try {
    switch (action) {
      case "pcb":
      case "restore":
        show(await example(),true);
        setExampleName(report.project.name);
        board.update(report.project,true);
        saved=read();beforeTune=null;
        document.querySelector(".controls").scrollTop=0;
        break;
      case "dipole": await loadProject(serialize(initial),true);break;
      case "new":
        if (pcb()) {
          const q=(await example()).project;
          await loadProject(serialize({...q,name:emT("未命名 PCB 天线")}));
        } else await loadProject(serialize({...initial,name:emT("未命名偶极子")}));
        break;
      case "open": {
        const file=await request("open");
        if (!file.cancelled) await loadProject(file.text);
        break;
      }
      case "file": await loadProject(text,builtin);break;
      case "save": {
        if (pcb()) await solve(serialize(p),"validate");
        else if (!current()) show(await solve(serialize(p)));
        const response=await request("save",serialize(read())+"\n",p.name);
        if (!response.cancelled) {
          saved=read();status(()=>emT("已保存 ")+response.name);
        }
        break;
      }
      case "export": {
        if (!current()) throw new Error("请先用当前参数运行仿真");
        if (pcb()&&!report.converged) throw new Error("端口响应未充分衰减，不能导出");
        const file=await request("export",report.touchstone,p.name);
        if (!file.cancelled) {
          if(report.convergence?.passed===false) {
            const note=meshStatus(report.convergence);
            status(()=>emT("已导出单次结果 ")+file.name+" · "+emT(note),true);
          } else status(()=>emT("已导出 ")+file.name);
        }
        break;
      }
      case "adaptive":
      case "fields":
      case "settle":
      case "converge":
      case "solve": {
        const task=action==="settle"&&(current()?report.fields:passiveFailure?.fields)?"settle-fields":action;
        const data=await solve(serialize(p),task);
        const fieldsRequested=["fields","settle-fields","adaptive"].includes(task);
        if(data&&task==="adaptive"&&!data.adaptive?.passes?.length) throw Error("自适应求解未返回迭代记录");
        if(data&&fieldsRequested&&
           (!sameModel(p,data.project)||!Number.isFinite(data.fields?.mhz)||Math.abs(data.fields.mhz-p.target_mhz)>1e-9))
          throw Error("电磁场结果与当前工程或目标频点不匹配");
        if(data&&action==="settle"&&(!sameModel(p,data.project)||data.convergence))
          throw Error("延长时窗返回的单档结果与当前工程不匹配");
        if(data) show(data,false,action==="converge"?"mesh":fieldsRequested?"fields":"point");
        else status(current()?"已停止 · 保留原结果":"已停止求解",true);
        break;
      }
      case "tune": {
        const result=await solve(serialize(p),"tune");
        show(result);
        if (Math.abs(result.project.length_mm-p.length_mm)>1e-7) {
          beforeTune=p;
          status("调谐完成  "+fmt(p.length_mm,4)+" → "+fmt(result.project.length_mm,4)+" mm，目标频点电抗约为零");
        } else status("目标频点电抗已接近零");
        break;
      }
      case "undo":
        if (beforeTune) { show(await solve(serialize(beforeTune))); beforeTune=null;status("已恢复调谐前尺寸"); }
        break;
    }
  } catch (e) {
    validation=e.message;status(e.message,true);
    if((action==="solve"||action==="fields")&&pcb()) {
      passiveFailure=e.message.includes("未得到无源端口解")?{project:p,message:e.message,fields:action==="fields"}:null;
      if(passiveFailure&&!current()) status("普通求解未得到无源端口解",true);
    }
    if (action==="open"||action==="file") alert(emT(e.message));
  } finally {
    busy=false;
    if (running) {clearInterval(running.timer);running=null;}
    sync();
    if (pending!==null) {
      const file=pending;pending=null;run("file",file);
    }
  }
}
window.emcraftCommand=action=>{run(action);};
window.emcraftOpen=text=>{run("file",text);};
for (const b of actions) b.addEventListener("click",()=>run(b.dataset.command));
function changed() {
  validation="";beforeTune=null;sync();
  if (!current()) status("参数有改动，请重新仿真",true);
  else resultStatus();
}
for (const input of inputs) {
  input.addEventListener("input",changed);
  input.addEventListener("keydown",e=>{
    if(e.key==="Enter"&&!e.isComposing&&input.tagName!=="SELECT") run("solve");
  });
}
for(const key of ["mesh","point","feed"]) $("view-"+key).onclick=()=>{
  monitor.board();
  drawSweep(key,marker?.mhz);
};
$("layer-rows").addEventListener("click",e=>{if(e.target.closest("button")) monitor.board();});
window.createFeedEditors(board,read,async (p,key)=>{
  if(sameModel(p,read())) return;
  check();
  const verified=await solve(serialize(p),"validate");
  if(key==="coax"&&await reuseBoard(verified,marker?.mhz)) {
    validation="";
    sync();
    return;
  }
  put(verified);
  changed();
  if(!current()) status(key==="coax"?"未找到匹配的板端结果，请运行仿真":"贴片装配已变更，请重新运行仿真",true);
});
window.createStack(board,read,async p=>{
  check();
  const verified=await solve(serialize(p),"validate");
  put(verified);
  changed();
});
const precision=window.createPrecision({
  read,run,request,currentReport:()=>current()?report:null,
  apply:async p=>{
    check();
    if(sameModel(p,read())) return;
    const verified=await solve(serialize(p),"validate");
    if(!sameModel(verified,p)) throw Error("精度设置与返回的工程不匹配");
    put(verified);
    changed();
  },
  assessed:assessment=>{
    // The built-in example remains immutable when the user loads a reference.
    report={...report,assessment};
    sync();
  }
});
$("diagnostics-open").onclick=openDiagnostics;
$("diagnostics-close").onclick=()=>$("diagnostics").close();
// Native file-open events may arrive while a dynamically mounted dialog is open.
document.addEventListener("close",event=>{
  if(event.target instanceof HTMLDialogElement && pending!==null && !document.querySelector("dialog[open]")) {
    const file=pending;pending=null;run("file",file);
  }
},true);
$("undo").addEventListener("click",()=>run("undo"));
$("reset").addEventListener("click",pattern.reset);
put(initial);saved=read();
run("file",serialize(saved),true);
