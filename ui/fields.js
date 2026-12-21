"use strict";

// Near-field samples are cell-centred on a nonuniform physical grid. A probe
// and its coloured pixel must always refer to exactly the same sample.
function nearFieldMap(canvas) {
  const g=canvas.getContext("2d"),tile=document.createElement("canvas"),t=tile.getContext("2d");
  const palette=["#233479","#274aae","#2663d2","#147ae1","#1296e4","#08bcdc","#0ccbbf",
    "#57d69d","#a7df7b","#dedf53","#ffc643","#fd9c37","#ec642a","#cc382e"];
  const gradient=t.createLinearGradient(0,0,256,0);
  palette.forEach((c,i)=>gradient.addColorStop(i/(palette.length-1),c));
  t.fillStyle=gradient;t.fillRect(0,0,256,1);
  const colors=t.getImageData(0,0,256,1).data;
  let plane,values,peak,unit,probeX=0,probeY=0,board,frame;
  const digits=value=>String(+value.toPrecision(5));
  function nearest(axis,v) {
    let lo=0,hi=axis.length-1;
    while(lo<hi) {
      const m=(lo+hi)>>1;
      if(v<=(axis[m]+axis[m+1])/2) hi=m;
      else lo=m+1;
    }
    return lo;
  }
  function level(value) {return value>0&&peak>0?20*Math.log10(value/peak):-Infinity;}
  function update(selected,kind,substrate) {
    plane=selected;
    board=substrate;
    values=plane?.[kind];
    frame=null;
    if(!values) return;
    unit=kind==="e_v_m"?"V/m":"A/m";
    const index=values.reduce((i,v,j)=>v>values[i]?j:i,0);
    peak=values[index];
    probeX=index%plane.x_mm.length;
    probeY=Math.floor(index/plane.x_mm.length);
    reading("near-peak",digits(peak),unit);
    reading("near-depth",digits(plane.depth_mm),"mm");
    $("near-peak").title="当前观察平面内的峰值。按板端 1 W 入射归一化，显示峰值复幅度。";
    draw();
  }
  function draw() {
    const w=canvas.clientWidth,h=canvas.clientHeight;
    if(!w||!h||!values) return;
    const dpr=window.devicePixelRatio||1;
    const {width_mm:W,height_mm:H}=board;
    const small=w<640||h<330;
    const xMargin=small?110:162,yMargin=small?34:42;
    const scale=Math.min((w-2*xMargin)/W,(h-2*yMargin)/H);
    if(scale<=0) return;
    const left=(w-W*scale)/2,top=(h-H*scale)/2;
    const right=w-left,bottom=h-top;
    const X=x=>left+scale*x, Y=y=>bottom-scale*y;
    const nx=plane.x_mm.length;
    if(!frame||frame.w!==w||frame.h!==h||frame.dpr!==dpr) {
      canvas.width=tile.width=Math.round(w*dpr);
      canvas.height=tile.height=Math.round(h*dpr);
      t.setTransform(dpr,0,0,dpr,0,0);
      t.fillStyle=emColor("bg");t.fillRect(0,0,w,h);
      t.fillStyle=emColor("line");
      for(let x=20;x<w;x+=24) t.fillRect(x,0,.75,h);
      for(let y=15;y<h;y+=24) t.fillRect(0,y,w,.75);
      // Rasterize once per plane, quantity or resize. Panning the probe
      // copies the backing image, with no repeated field interpolation.
      const tw=Math.max(1,Math.round((right-left)*dpr)),th=Math.max(1,Math.round((bottom-top)*dpr));
      const image=t.createImageData(tw,th);
      const cols=Array.from({length:tw},(_,i)=>nearest(plane.x_mm,(i+.5)*W/tw));
      const lut=values.map(value=>4*Math.round(255*Math.max(0,1+level(value)/60)));
      for(let j=0,pos=0;j<th;j++) {
        const start=nx*nearest(plane.y_mm,H*(1-(j+.5)/th));
        for(const i of cols) {
          const k=lut[start+i];
          image.data[pos++]=colors[k];image.data[pos++]=colors[k+1];
          image.data[pos++]=colors[k+2];image.data[pos++]=255;
        }
      }
      t.putImageData(image,Math.round(left*dpr),Math.round(top*dpr));
      t.fillStyle=emColor("muted");t.font=(small?11:12)+"px Menlo,monospace";t.textAlign="center";
      const tickCount=span=>Math.max(1,Math.min(5,Math.floor(span/65)));
      for(let i=0,n=tickCount(W*scale);i<=n;i++) {
        const value=W*i/n;
        t.fillRect(X(value),bottom,1,4);
        t.fillText(String(+value.toPrecision(4)),X(value),bottom+19);
      }
      t.textAlign="right";
      for(let i=0,n=tickCount(H*scale);i<=n;i++) {
        const value=H*i/n;
        t.fillRect(left-4,Y(value),4,1);
        t.fillText(String(+value.toPrecision(4)),left-8,Y(value)+4);
      }
      t.font=(small?11:12)+"px system-ui";
      t.fillText("X / mm",right+63,bottom+19);
      t.fillText("Y / mm",left+30,top-11);
      t.fillText(emT("移动探针或按方向键查看读数"),w-14,top-12);
      const x=small?12:23,y=small?40:55,length=Math.min(232,h-y-75);
      const bar=t.createLinearGradient(0,y+length,0,y);
      palette.forEach((c,i)=>bar.addColorStop(i/(palette.length-1),c));
      t.fillStyle=bar;t.fillRect(x,y,10,length);
      t.fillStyle=emColor("muted");t.textAlign="left";
      t.fillText(emT("相对峰值"),x,y-15);
      for(let i=0;i<=60;i+=length<160?20:12) {
        const v=y+i*length/60;
        t.fillRect(x+11,v,4,1);
        t.fillText(i?"−"+i:"0 dB",x+19,v+4);
      }
      t.fillText(emT("峰值 ")+digits(peak)+" "+unit,x,h-38);
      t.fillText(small?emT("板端入射 1 W"):emT("板端入射 1 W · 峰值复幅度"),x,h-15);
      frame={w,h,dpr,left,right,top,bottom,scale};
    }
    const x=plane.x_mm[probeX],y=plane.y_mm[probeY],raw=values[probeY*nx+probeX];
    const value=digits(raw),db=peak>0?(raw>0?fmt(level(raw)):"−∞"):"—";
    reading("near-value",value,unit);
    reading("near-db",db,"dB");
    reading("near-xy",digits(x)+", "+digits(y),"mm");
    $("near-xy").title="X = "+x+" mm，Y = "+y+" mm";
    const px=X(x),py=Y(y);
    g.setTransform(1,0,0,1,0,0);g.drawImage(tile,0,0);
    g.setTransform(dpr,0,0,dpr,0,0);
    g.strokeStyle="white";g.lineWidth=1.4;g.beginPath();
    g.moveTo(px-12,py);g.lineTo(px+12,py);g.moveTo(px,py-12);g.lineTo(px,py+12);g.stroke();
    g.beginPath();g.arc(px,py,4.5,0,Math.PI*2);g.fillStyle=emColor("primary");g.fill();g.stroke();
    const text=value+" "+unit;
    g.font="12px Menlo,monospace";g.textAlign="left";
    const tw=g.measureText(text).width+18,tx=px+tw+20>w?px-tw-11:px+11;
    const ty=py<top+30?py+10:py-32;
    g.beginPath();
    if(g.roundRect) g.roundRect(tx,ty,tw,26,5);
    else g.rect(tx,ty,tw,26);
    g.fill();g.fillStyle="white";g.fillText(text,tx+9,ty+17);
    const planeName=plane.name;
    emLabel(canvas,()=>planeName+emT("，探针 ")+digits(x)+", "+digits(y)+" mm"+
      (document.documentElement.lang==="en"?", ":"，")+text+emT("。按方向键移动。"),"aria-label");
  }
  function move(e) {
    if(!frame) return;
    const {left,right,top,bottom,scale}=frame;
    const rect=canvas.getBoundingClientRect(),x=e.clientX-rect.left,y=e.clientY-rect.top;
    if(x<left||x>right||y<top||y>bottom) return;
    const i=nearest(plane.x_mm,(x-left)/scale),j=nearest(plane.y_mm,(bottom-y)/scale);
    if(i===probeX&&j===probeY) return;
    probeX=i;probeY=j;draw();
  }
  canvas.addEventListener("pointermove",move);
  canvas.addEventListener("pointerdown",move);
  canvas.addEventListener("keydown",e=>{
    const delta={ArrowUp:[0,1],ArrowDown:[0,-1],ArrowLeft:[-1,0],ArrowRight:[1,0]}[e.key];
    if(!plane||!delta) return;
    e.preventDefault();
    probeX=Math.min(plane.x_mm.length-1,Math.max(0,probeX+delta[0]));
    probeY=Math.min(plane.y_mm.length-1,Math.max(0,probeY+delta[1]));
    draw();
  });
  window.addEventListener("appearancechange",()=>{frame=null;draw();});
  new ResizeObserver(draw).observe(canvas);
  return {update};
}

// Field monitors are tied to one target frequency at the board port. Their
// state does not follow the independent S-parameter sweep cursor.
window.createPCBFields = function(changed) {
  const angular=window.createPattern($("pcb-pattern")),map=nearFieldMap($("near-field"));
  const far=$("far-metric"),kind=$("near-kind"),layer=$("near-plane");
  const panel=$("field-values"),status=$("field-status");
  const metrics={directivity_dbi:"far-directivity",gain_dbi:"far-gain",realized_gain_dbi:"far-realized"};
  let data=null,model,mode="board",preferred="board";

  function drawFar() {
    for(const [name,id] of Object.entries(metrics)) {
      reading(id,fmt(data["peak_"+name]),"dBi");
      $(id).parentElement.classList.toggle("selected",name===far.value);
    }
    reading("far-efficiency",fmt(data.efficiency_pct,1),"%");
    reading("far-power",fmt(data.radiated_w,3)+" / "+fmt(data.accepted_w,3),"W");
    const check=Number.isFinite(data.power_error_pct)&&Number.isFinite(data.flux_w)?
      "。闭面通量 "+fmt(data.flux_w,5)+" W，与球面积分相差 "+fmt(data.power_error_pct,3)+"%":"";
    $("far-power").parentElement.title="板端入射 1 W。辐射功率 "+data.radiated_w+" W，接受功率 "+data.accepted_w+" W"+check;
    angular.spherical(data.theta_deg,data.phi_deg,data[far.value],emSource(far.selectedOptions[0].firstChild));
  }
  function drawNear() {
    map.update(data.planes[layer.selectedIndex],kind.value,model.substrate);
  }
  function select(next,notify=true) {
    if($("view-"+next).disabled) return;
    if(notify) preferred=next;
    mode=next;
    const board=next==="board";
    for(const id of ["board","near","far"]) $("view-"+id).setAttribute("aria-pressed",String(next===id));
    for(const item of $("pcb-views").querySelectorAll("#pcb-badge,.layer-picker,.selector:has(#zoom-full)"))
      item.hidden=!board;
    $("board").hidden=!board;
    status.hidden=panel.hidden=board;
    panel.dataset.view=next;
    $("near-options").hidden=$("near-field").hidden=next!=="near";
    $("far-options").hidden=$("pcb-pattern").hidden=next!=="far";
    if(next==="far") drawFar();
    if(next==="near") drawNear();
    if(notify) changed();
  }
  for(const key of ["board","far","near"]) $("view-"+key).onclick=()=>select(key);
  $("far-reset").onclick=angular.reset;
  far.onchange=drawFar;
  layer.onchange=kind.onchange=drawNear;

  function update(report,next) {
    const f=report?.fields;
    // Detached reports or stale targets must not be paired with a newer model.
    const source=f&&Number.isFinite(f.mhz)&&Math.abs(f.mhz-report.project.target_mhz)<1e-9?f:null;
    if(next) preferred=next;
    if(data===source&&!next) return;
    data=source;
    model=report?.project;
    const nt=data?.theta_deg?.length,np=data?.phi_deg?.length;
    const canFar=nt>=2&&np>=3&&Object.keys(metrics).every(key=>
      data[key]?.length===nt*np&&data[key].every(Number.isFinite)&&Number.isFinite(data["peak_"+key]));
    const canNear=!!data?.planes?.length&&data.planes.every(p=>{
      const n=p.x_mm?.length*p.y_mm?.length;
      return n>0&&["e_v_m","h_a_m","j_a_m"].every(k=>p[k]?.length===n&&p[k].every(v=>Number.isFinite(v)&&v>=0));
    });
    $("view-far").disabled=!canFar;
    $("view-near").disabled=!canNear;
    for(const key of ["far","near"]) {
      const button=$("view-"+key);
      button.title=button.disabled?"请运行电磁场分析以获取当前目标频点的场数据":"场图使用目标频点，与扫频游标相互独立";
    }
    layer.replaceChildren();
    if(canNear) {
      for(const [i,p] of data.planes.entries()) {
        const option=new Option(p.name+" · "+p.depth_mm+" mm",String(i));
        option.translate=!report.project.layers?.some(l=>l.name===p.name);
        layer.add(option);
      }
    }
    if(data) {
      const meshWarning=report.adaptive?.converged===false||report.convergence?.passed===false||report.geometry?.pass===false;
      const warning=!report.converged||!data.reliable||meshWarning;
      const notes=data.warnings?.join("。")||"";
      const f=String(mhz(data.mhz));
      reading("field-frequency",f,"MHz");
      $("field-frequency").classList.toggle("compact",f.length>8);
      status.classList.toggle("warn",warning);
      status.textContent=warning?(!report.converged?"衰减不足 · 仅供诊断":
        meshWarning?"网格未通过 · 仅供诊断":"场结果仅供诊断"):"目标频点 · "+f+" MHz";
      status.title=[notes,"场数据按板端入射 1 W 归一化，目标频点 "+f+" MHz。调整目标后需重新运行电磁场分析。"].filter(Boolean).join("。");
      $("field-frequency").title=status.title;
      angular.reset();
    } else {
      status.textContent=status.title="";
      for(const el of panel.querySelectorAll("output")) el.replaceChildren();
      angular.update(null);
      map.update(null);
    }
    select(preferred==="near"&&canNear?"near":preferred==="far"&&canFar?"far":"board",false);
  }
  return {
    update,
    board:()=>select("board"),
    reading() {
      if(mode==="board") return false;
      $("readings-label").textContent=mode==="far"?"远场指标":"近场探针";
      return true;
    }
  };
};
