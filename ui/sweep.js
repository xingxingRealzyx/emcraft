// One marker is shared by the far-field view, the readout and the sweep.
// A separately solved target is selectable even between sampled frequencies.
window.createSweep = function (canvas, onMarker) {
  const g = canvas.getContext("2d");
  const left = 68, right = 32;
  let points = [], compare=null, index = 0, drag = null;
  const freq = x => +x.toPrecision(10);
  const db = x => x.toFixed(2).replace("-", "−");

  function paint() {
    if (!points.length) return;
    const w = canvas.clientWidth, h = canvas.clientHeight;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.round(w*dpr);
    canvas.height = Math.round(h*dpr);
    g.scale(dpr, dpr);
    const bottom = h - 57, top = 23, width = w - left - right;
    const start = points[0].mhz, end = points.at(-1).mhz;
    const overlays=compare?.traces||(compare?[{...compare,dashed:compare.mesh,color:compare.mesh?"good":"compare"}]:[]);
    const depth = -Math.min(...points.map(p=>p.s11_db),...overlays.flatMap(t=>t.trace.map(p=>p.s11_db)));
    const step = Math.max(5,5*Math.ceil((depth+.2)/(compare?30:20)));
    const rows = compare ? Math.max(4,Math.ceil((depth+.2)/step)) : 4;
    const x = p => left + (p.mhz - start)/(end-start)*width;
    const y = d => top - d/(rows*step)*(bottom-top);
    function line(x1,y1,x2,y2,color) {
      g.strokeStyle = color;
      g.beginPath(); g.moveTo(x1,y1); g.lineTo(x2,y2); g.stroke();
    }
    function label(s,x,y,align="center",color=emColor("muted")) {
      g.fillStyle = color; g.textAlign = align; g.fillText(s,x,y);
    }
    g.textBaseline="middle";
    g.font="12px Menlo,monospace";
    label("dB",left-22,top-15);
    for (let i=0;i<=rows;i++) {
      const row = -i*step;
      line(left,y(row),w-right,y(row),emColor("line"));
      label(String(row).replace("-","−"),left-14,y(row),"right");
    }
    const tickWidth = Math.max(75,g.measureText(String(freq(end))).width + 20,
                                g.measureText(String(freq(start))).width+20);
    const ticks = Math.max(2,Math.min(10,Math.floor(width/tickWidth)));
    const digits = Math.max(1, Math.ceil(-Math.log10((end-start)/ticks)) + 2);
    for (let i=0;i<=ticks;i++) {
      const col = left + width*i/ticks;
      line(col,top,col,bottom,emColor("line"));
      const f= start + i*(end-start)/ticks;
      label(Number(f.toFixed(digits)).toString(),col,bottom+20,
          i===ticks && tickWidth>80 ? "right" : "center");
    }
    g.font="12px -apple-system, sans-serif";
    label(emT("频率 (MHz)"),w/2,h-15);
    g.beginPath();
    for (const p of points) g.lineTo(x(p),y(p.s11_db));
    g.lineWidth=2.4; g.strokeStyle=emColor("blue"); g.stroke();
    g.lineTo(w-right,bottom);g.lineTo(left,bottom);g.closePath();
    g.fillStyle="rgba(52,94,222,.08)";g.fill();
    g.lineWidth=1.25; g.setLineDash([6,5]);
    line(left,y(-10),w-right,y(-10),emColor("warn"));
    const p=points[index], cx=x(p), cy=y(p.s11_db);
    const measured=compare?.at?.(p.mhz);
    for(const overlay of overlays) {
      g.setLineDash(overlay.dashed?[5,3]:[]);
      g.strokeStyle=emColor(overlay.color);g.lineWidth=1.8;
      g.beginPath();
      for(const s of overlay.trace) g.lineTo(x(s),y(s.s11_db));
      g.stroke();
    }
    if(compare?.traces) {
      // The three magnitudes can be less than one screen pixel apart.
      // Stagger endpoint symbols along real samples, without moving the
      // curves or their markers off the shared dB axis.
      g.setLineDash([]);g.strokeStyle=emColor("blue");g.lineWidth=2;
      g.beginPath();
      for(const s of points) g.lineTo(x(s),y(s.s11_db));
      g.stroke();
      if(overlays.length) {
        let nextX=left+40,n=0;
        for(const s of points) {
          const px=x(s);
          if(px<nextX||px>w-right-8||Math.abs(px-cx)<12) continue;
          const overlay=overlays[n%overlays.length];
          const value=overlay.at(s.mhz)?.s11_db;
          if(!Number.isFinite(value)) continue;
          g.save();
          g.translate(px,y(value));
          if(overlay.symbol==="diamond") g.rotate(Math.PI/4);
          g.fillStyle=emColor("panel");g.strokeStyle=emColor(overlay.color);g.lineWidth=1.8;
          g.fillRect(-3,-3,6,6);g.strokeRect(-3,-3,6,6);
          g.restore();
          nextX=px+48;n++;
        }
      }
    }
    g.lineWidth=1.25;
    g.setLineDash([3,3]);line(cx,top,cx,bottom,emColor("blue"));g.setLineDash([]);
    const text=freq(p.mhz)+" MHz"+(compare&&!compare.mesh?"":"  "+db(p.s11_db)+
      (compare?.mesh&&Number.isFinite(measured)?" / "+db(measured):"")+" dB");
    g.font="12px Menlo,monospace";
    const tw=g.measureText(text).width+24;
    const tx=cx+tw+8>w-right ? cx-tw-8:cx+8;
    const ty=cy<top+51 ? bottom-44:top+12;
    g.fillStyle=emColor("primary");
    g.beginPath();
    if (g.roundRect) g.roundRect(tx,ty,tw,32,5);
    else g.rect(tx,ty,tw,32);
    g.fill();
    label(text,tx+tw/2,ty+16,"center","white");
    for(const overlay of overlays) {
      const level=compare.traces?overlay.at(p.mhz)?.s11_db:measured;
      if(!Number.isFinite(level)) continue;
      g.beginPath();g.arc(cx,y(level),5,0,Math.PI*2);
      g.fillStyle=emColor("panel");g.fill();g.strokeStyle=emColor(overlay.color);g.lineWidth=2.6;g.stroke();
    }
    g.beginPath();g.arc(cx,cy,5.5,0,Math.PI*2);
    g.fillStyle=emColor("panel");g.fill();g.strokeStyle=emColor("blue");g.lineWidth=2.6;g.stroke();
  }

  function select(i) {
    if (!points.length) return;
    index=Math.min(points.length-1,Math.max(0,i));
    const p = points[index];
    canvas.setAttribute("aria-valuenow",p.mhz);
    canvas.setAttribute("aria-valuetext",freq(p.mhz)+" MHz, "+db(p.s11_db)+" dB");
    onMarker(p); paint();
  }
  function point(e) {
    const relative=(e.clientX-canvas.getBoundingClientRect().left-left)/(canvas.clientWidth-left-right);
    const mhz=points[0].mhz+relative*(points.at(-1).mhz-points[0].mhz);
    let nearest=0;
    points.forEach((p,i)=>{
      if (Math.abs(p.mhz-mhz)<Math.abs(points[nearest].mhz-mhz)) nearest=i;
    });
    if (index!==nearest) select(nearest);
  }
  canvas.addEventListener("pointerdown", e=>{
    if (!points.length || e.button!==0) return;
    drag=e.pointerId;canvas.setPointerCapture(drag);point(e);
  });
  canvas.addEventListener("pointermove", e=>{ if (drag===e.pointerId) point(e); });
  canvas.addEventListener("lostpointercapture",()=>{drag=null;});
  canvas.addEventListener("keydown",e=>{
    const i = {ArrowLeft:index-1,ArrowRight:index+1,Home:0,End:points.length-1}[e.key];
    if (i!==undefined) { select(i); e.preventDefault(); }
  });
  window.addEventListener("appearancechange",paint);
  new ResizeObserver(paint).observe(canvas);
  return {
    update({samples, target}, comparison=null, focus=target.mhz) {
      compare=comparison;
      points = samples.filter(p => Math.abs(p.mhz-target.mhz) > 1e-10);
      points.push(target);
      points.sort((a,b)=>a.mhz-b.mhz);
      canvas.setAttribute("aria-valuemin",points[0].mhz);
      canvas.setAttribute("aria-valuemax",points.at(-1).mhz);
      const i=points.findIndex(p=>p.mhz===focus);
      select(i<0?points.indexOf(target):i);
    }
  };
};
