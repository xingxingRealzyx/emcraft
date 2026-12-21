// Project coordinates are in mm and increase towards the upper right. This
// plan view shows the input geometry, not a rasterization of the FDTD grid.
window.createBoard = function (canvas, localButton, fullButton, picker) {
  const g=canvas.getContext("2d");
  const copper="#ffbf63", ground="#43958e", base="#18736f", port="#db342d";
  const palette=[copper,ground,"#519adc","#ab7bc8","#f28c66","#8cb05a","#d5739a","#5d76b5"];
  let model, region, full=false, layers=[], vias=[], partMarkers=[];
  canvas.addEventListener("pointermove",event=>{
    let distance=12, title="";
    for(const {x,y,caption} of partMarkers) {
      const d=Math.hypot(x-event.offsetX,y-event.offsetY);
      if(d<distance) {distance=d;title=caption;}
    }
    if(canvas.title!==title) emLabel(canvas,()=>title,"title");
  });

  function geometry(p) {
    const {reference_depth_mm:ref}=p.substrate;
    // Projects may combine legacy rectangles and polygon islands, including
    // artwork on the same physical plane. Paint from the deepest plane up.
    const stack=(p.layers||[]).map(l=>({...l,polygons:[...l.polygons]}));
    for(const [name,depth_mm,rects] of [["顶层铜",0,p.top_mm],["参考面",ref,p.bottom_mm]]) {
      if (!rects.length) continue;
      let layer=stack.find(l=>l.depth_mm===depth_mm);
      if (!layer) {
        layer={name,depth_mm,polygons:[],rectangular:true};
        stack.push(layer);
      }
      for(const [a,b,c,d] of rects) layer.polygons.push({outer:[[a,b],[c,b],[c,d],[a,d]]});
    }
    stack.sort((a,b)=>a.depth_mm-b.depth_mm);
    layers=stack.map((l,i)=>({...l,color:palette[i]||"hsl("+(i*137.51%360)+"deg 55% 60%)"}));
    vias=[...p.shorts_mm.map(([x,y,d])=>[x,y,d,0,ref]),...(p.vias_mm||[])];
    picker.replaceChildren(new Option("全部铜层","all"));
    for(const [i,l] of layers.entries()) {
      const option=new Option(l.name,i);
      option.translate=!!l.rectangular;
      picker.add(option);
    }
  }
  function select(index) {
    picker.value=String(index);
    const layer=layers[index];
    emLabel(picker,()=>layer?emLayerName(layer)+emT(" · 深度 ")+layer.depth_mm+" mm":
      emT("俯视叠加所有铜层，顶层在最上方"),"title");
    picker.previousElementSibling.style.backgroundColor=layer?.color||copper;
    draw();
  }
  picker.addEventListener("change",()=>select(picker.value));

  function bounds(rects,box) {
    return rects.reduce(([x0,y0,x1,y1],[a,b,c,d])=>
      [Math.min(x0,a),Math.min(y0,b),Math.max(x1,c),Math.max(y1,d)],box);
  }
  function viewport() {
    const {substrate:{width_mm:w,height_mm:h},port_mm:[x,y]}=model;
    if (full) {
      const boxes=(model.environment||[]).map(({bounds_mm:[x0,y0,,x1,y1]})=>[x0,y0,x1,y1]);
      return bounds(boxes,[0,0,w,h]);
    }
    // Optional display metadata lives outside the solver project.
    if(Array.isArray(region)&&region.length===4&&region.every(Number.isFinite)) {
      const [a,b,c,d]=region;
      if(a>=0&&a<=x&&x<=c&&c<=w&&b>=0&&b<=y&&y<=d&&d<=h&&a<c&&b<d) return region;
    }
    // A central feed can be inside a patch which extends on both sides
    // of the port. Frame the top copper instead of cutting it at the feed.
    const d=Math.min(x,y,w-x,h-y);
    if(!model.layers?.length||d>=Math.min(w,h)/4) {
      const points=(model.layers||[]).filter(layer=>layer.depth_mm===0)
        .flatMap(layer=>layer.polygons.flatMap(p=>p.outer.map(([u,v])=>[u,v,u,v])));
      const [l,b,r,t]=bounds(points,bounds(model.top_mm,[x,y,x,y]));
      if(l===r||b===t) return [0,0,w,h];
      const pad=Math.max(r-l,t-b)*.065;
      return [Math.max(0,l-pad),Math.max(0,b-pad),Math.min(w,r+pad),Math.min(h,t+pad)];
    }
    // A feed near a board edge usually lies just behind the radiator.
    // Keep the full length of the closest edge and some space behind the feed.
    const span=size=>Math.max(size/4,d+size/12);
    if(d===x) return [0,0,span(w),h];
    if(d===w-x) return [w-span(w),0,w,h];
    if(d===y) return [0,0,w,span(h)];
    return [0,h-span(h),w,h];
  }

  function metric(n) {
    return Number.isFinite(n) ? +n.toPrecision(5) : "—";
  }

  function draw() {
    const text=emColor("muted");
    const w=canvas.clientWidth,h=canvas.clientHeight;
    if (!model||!w||!h) return;
    const dpr=window.devicePixelRatio||1;
    canvas.width=Math.round(w*dpr);canvas.height=Math.round(h*dpr);
    g.scale(dpr,dpr);
    g.textBaseline="middle";
    const {substrate:sub,port_mm:[px,py],environment=[]}=model;
    const visible=picker.value==="all"?layers:[layers[picker.value]];
    const depth=picker.value==="all"?null:visible[0].depth_mm;
    const showPort=depth===null||depth===0||depth===sub.reference_depth_mm;
    const parts=(model.components||[]).filter(part=>depth===null||part.depth_mm===depth);
    const traceColor="#27cbe2",bodyColor="#132f47";
    emLabel(canvas,()=>{
      const en=document.documentElement.lang==="en", sep=en?", ":"、";
      return emT(full?"整板":"天线区域")+(en?" ":"")+emT("俯视图，显示 ")+visible.map(emLayerName).join(sep)+
        emT("。馈点 (")+px+", "+py+") mm"+(en?". ":"。")+environment.length+emT(" 个环境体。")+
        (parts.length?emT(" 贴片 ")+parts.map(p=>p.name).join(sep):"");
    },"aria-label");
    const {width_mm:W,height_mm:H}=sub;
    const compact=w<640||h<335;
    const font=compact?11:12;
    function label(s,x,y,color=text,align="left",numeric=false) {
      g.fillStyle=color;g.textAlign=align;
      g.font=font+"px "+(numeric?"Menlo,monospace":"-apple-system,sans-serif");
      g.fillText(s,x,y);
    }
    function line(x,y,a,b,color,width=1) {
      g.strokeStyle=color;g.lineWidth=width;g.beginPath();
      g.moveTo(x,y);g.lineTo(a,b);g.stroke();
    }
    g.fillStyle=emColor("bg");g.fillRect(0,0,w,h);
    for(let i=20.5;i<w;i+=24) line(i,0,i,h,emColor("line"),.8);
    for(let j=15.5;j<h;j+=24) line(0,j,w,j,emColor("line"),.8);

    const [l,b,r,t]=viewport();
    const start=compact?63:80,end=h-(compact?35:45);
    const scale=Math.min((w-116)/(r-l),(end-start)/(t-b));
    const X=x=>w/2+(x-(l+r)/2)*scale;
    const Y=y=>(start+end)/2-(y-(b+t)/2)*scale;
    const width=X(r)-X(l),height=Y(b)-Y(t);
    function contour(points) {
      g.moveTo(X(points[0][0]),Y(points[0][1]));
      for (let i=1;i<points.length;i++) g.lineTo(X(points[i][0]),Y(points[i][1]));
      g.closePath();
    }
    g.save();
    g.beginPath();g.rect(X(l),Y(t),width,height);g.clip();
    g.fillStyle=base;g.fillRect(X(0),Y(H),W*scale,H*scale);
    for(const layer of visible.slice().reverse()) {
      g.fillStyle=layer.color;
      for (const polygon of layer.polygons) {
        // Fill polygons independently so another copper island inside a hole
        // remains visible. Each hole must start a new subpath.
        g.beginPath();
        contour(polygon.outer);
        for(const hole of polygon.holes||[]) contour(hole);
        g.fill("evenodd");
      }
    }
    for(const [i,[x,y,d,from,to]] of vias.entries()) {
      if(depth!==null&&(depth<from||depth>to)) continue;
      g.strokeStyle="#ffe6af";g.lineWidth=1;g.fillStyle="#114e4f";
      const radius=Math.max(.75,d*scale/2);
      g.beginPath();
      if(i<model.shorts_mm.length) g.rect(X(x)-radius,Y(y)-radius,radius*2,radius*2);
      else g.arc(X(x),Y(y),radius,0,Math.PI*2);
      g.fill();g.stroke();
    }
    for(const {kind,bounds_mm:[x0,y0,,x1,y1]} of environment) {
      const color=kind==="pec"?"#606c7e":"#4899df";
      const box=[X(x0)+1,Y(y1)+1,Math.max(1,(x1-x0)*scale-2),Math.max(1,(y1-y0)*scale-2)];
      g.fillStyle=color+"22";g.fillRect(...box);
      g.strokeStyle=color;g.lineWidth=2;g.setLineDash([6,4]);g.strokeRect(...box);
    }
    // Mark each modelled two-terminal element at its actual pad centres.
    // Symbols and labels use screen pixels. The pad-to-pad span is to scale.
    g.setLineDash([]);
    const labels=[];
    partMarkers=[];
    const margin=(w-width)/2;
    const flanks=full&&parts.length>=2&&margin>=140&&Math.ceil(parts.length/2)*28<=end-start;
    for(const {a_mm:[ax,ay],b_mm:[bx,by],name,r_ohm,l_nh,c_pf} of parts) {
      const x=X((ax+bx)/2),y=Y((ay+by)/2);
      const span=Math.hypot(X(ax)-X(bx),Y(ay)-Y(by));
      const small=flanks||span<16;
      const horizontal=ay===by, dx=small?3:horizontal?11:6, dy=small?3:horizontal?6:11;
      line(X(ax),Y(ay),X(bx),Y(by),traceColor,small?2:3);
      g.fillStyle=bodyColor;g.strokeStyle=small?traceColor:"#8be8f6";g.lineWidth=1.5;
      g.fillRect(x-dx,y-dy,2*dx,2*dy);
      g.strokeRect(x-dx,y-dy,2*dx,2*dy);
      if(!small) for(const [i,j] of [[ax,ay],[bx,by]]) {
        g.beginPath();g.arc(X(i),Y(j),3,0,Math.PI*2);
        g.fillStyle="white";g.fill();g.strokeStyle=traceColor;g.stroke();
      }
      if(x<X(l)||x>X(r)||y<Y(t)||y>Y(b)) continue;
      const elements=[[r_ohm,"Ω"],[l_nh,"nH"],[c_pf,"pF"]].filter(([v])=>v>0);
      const caption=name+" · "+(elements.map(item=>item.join(" ")).join(" + ")||emT("短接"));
      partMarkers.push({x,y,name,caption});
      if(small) continue;
      g.font=font+"px Menlo,monospace";
      const title=name.length>12?name.slice(0,11)+"…":name;
      const size=g.measureText(title).width+12;
      const left=Math.max(X(l)+2,Math.min(x-size/2,X(r)-size-2));
      for(const top of [y-dy-26,y+dy+6]) {
        if(top<Y(t)||top+20>Y(b)||labels.some(other=>Math.abs(other.top-top)<21&&
          left<other.left+other.size&&left+size>other.left)) continue;
        g.fillStyle=bodyColor;g.fillRect(left,top,size,20);
        label(title,left+6,top+10,"white","left",true);
        labels.push({left,top,size});
        break;
      }
    }
    g.restore();
    if(flanks) {
      // Fit both columns without hiding the copper or overlapping names.
      const half=Math.ceil(partMarkers.length/2);
      partMarkers.sort((a,b)=>a.x-b.x);
      for(const side of [-1,1]) {
        const group=side<0?partMarkers.slice(0,half):partMarkers.slice(half);
        group.sort((a,b)=>a.y-b.y);
        const pitch=Math.min(47,(end-start)/group.length);
        const centre=group.reduce((sum,m)=>sum+m.y,0)/group.length;
        const first=Math.min(end-13-(group.length-1)*pitch,Math.max(start+13,centre-(group.length-1)*pitch/2));
        const edge=side<0?X(l):X(r), offset=Math.min(62,margin*.26);
        for(const [i,m] of group.entries()) {
          const target=edge+side*offset, row=first+i*pitch;
          line(m.x,m.y,edge+side*10,row,"#4b8994");
          line(edge+side*10,row,target,row,"#4b8994");
          g.font=font+"px -apple-system,sans-serif";
          const max=margin-offset-34;
          let title=g.measureText(m.caption).width<=max?m.caption:m.name;
          if(g.measureText(title).width>max) title=title.slice(0,Math.floor(max/font)-1)+"…";
          const size=g.measureText(title).width+18, left=side<0?target-size:target;
          g.fillStyle=emColor("panel");g.strokeStyle=emColor("line");g.beginPath();
          if(g.roundRect) g.roundRect(left,row-12,size,24,6);
          else g.rect(left,row-12,size,24);
          g.fill();g.stroke();
          label(title,left+9,row,emColor("ink"));
        }
      }
    }
    if(showPort) {
      const radius=full?4:6;
      const half=(model.port_width_mm||0)*scale/2;
      if (half>3) {
        line(X(px)-half,Y(py),X(px)+half,Y(py),"white",8);
        line(X(px)-half,Y(py),X(px)+half,Y(py),port,4);
      } else {
        g.beginPath();g.arc(X(px),Y(py),radius,0,2*Math.PI);
        g.strokeStyle="#fff";g.lineWidth=2;g.fillStyle=port;g.fill();g.stroke();
      }
    }

    const d0=full?0:l, d1=full?W:r, dy=Y(t)-14;
    const col="#78929f";
    if (X(d1)-X(d0)>76) {
      const mid=(X(d1)+X(d0))/2;
      for(const [x,s] of [[X(d0),1],[X(d1),-1]]) {
        line(x,dy-6,x,Y(t)-3,col);
        line(x,dy,mid-29*s,dy,col);
        line(x,dy,x+s*5,dy-3,col);
        line(x,dy,x+s*5,dy+3,col);
      }
      label((d1-d0).toFixed(2),mid,dy,emColor("ink"),"center",true);
    }
    const high=full?H:t, low=full?0:b;
    if(!flanks&&Y(low)-Y(high)>44) {
      const center=(Y(high)+Y(low))/2, xx=X(r)+21;
      for(const [y,s] of [[Y(high),1],[Y(low),-1]]) {
        line(X(r)+4,y,xx+6,y,col); line(xx,y,xx,center-s*12,col);
        line(xx,y,xx-3,y+s*5,col);line(xx,y,xx+3,y+s*5,col);
      }
      label((high-low).toFixed(2),xx,center,emColor("ink"),"center",true);
    }

    if (showPort && !full && model.shorts_mm.length===1 && vias.length===1 && Math.abs(X(px)-X(vias[0][0]))>55) {
      for(const [x,y,title] of [[px,py,emT("端口 1")],[...vias[0].slice(0,2),emT("短接柱")]]) {
        const u=X(x),v=Y(y);
        if (u<X(l)+20||u>X(r)-20||v<Y(t)||v+24>Y(b)) continue;
        line(u,v+9,u,Y(b)-17,"#b9e5dd");
        label(title,u,Y(b)-9,"white","center");
      }
    } else if (showPort && full && !flanks && width<w-140) {
      const s=X(px)<w/2?-1:1;
      const off=s<0?X(l):X(r);
      line(X(px)+s*6,Y(py),off+s*16,Y(py),"#b94d3b");
      label(emT("端口 1"),off+s*22,Y(py),port,s<0?"right":"left");
    }
    const offset=compact?12:20;
    let x=offset;
    const key=visible.map(l=>[l.color,emLayerName(l)]);
    if (showPort) key.push([port,emT("馈电端口")]);
    if (parts.length) key.push([traceColor,emT("贴片")]);
    if (environment.some(b=>b.kind==="pec")) key.push(["#606c7e",emT("金属")]);
    if (environment.some(b=>b.kind==="dielectric")) key.push(["#4899df",emT("介质体")]);
    g.font=font+"px -apple-system,sans-serif";
    for(const [c,s] of key) {
      const span=g.measureText(s).width+(compact?30:40);
      if (x+span>w) {label("…",x,offset+5);break;}
      g.fillStyle=c;g.fillRect(x,offset,10,10);
      label(s,x+16,offset+5);
      x+=span;
    }
    if(w-x>105)label(emT("俯视图  ·  mm"),w-offset,offset+5,text,"right");
    const footer= h-(compact?16:21);
    const f=model.fabrication;
    const detail=metric(sub.thickness_mm)+" mm    "+(f?.dielectrics?.length?f.dielectrics.length+emT(" 层介质"):
      "εᵣ "+metric(sub.er)+"    tan δ "+metric(sub.loss_tangent))+
      (f?.copper?emT("    铜 ")+metric(f.copper.thickness_um)+" µm":"")+
      (f?.top_mask||f?.bottom_mask?"    "+(f.top_mask&&f.bottom_mask?emT("双面"):f.top_mask?emT("顶面"):emT("底面"))+emT(document.documentElement.lang==="en"?" 阻焊":"阻焊"):"");
    label(detail,offset,footer,text,"left",true);
    if(w-g.measureText(detail).width>(document.documentElement.lang==="en"?265:190)) {
      label(full?emT("整板  ·  等比例"):emT("天线局部  ·  标注为视区尺寸"),w-offset,footer,text,"right");
    }
  }
  function zoom(next,selected=picker.value) {
    full=next;
    localButton.setAttribute("aria-pressed",String(!full));
    fullButton.setAttribute("aria-pressed",String(full));
    select(selected);
  }
  localButton.addEventListener("click",()=>zoom(false));
  fullButton.addEventListener("click",()=>zoom(true));
  window.addEventListener("appearancechange",draw);
  new ResizeObserver(draw).observe(canvas);
  return {
    get layers(){return layers;}, get vias(){return vias;}, select,
    update(p,reset=false,viewportMM=null) {
      const selected=reset||!model?"all":picker.value;
      if(reset||!model||p.layers!==model.layers||p.top_mm!==model.top_mm||
          p.substrate.reference_depth_mm!==model.substrate.reference_depth_mm) geometry(p);
      model=p;
      region=viewportMM;
      zoom(reset?false:full,layers[selected]?selected:"all");
    }
  };
};

// Keep sample identity separate from adjustable material and solver settings.
window.exampleVariant = function(reference,p) {
  const a=reference?.project;
  if (!p||!a) return null;
  const shape=o=>JSON.stringify([o.top_mm,o.bottom_mm,o.shorts_mm,o.port_mm,
    o.substrate.width_mm,o.substrate.height_mm,o.vias_mm||[],
    o.layers?.map(l=>[l.depth_mm,l.polygons.map(p=>[p.outer,p.holes||[]])])||[]]);
  const shared=p.top_mm===a.top_mm&&p.bottom_mm===a.bottom_mm&&p.shorts_mm===a.shorts_mm&&
    p.port_mm===a.port_mm&&p.layers===a.layers&&p.vias_mm===a.vias_mm&&
    p.substrate.width_mm===a.substrate.width_mm&&p.substrate.height_mm===a.substrate.height_mm;
  if (!shared&&shape(p)!==shape(a)) return null;
  const changes=[];
  for(const [key,label] of [["thickness_mm","板厚"],["reference_depth_mm","参考面深度"],
      ["er","介电常数"],["loss_tangent","损耗角正切"]]) {
    if(p.substrate[key]!==a.substrate[key]) changes.push(label);
  }
  const impedanceChanged=a.z0_ohm!==p.z0_ohm;
  const portChanged=(a.port_width_mm||0)!==(p.port_width_mm||0);
  const surroundings=p.environment?.length>0;
  const assembly=!!p.components?.length;
  const fabricated=!!(p.fabrication?.dielectrics?.length||p.fabrication?.copper||
    p.fabrication?.top_mask||p.fabrication?.bottom_mask);
  const awayFromBoard=!!p.coax&&p.coax.deembed_mm!==p.coax.length_mm;
  const title=assembly?"贴片 · 装配变体":p.coax?"贴片 · 同轴馈线":
    surroundings?"贴片 · 环境变体":changes.length||fabricated?"贴片 · 材料变体":
    impedanceChanged||portChanged?"贴片 · 端口变体":"四层贴片";
  if(assembly) changes.push("贴片装配");
  if(fabricated) changes.push("叠层材料或阻焊");
  if(p.coax) changes.push("同轴馈线");
  if(surroundings) changes.push("外部环境");
  if(portChanged) changes.push("端口宽度");
  if(impedanceChanged) changes.push("参考阻抗");
  return {title,changes,hideMeasurement:impedanceChanged||awayFromBoard||assembly||surroundings||fabricated};
};

// Only a matching conductor layout and reference impedance may use the measurement trace.
// Compare at solver sample frequencies, interpolating the measured trace in
// dB. Never extend the trace outside its recorded band.
window.compareExample = function (reference, report) {
  const data=reference?.measured;
  const variant=window.exampleVariant(reference,report?.project);
  if (!variant||variant.hideMeasurement||!Array.isArray(data)||data.length<2) return null;
  function at(mhz) {
    if (mhz<data[0].mhz||mhz>data.at(-1).mhz) return null;
    const i=data.findIndex(v=>v.mhz>=mhz);
    if (data[i].mhz===mhz) return data[i].s11_db;
    const x=data[i-1],y=data[i];
    return x.s11_db+(y.s11_db-x.s11_db)*(mhz-x.mhz)/(y.mhz-x.mhz);
  }
  const matched=report.samples.map(s=>({...s,db:at(s.mhz)})).filter(s=>s.db!==null);
  if (matched.length<2) return null;
  const meas=matched.reduce((a,b)=>a.db<=b.db?a:b);
  const sim=matched.reduce((a,b)=>a.s11_db<=b.s11_db?a:b);
  const mae=matched.reduce((sum,s)=>sum+Math.abs(s.db-s.s11_db),0)/matched.length;
  const trace=data.filter(s=>s.mhz>matched[0].mhz&&s.mhz<matched.at(-1).mhz);
  trace.unshift({mhz:matched[0].mhz,s11_db:matched[0].db});
  trace.push({mhz:matched.at(-1).mhz,s11_db:matched.at(-1).db});
  return {trace,at,mae,meas,sim,count:matched.length};
};
