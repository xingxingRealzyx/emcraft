#include <metal_stdlib>
using namespace metal;
// H is stored as eta0*H. Axis entries are (c*dt/dx, b, a, cell length).
// Each point carries three staggered components, not collocated vectors.
struct Config {
    uint nx,ny,nz,port_xy;
    uint low,high,step,min_steps;
    float drive; uint count; float loss,dz; uint extra_loss;
};
inline float3 stretched(float3 d, float3 b, float3 a, device float4 *history, uint i) {
    float3 h=fma(history[i].xyz,b,d*a);
    history[i]=float4(h,0);
    return d+h;
}
inline float3 curl(float3 dx,float3 dy,float3 dz,float4 x,float4 y,float4 z,
                   device float4* pos, device float4* neg, uint i) {
    float3 scale = float3(x.x,y.x,z.x);
    float3 plus = float3(dx.y,dy.z,dz.x)*scale;
    float3 minus = float3(dx.z,dy.x,dz.y)*scale;
    float3 a = float3(x.z,y.z,z.z);
    if (any(a != 0.0f)) {
        float3 b = float3(x.y,y.y,z.y);
        plus=stretched(plus,b,a,pos,i);
        minus=stretched(minus,b,a,neg,i);
    }
    return plus.yzx - minus.zxy;
}

kernel void update_h(device float4 *e [[buffer(0)]],device float4 *h [[buffer(1)]],
    device float4 *hp [[buffer(2)]],device float4 *hn [[buffer(3)]],
    constant float4 *axis [[buffer(7)]],constant Config &p [[buffer(8)]],
    uint3 q [[thread_position_in_grid]]) {
    if(q.x+1>=p.nx || q.y+1>=p.ny || q.z+1>=p.nz) return;
    uint plane=p.nx*p.ny;
    uint i=q.z*plane+q.y*p.nx+q.x;
    float3 u=e[i].xyz;
    float3 d=curl(e[i+1].xyz-u,e[i+p.nx].xyz-u,e[i+plane].xyz-u,
        axis[2*q.x],axis[2*(p.nx+q.y)],axis[2*(p.nx+p.ny+q.z)],hp,hn,i);
    h[i]=float4(h[i].xyz-d,0);
}
kernel void update_e(device float4 *e [[buffer(0)]],device float4 *h [[buffer(1)]],
    device float4 *ep [[buffer(4)]],device float4 *en [[buffer(5)]],
    device const float4 *material [[buffer(6)]],constant float4 *axis [[buffer(7)]],
    constant Config &p [[buffer(8)]], device float *trace [[buffer(9)]],
    constant float2 *ports [[buffer(10)]],device const float4 *decay [[buffer(11)]],
    constant float &coupled_z0 [[buffer(18)]], device float *port_old [[buffer(19)]],
    uint3 q [[thread_position_in_grid]]) {
    if(any(q==uint3(0)) || q.x+1>=p.nx || q.y+1>=p.ny || q.z+1>=p.nz) return;
    uint xy=q.y*p.nx+q.x;
    uint plane=p.nx*p.ny;
    uint i=q.z*plane+xy;
    float3 v=h[i].xyz;
    float3 d=curl(v-h[i-1].xyz,v-h[i-p.nx].xyz,v-h[i-plane].xyz,
        axis[2*q.x+1],axis[2*(p.nx+q.y)+1],axis[2*(p.nx+p.ny+q.z)+1],ep,en,i);
    float3 c=material[i].xyz;
    float3 old=e[i].xyz;
    // c = 1/(epsilon_r + conductivity*dt/(2 epsilon_0)); zero for PEC.
    float3 keep = p.extra_loss ? decay[i].xyz : 1.0f-p.loss*(1.0f-c);
    float3 u=fma(c,d,old*keep);
    if (xy>=p.port_xy && xy<p.port_xy+p.count && q.z>=p.low && q.z<p.high) {
        uint n=xy-p.port_xy, pos=n*(p.high-p.low)+q.z-p.low;
        if (coupled_z0 > 0.0f) {
            // Keep old and free fields separate until the entire aperture
            // has been advanced. The next dispatch solves one circuit.
            port_old[pos]=old.z;
        } else {
            // Preserve the independent local sources for legacy projects.
            float s=ports[n].x*c.z;
            u.z=(u.z+s*(2.0f*p.drive-old.z))/(1.0f+s);
            trace[p.step*p.count*(p.high-p.low)+pos]=(u.z+old.z)*(0.5f*axis[2*(p.nx+p.ny+q.z)].w*ports[n].y);
        }
    }
    e[i]=float4(u,0);
}

// A single current drives a single distributed port. Positive voltage is
// the integral of Ez from low to high. Positive current enters the board,
// so the impressed current in Ampere's equation points along -Z.
kernel void update_port(device float4 *e [[buffer(0)]], device const float4 *h [[buffer(1)]],
    device const float4 *material [[buffer(6)]],constant float4 *axis [[buffer(7)]],
    constant Config &p [[buffer(8)]],device float4 *trace [[buffer(9)]],
    constant float2 *ports [[buffer(10)]],device const float4 *decay [[buffer(11)]],
    constant float &z0 [[buffer(18)]],device const float *old [[buffer(19)]]) {
    const uint plane=p.nx*p.ny, layers=p.high-p.low;
    const uint x=p.port_xy%p.nx, y=p.port_xy/p.nx;
    const float eta=376.730313412f;
    const float dy=axis[2*(p.nx+y)+1].w;
    const float depth=p.dz*layers;
    // Vmid = free_v + response * I. The same dual-cell weights distribute
    // the current and integrate voltage, so sum(J.E dV) = -I*Vmid.
    float free_v=0.0f;
    // Keep this scalar reduction ordered. On wide, nonuniform ports the
    // Metal fast-math reduction across columns can violate V + Z0 I = Vs.
    volatile float response=0.0f;
    for (uint j=0;j<p.count;++j) {
        float scale=2.0f*z0*ports[j].x/depth;
        for (uint k=0;k<layers;++k) {
            uint i=(p.low+k)*plane+p.port_xy+j;
            float dl=0.5f*ports[j].y*axis[2*(p.nx+p.ny+p.low+k)].w;
            free_v+=dl*(old[j*layers+k]+e[i].z);
            response+=dl*scale*material[i].z;
        }
    }
    float current=(p.drive-free_v)/(z0+response);
    float voltage=0.0f, loop=0.0f, displacement=0.0f;
    // Independent instrument: the contour encloses every driven column.
    // Recover the impressed current from actual E changes and H, including
    // displacement and material conduction inside the contour. Each series
    // slice measures the same current. Average, do not add, these readings.
    for (uint k=0;k<layers;++k) {
        uint first=(p.low+k)*plane+p.port_xy;
        float4 z=axis[2*(p.nx+p.ny+p.low+k)];
        float cdt=z.x*z.w;
        loop+=(h[first-1].y-h[first+p.count-1].y)*dy;
        for (uint j=0;j<p.count;++j) {
            uint i=first+j;
            float dx=axis[2*(x+j)+1].w;
            float c=material[i].z, before=old[j*layers+k];
            float keep=p.extra_loss ? decay[i].z : 1.0f-p.loss*(1.0f-c);
            float after=fma(2.0f*z0*ports[j].x*c/depth,current,e[i].z);
            e[i].z=after;
            voltage+=0.5f*(before+after)*z.w*ports[j].y;
            loop+=(h[i].x-h[i-p.nx].x)*dx;
            displacement+=(after-keep*before)*dx*dy/(cdt*c);
        }
    }
    trace[p.step]=float4(voltage,(loop+displacement)/(eta*layers),loop/(eta*layers),current);
}

// Sparse trapezoidal series RLC solve. Each branch owns disjoint field
// vectors (verified on the CPU). The H step sees the corrected E field.
struct Branch { uint4 path; float4 drive; uint4 offset; };
kernel void update_components(device float4 *e [[buffer(0)]],
    device const Branch *branches [[buffer(12)]],
    device const float2 *edges [[buffer(13)]],
    device float4 *state [[buffer(14)]], uint id [[thread_position_in_grid]]) {
    Branch b = branches[id];
    uint4 p = b.path;
    float4 s = state[id]; // voltage, inductor current, capacitor voltage
    float free_v = 0;
    for(uint i=0; i<p.w; ++i)
        free_v += edges[b.offset.x+i].x * e[p.x+i*p.y][p.z];
    float mid = (0.5f*(free_v+s.x) + b.drive.x*s.y - s.z)*b.drive.z;
    for(uint i=0; i<p.w; ++i)
        e[p.x+i*p.y][p.z] -= edges[b.offset.x+i].y*mid;
    state[id] = float4(free_v-b.drive.w*mid,
                       b.drive.x>0 ? 2.0f*mid-s.y : 0.0f,
                       s.z+2.0f*b.drive.y*mid, 0);
}

// Sparse DFT of the actual staggered Yee fields after all circuit loads.
// H belongs at the voltage timestamp. Updated E leads by half a time step.
struct Monitor { float4 er, ei, hr, hi; };
kernel void record_fields(device const float4 *e [[buffer(0)]],
    device const float4 *h [[buffer(1)]],constant Config &p [[buffer(8)]],
    device const uint *index [[buffer(15)]],device const float4 *phasors [[buffer(16)]],
    device Monitor *acc [[buffer(17)]], uint id [[thread_position_in_grid]]) {
    float4 q=phasors[p.step];
    uint i=index[id];
    float4 v=e[i], u=h[i];
    acc[id].er=fma(v,q.x,acc[id].er);
    acc[id].ei=fma(v,q.y,acc[id].ei);
    acc[id].hr=fma(u,q.z,acc[id].hr);
    acc[id].hi=fma(u,q.w,acc[id].hi);
}
