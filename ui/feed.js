"use strict";

// Dialog values remain local until validation succeeds. Disabled direct-feed
// fields are never serialized, so old projects retain a board-only port.
window.createFeedEditors = function(board, read, apply) {
  const field=(el,name)=>el.querySelector('[name="'+name+'"]');
  const list=$("component-list"), coax=$("coax-fields");
  const defaults={length_mm:100,inner_diameter_mm:0.5,shield_inner_diameter_mm:1.674,
    er:2.1,loss_db_per_m:1,deembed_mm:0};

  function editor(id,prepare,draft) {
    const dialog=$(id), form=dialog.querySelector("form"), error=$(id+"-error");
    $(id+"-open").onclick=()=>{
      error.textContent="";
      prepare(read());
      dialog.showModal();
      dialog.querySelector(".stack-scroll").scrollTop=0;
    };
    $(id+"-cancel").onclick=$(id+"-close").onclick=()=>dialog.close();
    dialog.oncancel=e=>{if(form.inert) e.preventDefault();};
    form.oninput=()=>{error.textContent="";};
    form.onsubmit=async e=>{
      e.preventDefault();
      if(form.inert) return;
      form.inert=true;
      try {
        const p=read();
        const value=draft();
        if(value==null) delete p[id];
        else p[id]=value;
        await apply(p,id);
        dialog.close();
      } catch(err) {error.textContent=err.message;}
      finally {form.inert=false;}
    };
  }

  const state=$("deembed-status"),hint=emSource(state.firstChild);
  function vnaStatus(message,style="") {
    state.className=style;
    if(typeof message==="function") emLabel(state,message);
    else state.textContent=message;
    state.scrollTop=0;
  }
  function diagram() {
    vnaStatus(hint);
    const length=field(coax,"length_mm").valueAsNumber;
    const deembed=field(coax,"deembed_mm").valueAsNumber;
    const valid=length>=0&&deembed>=0&&deembed<=length;
    const remaining=length-deembed;
    const mm=n=>Number(n.toPrecision(8))+" mm";
    $("coax-remaining").textContent=valid?"保留 "+mm(remaining):"去嵌距离须在 0 和馈线长度之间";
    $("coax-removed").textContent=valid?"去嵌 "+mm(deembed):"";
    const ratio=valid&&length>0?remaining/length:0.5;
    $("coax-line").style.setProperty("--plane",ratio*100+"%");
    $("coax-line").classList.toggle("invalid",!valid);
  }
  function useCoax(enabled) {
    coax.hidden=coax.disabled=!enabled;
    $("direct-note").hidden=enabled;
    $("coax-direct").setAttribute("aria-pressed",String(!enabled));
    $("coax-tem").setAttribute("aria-pressed",String(enabled));
    $("coax-error").textContent="";
    diagram();
  }
  $("coax-direct").onclick=()=>useCoax(false);
  $("coax-tem").onclick=()=>useCoax(true);
  coax.oninput=diagram;
  function lineDraft() {
    if(coax.disabled) return null;
    const line=Object.fromEntries(Object.keys(defaults).map(k=>[k,field(coax,k).valueAsNumber]));
    if(line.length_mm<0||line.deembed_mm>line.length_mm) throw Error("去嵌距离须在 0 和馈线长度之间");
    if(line.inner_diameter_mm<=0||line.inner_diameter_mm>=line.shield_inner_diameter_mm)
      throw Error("内导体直径须大于 0 且小于屏蔽层内径");
    return line;
  }
  editor("coax",p=>{
    for(const k of Object.keys(defaults)) field(coax,k).value=(p.coax||defaults)[k];
    useCoax(!!p.coax);
  },lineDraft);
  // The instrument file uses its own reference impedance. Never apply this
  // draft to the PCB project or send the simulated Touchstone to this path.
  $("deembed").onclick=async()=>{
    const form=coax.form;
    if(coax.disabled||form.inert||!form.reportValidity()) return;
    $("coax-error").textContent="";
    try {
      const line=lineDraft();
      vnaStatus("正在处理实测文件…","active");
      form.inert=true;
      const reply=await request("deembed",JSON.stringify(line));
      if(reply.cancelled) vnaStatus("已取消，未另存文件。");
      else vnaStatus(()=>[emT("已另存为 ")+reply.name,emT(reply.text)].filter(Boolean).join(" · "),"active");
    } catch(err) {
      vnaStatus(err.message,"warn");
    } finally {
      form.inert=false;
      state.scrollIntoView({block:"nearest"});
    }
  };

  function refresh() {
    $("add-component").disabled=list.childElementCount>=128;
    $("components-error").textContent="";
  }
  function append(part) {
    const row=$("component").content.firstElementChild.cloneNode(true);
    for(const key of ["name","r_ohm","l_nh","c_pf"]) field(row,key).value=part[key];
    const depth=field(row,"depth_mm"), axis=field(row,"axis");
    for(const l of board.layers) {
      const option=new Option(l.name+" · "+l.depth_mm+" mm",l.depth_mm);
      option.translate=!!l.rectangular;
      depth.add(option);
    }
    depth.value=String(part.depth_mm);
    axis.value=part.a_mm[1]===part.b_mm[1]?"x":"y";
    for (const [index,k] of ["x","y"].entries()) {
      field(row,"a"+k).value=part.a_mm[index];
      field(row,"b"+k).value=part.b_mm[index];
    }
    // The transverse coordinate is shared. Keep the second pad in sync
    // rather than asking the user to repeat a high-precision coordinate.
    function align() {
      for(const k of ["x","y"]) {
        const b=field(row,"b"+k);
        b.readOnly=k!==axis.value;
        if(b.readOnly) b.value=field(row,"a"+k).value;
      }
    }
    align();
    row.oninput=align;
    axis.onchange=align;
    row.querySelector("button").onclick=()=>{row.remove();refresh();};
    list.append(row);
    refresh();
    return row;
  }
  $("add-component").onclick=()=>{
    const names=Array.from(list.children,row=>field(row,"name").value);
    let index=1;
    while(names.includes("Z"+index)) index++;
    const row=append({name:"Z"+index,depth_mm:board.layers[0].depth_mm,
      a_mm:["",""],b_mm:["",""],r_ohm:0,l_nh:0,c_pf:0});
    field(row,"name").select();
    row.scrollIntoView({block:"nearest"});
  };
  editor("components",p=>{
    list.replaceChildren();
    for(const part of p.components||[]) append(part);
    refresh();
  },()=>Array.from(list.children,row=>{
    const value=k=>field(row,k).valueAsNumber;
    const a_mm=[value("ax"),value("ay")], b_mm=[value("bx"),value("by")];
    const name=field(row,"name").value.trim();
    if(a_mm[0]===b_mm[0]&&a_mm[1]===b_mm[1]) throw Error(name+" 的两个焊盘中心不能重合");
    return {name,depth_mm:Number(field(row,"depth_mm").value),a_mm,b_mm,
      r_ohm:value("r_ohm"),l_nh:value("l_nh"),c_pf:value("c_pf")};
  }));
};

// Plane data are solver outputs. Keep complex phase and the off-grid target
// paired with their own frequency, independently of the measurement trace.
window.feedTraces = function(report) {
  const {feed_planes:feed,project:{coax}}=report;
  if(!feed||!coax) return null;
  function plane(key) {
    const target=feed[key+"_target"];
    const trace=feed[key+"_samples"].filter(p=>Math.abs(p.mhz-target.mhz)>1e-10);
    trace.push(target);
    trace.sort((a,b)=>a.mhz-b.mhz);
    const byFrequency=new Map(trace.map(p=>[p.mhz,p]));
    return {trace,at:mhz=>byFrequency.get(mhz)};
  }
  const board=plane("board"),connector=plane("connector");
  const atBoard=coax.deembed_mm===coax.length_mm, atConnector=coax.deembed_mm===0;
  const selected=atBoard&&atConnector?"板端 = 仪器端":atBoard?"板端":atConnector?"仪器端":"去嵌 "+coax.deembed_mm+" mm";
  const traces=[];
  if(!atBoard) traces.push({...board,color:"compare",symbol:"diamond"});
  if(!atConnector) traces.push({...connector,color:"good",symbol:"square",dashed:true});
  return {board,connector,selected,atBoard,atConnector,traces};
};
