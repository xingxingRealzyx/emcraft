// Radius is normalized field magnitude. Both the surface
// and scale use power dB, with values below -20 dB assigned the coldest color.
window.createPattern = function createPattern(canvas) {
  const ctx = canvas.getContext('2d');
  const azimuths = 60;
  const stops = [
    [-20, '#3345a8'], [-12, '#2568df'], [-8, '#138be9'], [-6, '#03bdd9'],
    [-4, '#0fceba'], [-3, '#8cda8e'], [-2, '#e1e558'], [-1, '#fcc445'],
    [-0.4, '#f18a2b'], [0, '#e8582b']
  ];
  const rad = Math.PI / 180;
  let points = [], cells = [], axes, zoom, frame, drag, angular, hover;

  function color(power) {
    const db = Math.max(-20, Math.min(0, 10 * Math.log10(power)));
    const i = stops.findIndex(([d]) => d >= db);
    if (i === 0) return stops[0][1];
    const [from, a] = stops[i - 1], [to, b] = stops[i];
    const t = (db - from) / (to - from);
    const rgb = [1, 3, 5].map(j => Math.round(
      (1 - t) * parseInt(a.slice(j, j + 2), 16) + t * parseInt(b.slice(j, j + 2), 16)
    ));
    return 'rgb(' + rgb.join(',') + ')';
  }

  function update(power) {
    angular=hover=null;
    points = [];
    cells = [];
    if (power?.length === 181 && power.every(p => Number.isFinite(p) && p >= 0)) {
      // The solver returns 1-degree samples. Tessellate every fifth sample;
      // interpolate each ring's color at its angular midpoint.
      for (let t = 0; t <= 180; t += 5) {
        const radius = Math.sqrt(power[t]);
        const r = radius * Math.sin(t * rad), z = radius * Math.cos(t * rad);
        const fill = t && color((power[t - 3] + power[t - 2]) / 2);
        const offset = points.length;
        for (let i = 0; i < azimuths; i++) {
          const a = i * 2 * Math.PI / azimuths;
          points.push([r * Math.cos(a), r * Math.sin(a), z]);
          if (t) {
            const j = offset + i, k = offset + (i + 1) % azimuths;
            cells.push({ corners: [j - azimuths, k - azimuths, k, j], fill });
          }
        }
      }
    }
    // WebKit may pause animation frames while the window is hidden.
    // The first result must also be available to snapshots and accessibility.
    if (frame != null) cancelAnimationFrame(frame);
    paint();
  }

  // The PCB solver supplies a full spherical grid, theta-major, with no
  // repeated 360° column. Join the last azimuth to the first in each ring.
  function spherical(theta,phi,db,metric) {
    angular={theta,phi,db,metric};
    hover=null;
    points=[];
    cells=[];
    const n=phi.length, peak=db.reduce((v,x)=>Math.max(v,x),-Infinity);
    const power=db.map(v=>10**((v-peak)/10));
    for(let t=0;t<theta.length;t++) {
      const angle=theta[t]*rad;
      for(let p=0;p<n;p++) {
        const j=t*n+p,k=t*n+(p+1)%n;
        const a=phi[p]*rad, radius=Math.sqrt(power[j]), r=radius*Math.sin(angle);
        points.push([r*Math.cos(a),r*Math.sin(a),radius*Math.cos(angle)]);
        if(t) cells.push({corners:[j-n,k-n,k,j],fill:color((power[j-n]+power[k-n]+power[k]+power[j])/4)});
      }
    }
    if(frame!=null) cancelAnimationFrame(frame);
    paint();
  }

  function reset() {
    hover=null;
    const a = -32 * rad, b = 31 * rad;
    const ca = Math.cos(a), sa = Math.sin(a), cb = Math.cos(b), sb = Math.sin(b);
    // Screen coordinates point right and down. Positive depth is towards us.
    axes = [[ca, sa * sb, sa * cb], [sa, -ca * sb, -ca * cb], [0, -cb, sb]];
    zoom = 1;
    schedule();
  }

  function rotate(dx, dy) {
    hover=null;
    for (const [axis, angle] of [[0, dx], [1, dy]]) {
      const c = Math.cos(angle), s = Math.sin(angle);
      for (const v of axes) {
        const u = v[axis];
        v[axis] = c * u + s * v[2];
        v[2] = c * v[2] - s * u;
      }
    }
    schedule();
  }

  function scale(amount) {
    hover=null;
    zoom = Math.min(2.7, Math.max(0.45, zoom * Math.exp(amount)));
    schedule();
  }

  function surface(x, y) {
    const [a, b, c] = axes;
    const projected = points.map(([i, j, k]) => [
      a[0] * i + b[0] * j + c[0] * k,
      a[1] * i + b[1] * j + c[1] * k,
      a[2] * i + b[2] * j + c[2] * k
    ]);
    // Fit rotations that expose the whole equatorial plane. Apply user zoom
    // afterwards so larger views may still extend past the viewport.
    const height = projected.reduce((max, p) => Math.max(max, Math.abs(p[1])), 0);
    let size = Math.max(1, Math.min(x - 70, y * 1.16, y * 0.90 / height)) * zoom;
    if(angular) {
      // A PCB may radiate mainly into one hemisphere. Centre the visible
      // lobe bounds rather than reserving half the viewport for the origin.
      const bounds=[Infinity,Infinity,-Infinity,-Infinity];
      for(const [u,v] of projected) {
        bounds[0]=Math.min(bounds[0],u);bounds[1]=Math.min(bounds[1],v);
        bounds[2]=Math.max(bounds[2],u);bounds[3]=Math.max(bounds[3],v);
      }
      const [left,top,right,bottom]=bounds;
      size=Math.min((x-68)*2/(right-left),y*1.65/(bottom-top),y*1.75)*zoom;
      x-=size*(left+right)/2;
      y-=size*(top+bottom)/2;
    }
    for (const p of projected) {
      p[0] = x + size * p[0];
      p[1] = y + size * p[1];
    }
    for (const cell of cells) {
      cell.depth = cell.corners.reduce((total, id) => total + projected[id][2], 0);
    }
    cells.sort((a, b) => a.depth - b.depth);
    ctx.lineJoin = 'round';
    for (const cell of cells) {
      ctx.beginPath();
      for (const id of cell.corners) {
        const p = projected[id];
        ctx.lineTo(p[0], p[1]);
      }
      ctx.closePath();
      ctx.fillStyle = ctx.strokeStyle = cell.fill;
      ctx.lineWidth = 0.85;
      ctx.fill();
      ctx.stroke(); // Seal subpixel seams before painting mesh lines.
      ctx.lineWidth = 0.75;
      ctx.strokeStyle = 'rgba(29,60,80,.46)';
      ctx.stroke();
    }
    return projected;
  }

  function probe(projected,w,h) {
    if(!angular||!hover||drag) return;
    const {x,y}=hover;
    // Reverse the painter's order to hit the visible face, then choose an
    // actual measured direction on that face, including at the azimuth seam.
    function contains(ids) {
      let inside=false;
      for(let i=0,j=ids.length-1;i<ids.length;j=i++) {
        const [ax,ay]=projected[ids[i]], [bx,by]=projected[ids[j]];
        if((ay>y)!==(by>y)&&x<ax+(bx-ax)*(y-ay)/(by-ay)) inside=!inside;
      }
      return inside;
    }
    let face;
    for(let i=cells.length-1;i>=0;i--) {
      if(contains(cells[i].corners)) {face=cells[i].corners;break;}
    }
    if(!face) return;
    const d=i=>(projected[i][0]-x)**2+(projected[i][1]-y)**2;
    const index=face.reduce((best,i)=>d(i)<d(best)?i:best);
    const [px,py]=projected[index];
    const {theta,phi,db,metric}=angular;
    const angle="θ "+theta[Math.floor(index/phi.length)]+"°   φ "+phi[index%phi.length]+"°";
    const value=emT(metric)+"   "+db[index].toFixed(2).replace("-","−")+" dBi";
    ctx.save();
    ctx.font="13px Menlo,monospace";ctx.textAlign="left";
    const width=Math.max(165,Math.ceil(Math.max(ctx.measureText(angle).width,ctx.measureText(value).width))+32);
    const left=px+width+22>w?px-width-14:px+14,top=py+76>h?py-68:py+7;
    ctx.beginPath();ctx.arc(px,py,5,0,2*Math.PI);ctx.fillStyle=emColor("primary");ctx.fill();
    ctx.strokeStyle="white";ctx.lineWidth=2;ctx.stroke();
    ctx.beginPath();
    if(ctx.roundRect) ctx.roundRect(left,top,width,60,6);
    else ctx.rect(left,top,width,60);
    ctx.fill();
    ctx.fillStyle="#ebf2ff";ctx.fillText(angle,left+13,top+22);
    ctx.fillStyle="white";ctx.fillText(value,left+13,top+45);
    ctx.restore();
  }

  function legend(w, h) {
    const compact = w < 550 || h < 300;
    const x = compact ? 14 : 24, y = compact ? 35 : 54;
    const length = Math.max(50, Math.min(246, h - y - (compact ? 22 : 110)));
    const grad = ctx.createLinearGradient(0, y, 0, y + length);
    ctx.shadowColor = emColor('bg');
    ctx.shadowBlur = 3;
    for (const [db, hex] of stops) grad.addColorStop(-db / 20, hex);
    ctx.fillStyle = grad;
    ctx.fillRect(x, y, 10, length);
    ctx.fillStyle = emColor("muted");
    ctx.font = '12px system-ui';
    ctx.fillText(emT('相对功率'), x - 1, y - 18);
    if(angular) {
      ctx.save();
      ctx.textAlign='right';
      ctx.fillText(emT('θ 自 +Z 起算  ·  φ 从 +X 指向 +Y'),w-18,24);
      ctx.fillText(emT('板端入射 1 W'),w-18,44);
      ctx.restore();
    }
    ctx.font = '12px Menlo, monospace';
    for (let i = 0; i <= 20; i += length < 105 ? 10 : 4) {
      const ypos = y + length * i / 20;
      ctx.fillRect(x + 11, ypos, 4, 1);
      ctx.fillText(i ? '−' + i : '0 dB', x + 19, ypos + 4);
    }
    const ax = compact ? w - 48 : 62, ay = h - (compact ? 46 : 56);
    if (h < 175) return;
    ctx.textAlign = 'center';
    ctx.font = '600 12px system-ui';
    axes.forEach(([u, v, depth], i) => {
      // An axis parallel to the line of sight projects to a point.
      if (Math.abs(depth) > 0.98) return;
      const r = compact ? 28 : 37;
      ctx.strokeStyle = emColor("muted");
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.moveTo(ax, ay);
      ctx.lineTo(ax + r * u, ay + r * v);
      ctx.stroke();
      ctx.fillStyle = [emColor("danger"), emColor("good"), emColor("blue")][i];
      ctx.fillText('XYZ'[i], ax + (r + 14) * u, ay + (r + 14) * v + 4);
    });
    ctx.beginPath();
    ctx.arc(ax, ay, 3, 0, Math.PI * 2);
    ctx.fillStyle = emColor("muted");
    ctx.fill();
    if (!compact) {
      ctx.fillStyle = emColor("muted");
      ctx.textAlign = 'right';
      ctx.font = '12px system-ui';
      ctx.fillText((angular?emT('悬停读数  ·  '):'')+emT('拖动旋转  ·  滚轮缩放'), w - 22, h - 19);
    }
  }

  function paint() {
    frame = null;
    const w = canvas.clientWidth, h = canvas.clientHeight;
    if (!w || !h) return;
    const dpr = window.devicePixelRatio || 1;
    const px = Math.round(w * dpr), py = Math.round(h * dpr);
    if (canvas.width !== px || canvas.height !== py) {
      canvas.width = px;
      canvas.height = py;
    }
    ctx.setTransform(px / w, 0, 0, py / h, 0, 0);
    ctx.fillStyle = emColor("bg");
    ctx.fillRect(0, 0, w, h);
    ctx.beginPath();
    for (let x = 20.5; x < w; x += 24) { ctx.moveTo(x, 0); ctx.lineTo(x, h); }
    for (let y = 15.5; y < h; y += 24) { ctx.moveTo(0, y); ctx.lineTo(w, y); }
    ctx.strokeStyle = emColor("line");
    ctx.lineWidth = 0.75;
    ctx.stroke();
    if (!cells.length) return;
    const projected=surface(w / 2, h / 2);
    ctx.save();
    legend(w, h);
    ctx.restore();
    probe(projected,w,h);
  }

  function schedule() {
    if (frame == null) frame = requestAnimationFrame(paint);
  }

  canvas.tabIndex = 0;
  canvas.setAttribute('aria-label', '三维远场方向图，方向键旋转，加减键缩放，Home 键重置视角');
  canvas.style.touchAction = 'none';
  canvas.style.cursor = 'grab';
  canvas.addEventListener('pointerdown', e => {
    if (e.button || drag || !cells.length) return;
    if(hover) {hover=null;schedule();}
    drag = e;
    canvas.setPointerCapture(e.pointerId);
    canvas.style.cursor = 'grabbing';
  });
  canvas.addEventListener('pointermove', e => {
    if(angular&&!drag) {
      const rect=canvas.getBoundingClientRect();
      hover={x:e.clientX-rect.left,y:e.clientY-rect.top};
      schedule();
      return;
    }
    if (drag?.pointerId !== e.pointerId) return;
    rotate((e.clientX - drag.clientX) / 170, (e.clientY - drag.clientY) / 170);
    drag = e;
  });
  canvas.addEventListener('pointerleave',()=>{if(hover) {hover=null;schedule();}});
  canvas.addEventListener('lostpointercapture', () => {
    drag = null;
    canvas.style.cursor = 'grab';
  });
  canvas.addEventListener('wheel', e => {
    e.preventDefault();
    scale(-e.deltaY * (e.deltaMode ? 0.06 : 0.0018));
  }, { passive: false });
  canvas.addEventListener('dblclick', reset);
  canvas.addEventListener('keydown', e => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    switch (e.key) {
      case 'ArrowUp': rotate(0, -0.15); break;
      case 'ArrowDown': rotate(0, 0.15); break;
      case 'ArrowLeft': rotate(-0.15, 0); break;
      case 'ArrowRight': rotate(0.15, 0); break;
      case '=': case '+': scale(0.12); break;
      case '-': scale(-0.12); break;
      case 'Home': reset(); break;
      default: return;
    }
    e.preventDefault();
  });
  // WKWebView can suspend animation frames while the native window is hidden.
  window.addEventListener("appearancechange",()=>{
    if(frame!=null) cancelAnimationFrame(frame);
    paint();
  });
  new ResizeObserver(schedule).observe(canvas);
  window.addEventListener('resize', schedule);
  reset();
  return { update, spherical, reset };
};
