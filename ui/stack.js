"use strict";

// Edits live in the dialog until the solver validates the entire model.
// Layer visibility is a view preference and never changes the saved artwork.
window.createStack = function (board, read, apply) {
  const dialog=$("stack"), form=$("stack-form"), list=$("environments");
  const addDielectric=$("add-dielectric"), addMetal=$("add-pec");
  const dimensions=["xmin","ymin","zmin","xmax","ymax","zmax"];
  const field=(row,key)=>row.querySelector('[name="'+key+'"]');
  let validating=false, baseline="";
  const laminates=$("laminates");
  const mask={thickness_um:15,er:3.5,loss_tangent:0.03};
  const presets={copper:{thickness_um:35,conductivity_s_m:5.8e7},top_mask:mask,bottom_mask:mask};

  function materials(selected) {
    $("stack-layout").setAttribute("aria-pressed",String(!selected));
    $("stack-materials").setAttribute("aria-pressed",String(selected));
    $("layout-panel").hidden=selected;
    $("materials-panel").hidden=!selected;
    dialog.querySelector(".stack-scroll").scrollTop=0;
  }
  $("stack-layout").onclick=()=>materials(false);
  $("stack-materials").onclick=()=>materials(true);

  function addLayer(values) {
    const row=$("lamina").content.firstElementChild.cloneNode(true);
    for(const input of row.querySelectorAll("input")) input.value=values[input.name];
    row.querySelector("button").onclick=()=>{row.remove();refresh();};
    laminates.append(row);
    return row;
  }
  function layerDraft() {
    return Array.from(laminates.children,row=>({
      name:field(row,"name").value.trim(),thickness_mm:field(row,"thickness_mm").valueAsNumber,
      er:field(row,"er").valueAsNumber,loss_tangent:field(row,"loss_tangent").valueAsNumber
    }));
  }
  const total=rows=>rows.reduce((v,layer)=>v+layer.thickness_mm,0);
  $("add-lamina").onclick=()=>{
    const sub=read().substrate,rows=layerDraft();
    const remaining=sub.thickness_mm-total(rows);
    let i=rows.length+1;
    while(rows.some(layer=>layer.name===emT("介质层 ")+i)) i++;
    const row=addLayer({name:emT("介质层 ")+i,er:sub.er,loss_tangent:sub.loss_tangent,
      thickness_mm:remaining>1e-9?+remaining.toPrecision(12):""});
    refresh();
    field(row,"name").select();
    row.scrollIntoView({block:"nearest"});
  };
  function initMaterials(p) {
    const fab=p.fabrication;
    laminates.replaceChildren();
    for(const layer of fab?.dielectrics||[]) addLayer(layer);
    for(const [name,defaults] of Object.entries(presets)) {
      $("use-"+name).checked=!!fab?.[name];
      for(const k of Object.keys(defaults)) field($(name),k).value=(fab?.[name]||defaults)[k];
    }
    materials(false);
  }
  function draft() {
    const fab={},dielectrics=layerDraft();
    if(dielectrics.length) fab.dielectrics=dielectrics;
    for(const [name,defaults] of Object.entries(presets)) {
      if(!$("use-"+name).checked) continue;
      fab[name]=Object.fromEntries(Object.keys(defaults).map(k=>[k,field($(name),k).valueAsNumber]));
    }
    return {environment:Array.from(list.children,readBox),fabrication:Object.keys(fab).length?fab:undefined};
  }

  function layers(p) {
    const reference=p.substrate.reference_depth_mm;
    const rows=$("layer-rows");
    rows.replaceChildren();
    for(const [index,layer] of board.layers.entries()) {
      const row=rows.insertRow();
      const name=row.insertCell(), swatch=document.createElement("i");
      swatch.style.backgroundColor=layer.color;
      const role=layer.depth_mm===reference?"参考面":index===0?"顶层铜":
        layer.depth_mm===p.substrate.thickness_mm?"底层铜":"内层铜";
      const label=()=>emLayerName(layer)+(layer.name===role?"":" · "+emT(role));
      emLabel(name,label);
      name.prepend(swatch);
      emLabel(name,label,"title");
      row.insertCell().textContent=layer.depth_mm;
      row.insertCell().textContent=layer.polygons.length+(layer.rectangular?" 个矩形":" 个多边形");
      const view=document.createElement("button");
      view.type="button";
      view.textContent="查看";
      emLabel(view,()=>emT("查看 ")+emLayerName(layer),"aria-label");
      view.onclick=()=>{board.select(index);dialog.close();};
      row.insertCell().append(view);
    }
    const first=board.layers[0], last=board.layers.find(layer=>layer.depth_mm===reference);
    const count=p.shorts_mm.length&&p.vias_mm?.length?"过孔与短接柱":p.layers?.length||p.vias_mm?.length?"过孔":"短接柱";
    const info=[count+"  "+board.vias.length+" 个",
      "端口 1   ("+p.port_mm.join(", ")+") mm",
      ()=>emLayerName(first)+" → "+(last?emLayerName(last):emT("参考面"))+emT(p.port_width_mm?" · 沿 X 轴分布":" · 点源")];
    $("stack-details").replaceChildren(...info.map(t=>{
      const el=document.createElement("span");
      if(typeof t==="function") emLabel(el,t);
      else el.textContent=t;
      return el;
    }));
  }
  function refresh() {
    addDielectric.disabled=addMetal.disabled=list.childElementCount>=16;
    $("add-lamina").disabled=laminates.childElementCount>=32;
    for(const name of Object.keys(presets)) {
      for(const input of $(name).querySelectorAll('input[type=number]')) input.disabled=!$("use-"+name).checked;
    }
    const settings=draft(), layers=settings.fabrication?.dielectrics;
    const sum=total(layers||[]), thickness=read().substrate.thickness_mm;
    $("laminate-total").textContent=layers?"从顶面向下 · 合计 "+
      (Number.isFinite(sum)?+sum.toPrecision(10):"—")+" / "+thickness+" mm":"沿用均匀基板";
    $("laminate-total").classList.toggle("warn",!!layers&&!(Math.abs(sum-thickness)<1e-8));
    const edited=JSON.stringify(settings)!==baseline;
    for(const button of $("layer-rows").querySelectorAll("button")) {
      button.disabled=edited;
      button.title=edited?"请先应用或取消叠层修改":"";
    }
    $("stack-error").textContent="";
  }
  function append(box) {
    const row=$("environment").content.firstElementChild.cloneNode(true);
    for(const key of ["name","kind","er","loss_tangent"]) field(row,key).value=box[key];
    dimensions.forEach((key,i)=>field(row,key).value=box.bounds_mm[i]);
    const material=field(row,"kind");
    function syncKind() {
      for (const key of ["er","loss_tangent"]) {
        const input=field(row,key);
        input.disabled=input.closest("label").hidden=material.value==="pec";
      }
    }
    row.querySelector("button").onclick=()=>{row.remove();refresh();};
    material.onchange=syncKind;
    syncKind();
    list.append(row);
    refresh();
    return row;
  }
  function add(kind) {
    const {width_mm:w,height_mm:h}=read().substrate;
    const boxes=Array.from(list.children);
    const z=Math.max(0,...boxes.map(row=>Number(field(row,"zmax").value)||0))+1;
    const names=boxes.map(row=>field(row,"name").value);
    const base=emT(kind==="pec"?"金属 ":"介质 ");
    let n=1;
    while(names.includes(base+n)) n++;
    const row=append({name:base+n,kind,bounds_mm:[0,0,z,w,h,z+1],er:2.2,loss_tangent:0.01});
    field(row,"name").select();
    row.scrollIntoView({block:"nearest"});
  }
  function readBox(row) {
    const kind=field(row,"kind").value;
    return {name:field(row,"name").value.trim(),kind,
      bounds_mm:dimensions.map(key=>field(row,key).valueAsNumber),
      er:kind==="pec"?1:field(row,"er").valueAsNumber,
      loss_tangent:kind==="pec"?0:field(row,"loss_tangent").valueAsNumber};
  }
  addDielectric.onclick=()=>add("dielectric");
  addMetal.onclick=()=>add("pec");
  $("stack-cancel").onclick=$("stack-close").onclick=()=>dialog.close();
  dialog.oncancel=e=>{if(validating) e.preventDefault();};
  form.oninput=refresh;
  // Reveal the first invalid field before the browser tries to focus it.
  form.addEventListener("invalid",e=>{
    if(form.querySelector("input:invalid,select:invalid")===e.target) materials(!!e.target.closest("#materials-panel"));
  },true);
  form.onsubmit=async e=>{
    e.preventDefault();
    if(validating) return;
    validating=form.inert=true;
    try {
      const p=read(),settings=draft();
      if (JSON.stringify(settings)!==baseline) {
        const next={...p,...settings};
        if(!settings.fabrication) delete next.fabrication;
        await apply(next);
      }
      dialog.close();
    } catch(error) {
      $("stack-error").textContent=error.message;
    } finally { validating=form.inert=false; }
  };
  $("stack-open").onclick=()=>{
    const p=read();
    layers(p);
    list.replaceChildren();
    initMaterials(p);
    for(const box of p.environment||[]) append(box);
    baseline=JSON.stringify(draft());
    refresh();
    dialog.showModal();
    dialog.querySelector(".stack-scroll").scrollTop=0;
  };
};
