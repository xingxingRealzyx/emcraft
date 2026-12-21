"use strict";

// View the solver's assessment as reported. Only the empty state uses local
// labels and limits. A convergence setting never changes an acceptance limit.
window.createPrecision = function ({read, currentReport, apply, run, request, assessed}) {
  const dialog=$("precision"), form=$("precision-form"), inputs=form.elements;
  const tabs=dialog.querySelectorAll(".selector button");
  const emptyItems=[
    ["同模态谐振频率偏差",1,"%"],["工作带 S₁₁ 平均绝对误差",1.5,"dB"],
    ["网格最大复数 |ΔS₁₁|",0.02,""],["目标峰值增益误差",0.5,"dB"],
    ["辐射效率绝对误差",5,"个百分点"],["方向图均方根误差",3,"%"],["功率平衡误差",1,"%"]
  ].map(([label,limit,unit])=>({label,limit,unit,status:"unverified"}));
  const states={pass:"达标",fail:"未通过",unverified:"未验证"};
  const state=value=>value==="pass"||value==="fail"?value:"unverified";
  const total=a=>a?.kind==="simulation"&&a.status==="pass"?"unverified":state(a?.status);
  const text=(id,value)=>$(id).textContent=value;
  const value=(v,unit="",digits=5)=>Number.isFinite(v)?
    String(+v.toPrecision(digits)).replace("-","−")+(unit&&unit!=="%"?" ":"")+unit:"—";
  const vector=(v,separator=" / ")=>Array.isArray(v)?v.join(separator):"—";
  const fixed=(v,n,unit="")=>Number.isFinite(v)?fmt(v,n)+(unit?" "+unit:""):"—";
  let baseline, legacy, waiting=false;

  function updateBand() {
    const p=read(),full=inputs.full_band.checked;
    for(const key of ["band_start","band_stop"]) {
      const input=inputs[key];
      input.min=p.start_mhz;
      input.max=p.stop_mhz;
      input.disabled=full;
      if(full) input.value=key==="band_start"?p.start_mhz:p.stop_mhz;
    }
  }
  function initialize(settings) {
    const p=read();
    legacy=!settings;
    inputs.conformal.checked=settings?.conformal??!legacy;
    inputs.coupled_port.checked=settings?.coupled_port??!legacy;
    inputs.passes.value=settings?.passes??3;
    inputs.refine_pct.value=settings?.refine_pct??6;
    inputs.delta_s.value=settings?.delta_s??.02;
    inputs.full_band.checked=!settings?.band_mhz;
    inputs.band_start.value=settings?.band_mhz?.[0]??p.start_mhz;
    inputs.band_stop.value=settings?.band_mhz?.[1]??p.stop_mhz;
    updateBand();
    updateHint();
  }
  function draft() {
    const precision={conformal:inputs.conformal.checked,coupled_port:inputs.coupled_port.checked,
      passes:inputs.passes.valueAsNumber,refine_pct:inputs.refine_pct.valueAsNumber,delta_s:inputs.delta_s.valueAsNumber};
    if(!inputs.full_band.checked) precision.band_mhz=[inputs.band_start.valueAsNumber,inputs.band_stop.valueAsNumber];
    return precision;
  }
  function original(s) {
    return legacy&&!s.conformal&&!s.coupled_port&&s.passes===3&&s.refine_pct===6&&s.delta_s===.02&&!s.band_mhz;
  }
  function updateHint() {
    text("precision-error","");
    const p=read(),s=draft();
    text("precision-origin",original(s)?(p.precision?"应用后恢复原版设置":"当前沿用原工程设置"):"");
    text("coupled-width",p.port_width_mm>0?"沿端口宽度联合求解，当前宽度为 "+p.port_width_mm+" mm。":
      "当前为点端口。要模拟实际宽度，请先在工作台指定端口宽度。");
    const mode=s.coupled_port?(p.port_width_mm?"真实宽端口":"单点耦合端口"):"原版端口";
    text("precision-hint","应用设置会更新工程。自适应求解将使用"+mode+"，应用当前设置并多次计算，可随时停止。");
    $("adaptive").title="使用"+mode+"，"+(s.conformal?"开启":"关闭")+"共形处理";
  }
  function validate() {
    for(const [name,message] of [["passes","最多求解次数须为 2 至 6 的整数。"],
        ["refine_pct","每轴新增网格线上限为 1% 至 20%。"],["delta_s","复数 ΔS₁₁ 收敛阈值为 0.001 至 0.1。"]]) {
      if(!inputs[name].checkValidity()) { inputs[name].focus(); throw Error(message); }
    }
    const s=draft();
    if(s.band_mhz) {
      const p=read(),[lo,hi]=s.band_mhz;
      let points=0;
      for(let i=0;i<p.points&&i<1001;i++) {
        const f=p.start_mhz+i*(p.stop_mhz-p.start_mhz)/(p.points-1);
        if(f>=lo-1e-9&&f<=hi+1e-9) points++;
      }
      if(!inputs.band_start.checkValidity()||!inputs.band_stop.checkValidity()||points<3) {
        inputs.band_start.focus();
        throw Error("工作频段须位于扫描范围内，且至少覆盖三个采样频点。");
      }
    }
    return s;
  }
  function lock(on) {
    waiting=on;
    dialog.inert=on;
    dialog.setAttribute("aria-busy",String(on));
  }
  async function submit(adaptive) {
    if(waiting||form.hidden) return;
    text("precision-error","");
    try {
      const s=validate();
      const p=read();
      // Restoring legacy settings omits precision. Adaptive jobs always
      // supply explicit flags, even if both features are unchecked.
      if(!adaptive&&original(s)) delete p.precision;
      else p.precision=s;
      lock(true);
      await apply(p);
      dialog.close();
      if(adaptive) run("adaptive");
    } catch(error) {
      text("precision-error",error.message);
    } finally { lock(false); }
  }
  form.oninput=event=>{
    if(event.target===inputs.full_band) updateBand();
    updateHint();
  };
  form.onsubmit=event=>{event.preventDefault();submit(false);};
  $("adaptive").onclick=()=>submit(true);
  $("precision-reset").onclick=()=>initialize(null);

  function complex(v,unit) {
    if(!Array.isArray(v)||v.length!==2||!v.every(Number.isFinite)) return "—";
    return value(v[0],"",4)+(v[1]<0?" − j":" + j")+value(Math.abs(v[1]),unit,4);
  }
  function tableValues(id,data) {
    const list=$(id);
    list.replaceChildren();
    for(const [label,reading,hint] of data) {
      const name=document.createElement("dt"),entry=document.createElement("dd");
      name.textContent=label;
      entry.textContent=reading;
      name.title=entry.title=hint?reading+" · "+hint:reading;
      list.append(name,entry);
    }
  }
  function port(report) {
    const rf=report?.rf||{},c=report?.discretization?.conformal||{};
    text("rf-plane",report?"目标频点 "+value(report.project.target_mhz,"MHz",10)+" · 板端":"暂无有效结果");
    const normalized="目标频点板端入射功率归一为 1 W";
    tableValues("rf-values",[
      ["接受功率",fixed(rf.accepted_w,3,"W"),normalized],
      ["时域峰值接受功率",value(rf.peak_accepted_w,"W"),"时域脉冲峰值，净能量 "+value(rf.net_energy_pj,"pJ")],
      ["入射功率",fixed(rf.forward_w,3,"W"),normalized],["反射功率",fixed(rf.reflected_w,3,"W"),normalized],
      ["端口电压",complex(rf.voltage_v,"V"),normalized],["端口电流",complex(rf.current_a,"A"),normalized],
      ["磁场环路电流",complex(rf.h_loop_a,"A"),normalized],
      ["独立校验 |ΔS₁₁|",value(rf.independent_s11_delta),"全带最大差 "+value(rf.max_independent_s11_delta)],
      ["激励残差",value(rf.source_residual)],["全带最大残差",value(rf.max_source_residual)]
    ]);
    tableValues("conformal-values",[
      ["修正边数 X / Y / Z",vector(c.cut_edges_xyz)],["连通保护边数",c.retained_pec_edges??"—"],
      ["已处理窄缝截线数",c.slot_edges??"—"],["铜宽修正边数",c.foil_width_edges??"—"],
      ["最小开口比例",value(c.min_open_fraction)],["最大覆盖长度",value(c.max_covered_length_mm,"mm")]
    ]);
  }
  function iterations(report) {
    const a=report?.adaptive,passes=a?.passes||[],limit=a?.delta_s_limit;
    text("iteration-count",passes.length?"共 "+passes.length+" 次求解":"自适应求解");
    text("iteration-limit",Number.isFinite(limit)?"全频段收敛阈值 · 复数 ΔS₁₁ ≤ "+limit:"");
    $("iteration-summary").dataset.status=!passes.length?"unverified":a.converged?"pass":"fail";
    text("iteration-outcome",!passes.length?"暂无迭代记录":a.converged?"已达到收敛阈值":"未达到收敛条件");
    text("iteration-reason",a?.stop_reason||"请在求解设置中启动自适应求解。");
    const rows=$("iteration-rows");
    rows.replaceChildren();
    for(const p of passes) {
      const row=rows.insertRow();
      row.title=[p.steps+" 步",p.short_window?"功率复核 · 首次 "+p.short_window.steps+" 步，收支差 "+value(p.short_window.power_error_pct,"%")+"，完整时窗 "+value(p.power_error_pct,"%"):"",
        p.geometry_ok?"几何检查通过":"几何检查未通过",
        p.temporal_ok==null?"":p.temporal_ok?"时域已衰减":"时域未充分衰减",
        "最大同频差 "+value(p.max_delta_db,"dB"),"最低点频差 "+value(p.delta_mhz,"MHz")].filter(Boolean).join(" · ");
      for(const entry of ["第 "+p.pass+" 次",vector(p.grid," × "),vector(p.added),value(p.max_delta_s),
                           fixed(p.tail_db,1,"dB"),fixed(p.elapsed_s,1,"s")]) row.insertCell().textContent=entry;
      row.cells[3].dataset.status=!Number.isFinite(p.max_delta_s)?"unverified":p.max_delta_s<=limit?"pass":"fail";
      if(p.temporal_ok===false) row.cells[4].dataset.status="fail";
    }
  }
  function acceptance(report) {
    const p=report?.project||read(),a=report?.assessment;
    const items=a?.items?.length?a.items:emptyItems;
    const rows=$("acceptance-rows"),count={pass:0,fail:0,unverified:0};
    rows.replaceChildren();
    for(const item of items) {
      const status=state(item.status),row=rows.insertRow();
      row.dataset.status=status;
      if(item.id) row.dataset.metric=item.id;
      count[status]++;
      row.insertCell().textContent=item.label;
      const measured=row.insertCell();
      measured.textContent=value(item.value,item.unit);
      measured.dataset.status=status;
      row.insertCell().textContent="≤ "+value(item.limit,item.unit);
      const badge=document.createElement("b");
      badge.textContent=states[status];badge.dataset.status=status;
      row.insertCell().append(badge);
      emLabel(row,()=>[item.label,Number.isFinite(item.value)?item.value+" "+(item.unit||""):"",item.detail].filter(Boolean).map(emT).join(" · "),"title");
    }
    const band=a?.band_mhz||p.precision?.band_mhz||[p.start_mhz,p.stop_mhz];
    text("acceptance-band","工作频段 "+value(band[0],"",10)+" 至 "+value(band[1],"MHz",10));
    text("acceptance-target","目标频点 "+value(p.target_mhz,"MHz",10));
    const kind={none:"暂无对照",published:"公开数据",measurement:"实测",simulation:"其他仿真"}[a?.kind];
    const source=()=>[emT(kind),a?.kind==="none"?null:a?.kind==="published"?emT(a.reference):a?.reference].filter(Boolean).join(" · ");
    emLabel($("acceptance-source"),()=>a?.reference&&a.kind!=="none"?source():emT("暂无对照"));
    emLabel($("acceptance-source"),source,"title");
    emLabel($("acceptance-totals"),()=>Object.keys(count).filter(k=>count[k]).map(k=>
      count[k]+(document.documentElement.lang==="en"?" ":" 项")+emT(states[k])).join(" · "));
    const status=total(a),other=a?.kind==="simulation";
    $("acceptance-summary").dataset.status=status;
    text("acceptance-outcome",!report?"未运行精度分析":other?"跨仿真对照 · 实测未验证":
      status==="pass"?"七项全部达标":status==="fail"?"精度验收未通过":"验收尚未完成");
    text("acceptance-reason",!report?"运行自适应求解后可查看网格变化和功率平衡。":
      other?"以下仅为数值对照。请使用独立测量数据完成实测验收。":
      status==="pass"?"已按当前工程与载入的参考数据逐项核对。":
      status==="fail"?"请核对未通过项、谐振模态、参考面与对照数据。":
      a?.kind==="published"?"已对照公开数据，实测验收仍需同条件的独立测量。":
      a?.kind==="measurement"&&a.matched_measurement===false?"实测条件尚未确认，当前结果仅供核查。":
      a?"当前对照数据或求解结果不足以完成全部验收。":"当前报告未包含验收记录，可载入对照。");
    emLabel($("acceptance-notes"),()=>a?.notes?.map(emT).join(" ")||emT("缺少可比较的数据时标为“未验证”。使用同一模态的 |S₁₁| 最低点计算频率偏差。"));
  }
  function page(tab) {
    for(const t of tabs) {
      const active=t.id==="precision-"+tab;
      t.setAttribute("aria-pressed",String(active));
      $(t.getAttribute("aria-controls")).hidden=!active;
    }
    $("precision-pages").scrollTop=0;
    const changed=baseline!==JSON.stringify(draft())||legacy!==!read().precision;
    const results=tab==="results";
    $("precision-apply").hidden=$("precision-reset").hidden=$("adaptive").hidden=form.hidden;
    text("precision-cancel",form.hidden?"关闭":"取消");
    text("precision-error",changed&&form.hidden?"设置尚未应用，显示原工程数据。关闭将放弃修改。":"");
    $("assessment-info").hidden=$("assess").hidden=!results;
    $("assess").disabled=changed||!currentReport();
    $("assess").title=changed?"请先应用设置":!currentReport()?"请先用当前工程运行仿真":"选择板端 .s1p 实测数据或 emcraft-reference/1 格式的 .json 对照文件";
  }
  function open(tab) {
    if(dialog.open||$("precision-open").disabled) return;
    const p=read(),report=currentReport();
    text("precision-target","PCB 天线 · "+value(p.target_mhz,"MHz",10));
    text("assessment-info","对照文件只用于验收，不参与求解。");
    initialize(p.precision);
    baseline=JSON.stringify(draft());
    text("fixture-status","");
    port(report);iterations(report);acceptance(report);
    page(tab);
    dialog.showModal();
    $("precision-"+tab).focus();
  }
  for(const tab of tabs) tab.onclick=()=>page(tab.id.slice("precision-".length));
  $("precision-open").onclick=()=>open("settings");
  $("acceptance-open").onclick=()=>open("results");
  $("precision-close").onclick=$("precision-cancel").onclick=()=>{if(!waiting) dialog.close();};
  dialog.oncancel=event=>{if(waiting) event.preventDefault();};
  $("fixture").onclick=async()=>{
    if(waiting) return;
    lock(true);
    const status=$("fixture-status");
    status.dataset.status="unverified";
    status.textContent="正在选择夹具及实测数据，完成后另存去嵌结果…";
    try {
      const reply=await request("fixture");
      status.dataset.status=reply.cancelled?"unverified":"pass";
      emLabel(status,()=>reply.cancelled?emT("已取消，未另存文件。"):emT("已另存 ")+(reply.name||reply.text||emT("去嵌结果")));
    } catch(error) {
      status.dataset.status="fail";
      status.textContent=error.message;
    } finally { lock(false); }
  };
  $("assess").onclick=async()=>{
    const report=currentReport();
    if(!report||waiting||$("assess").disabled) return;
    lock(true);
    text("precision-error","");
    text("assessment-info","正在选择 .s1p 或 .json 对照文件…");
    try {
      const reply=await request("assess",JSON.stringify(report));
      if(reply.cancelled) { text("assessment-info","已取消，保留当前验收结果。");return; }
      const a=JSON.parse(reply.text);
      if(!Array.isArray(a?.items)||a.items.length!==7) throw Error("验收报告缺少完整的七项指标。");
      if(currentReport()!==report) throw Error("工程已变更，请重新载入对照。");
      assessed(a);
      acceptance(currentReport());
      text("assessment-info","已载入对照，仅用于验收。");
      $("precision-pages").scrollTop=0;
    } catch(error) {text("precision-error",error.message);}
    finally {lock(false);}
  };
  function sync(report,busy,adaptive) {
    const badge=$("acceptance-open");
    $("precision-open").disabled=badge.disabled=busy;
    badge.hidden=!report;
    const status=total(report?.assessment);
    badge.dataset.status=status;
    badge.textContent="精度验收 · "+states[status];
    badge.title=report?.assessment?.kind==="simulation"?"跨仿真对照，实测未验证":"查看七项精度验收及对照数据";
    $("adaptive-note").hidden=$("adaptive-phase").hidden=$("adaptive-progress").hidden=!adaptive;
  }
  function progress({fraction,pass,passes}) {
    const count=passes??read().precision?.passes??3;
    text("pass-number","第 "+(pass||1)+" / "+count+" 次");
    const bars=$("adaptive-progress");
    bars.setAttribute("aria-valuenow",String(Math.round(100*(fraction||0))));
    if(bars.childElementCount!==count&&Number.isInteger(count)&&count>=2&&count<=6)
      bars.replaceChildren(...Array.from({length:count},()=>document.createElement("progress")));
    Array.from(bars.children).forEach((bar,i)=>bar.value=Math.max(0,Math.min(1,(fraction||0)*count-i)));
  }
  return {sync,progress};
};
