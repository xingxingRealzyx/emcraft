// A standalone host for the production update_components kernel.
// Only the implicit load correction is dispatched. No FDTD sweeps or test shaders.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <simd/simd.h>
#include <complex.h>
#include <math.h>
#include <stdio.h>

enum { kinds=7, directions=2, frequencies=3, count=kinds*directions*frequencies,
       nodes=16, warmup=1024, observe=512, releaseSteps=1024 };
static const double dt=4.; // ps. L in pH, C in pF, energy in pJ.
static const size_t fieldBytes=count*nodes*sizeof(simd_float4);
static const size_t stateBytes=count*sizeof(simd_float4);
static const simd_float4 guard={2.25f,-3.125f,1.5f,-4.f};
typedef struct { simd_uint4 path; simd_float4 drive; simd_uint4 offset; } Branch;
_Static_assert(sizeof(Branch)==48, "Branch ABI");
typedef struct { const char *name; double r,l,c; } Circuit;
static const Circuit circuits[kinds]={
    {"R",24,0,0}, {"L",0,820,0}, {"C",0,0,1.6}, {"RL",24,820,0},
    {"RC",24,0,1.6}, {"LC",0,820,1.6}, {"RLC",24,820,1.6}
};
static Branch branches[count];
static simd_float2 edges[count*4];
static int used[count*nodes]; // 1 for X, 2 for Y, zero for unused nodes
typedef struct {
    double complex z, ref;
    double transfer, current, voltage, kcl, kvl, energy, finalEnergy, dissipated;
} Result;
static Result results[count];

static void require(int ok, const char *message) {
    if(!ok) { fprintf(stderr, "%s\n", message); exit(1); }
}
static unsigned period(unsigned b) { return 32u << (b/(2*kinds)); }
static double omega(unsigned b) { return 2*M_PI/period(b); }

static void prepare(void) {
    // Separate float4 storage per branch, asymmetric gains and lengths.
    const simd_float2 sample[2][4]={
        {{.11,67},{.34,31},{.18,82},{0,0}},
        {{.27,23},{.14,76},{.37,34},{.09,51}}
    };
    unsigned offset=0;
    for(unsigned b=0;b<count;b++) {
        unsigned d=(b/kinds)%2, n=3+d, stride=d?4:1, start=b*nodes+1;
        Circuit c=circuits[b%kinds];
        double a=2*c.l/dt, z=c.c?dt/(2*c.c):0, coupling=0;
        for(unsigned i=0;i<n;i++) {
            simd_float2 edge=sample[d][i];
            edges[offset+i]=edge;
            coupling+=(double)edge.x*edge.y;
            used[start+i*stride]=1+d;
        }
        branches[b]=(Branch){{start,stride,d,n},
            {a,z,1/(c.r+a+z+coupling/2),coupling},{offset,0,0,0}};
        offset+=n;
    }
}

// The imposed pre-correction voltage is independent of the circuit response.
static float excitation(unsigned b, unsigned t, unsigned i, bool driven) {
    Branch k=branches[b];
    unsigned n=k.path.w;
    double v=driven?cos(omega(b)*t+.47*b):.7;
    return (float)(v * (2.*(i+1)/(n*(n+1))) / edges[k.offset.x+i].x);
}

static void initialize(simd_float4 *e, simd_float4 *s, unsigned steps, bool driven) {
    memset(s,0,stateBytes);
    for(unsigned t=0;t<=(driven?steps:0);t++) {
        simd_float4 *frame=e+t*(count*nodes);
        for(unsigned i=0;i<count*nodes;i++) frame[i]=guard;
        for(unsigned b=0;b<count;b++) {
            Circuit c=circuits[b%kinds];
            simd_uint4 p=branches[b].path;
            for(unsigned j=0;j<p.w;j++)
                frame[p.x+j*p.y][p.z]=driven&&!t?0:excitation(b,t,j,driven);
            if(!driven) s[b]=(simd_float4){.7,c.l?.008:0,c.c?-.35:0,0};
        }
    }
}

static double energy(unsigned b, const simd_float4 *e, simd_float4 state) {
    Circuit c=circuits[b%kinds];
    Branch k=branches[b];
    simd_uint4 p=k.path;
    double twice=c.l*state.y*state.y+c.c*state.z*state.z;
    for(unsigned j=0;j<p.w;j++) {
        simd_float2 edge=edges[k.offset.x+j];
        double v=(double)edge.x*e[p.x+j*p.y][p.z];
        double capacitance=dt/((double)edge.x*edge.y);
        twice+=capacitance*v*v;
    }
    return .5*twice;
}

static void analyze(const simd_float4 *fields, const simd_float4 *states, unsigned steps, bool driven) {
    for(unsigned t=1;t<=steps;t++) {
        const simd_float4 *e=fields+t*(count*nodes);
        for(unsigned i=0;i<count*nodes;i++) for(int d=0;d<4;d++) {
            require(isfinite(e[i][d]), "Nonfinite E field");
            require(used[i]==d+1 || e[i][d]==guard[d], "Out-of-path field changed");
        }
    }
    for(unsigned b=0;b<count;b++) {
        Circuit c=circuits[b%kinds];
        Branch k=branches[b];
        simd_uint4 p=k.path;
        Result *r=&results[b];
        double initial=energy(b,fields,states[b]), loss=0;
        double complex vf=0, vt=0, vm=0, im=0;
        for(unsigned t=1;t<=steps;t++) {
            const simd_float4 *before=fields+(t-1)*(count*nodes);
            const simd_float4 *after=before+count*nodes;
            simd_float4 old=states[(t-1)*count+b], now=states[t*count+b];
            for(int lane=0;lane<4;lane++) require(isfinite(now[lane]),"Nonfinite branch state");
            double v=0, vOld=0, freeV=0, current=0, branchI[4];
            for(unsigned j=0;j<p.w;j++) {
                simd_float2 edge=edges[k.offset.x+j];
                unsigned node=p.x+j*p.y;
                double prev=before[node][p.z], field=after[node][p.z];
                double ext=driven?excitation(b,t,j,true):prev;
                v+=edge.x*field;
                vOld+=edge.x*prev;
                freeV+=edge.x*ext;
                branchI[j]=(ext-field)/edge.y;
                current+=branchI[j]/p.w;
            }
            for(unsigned j=0;j<p.w;j++) r->current=fmax(r->current,fabs(branchI[j]-current));
            double mid=.5*(v+vOld);
            r->voltage=fmax(r->voltage,fabs(now.x-v));
            if(c.l) r->kcl=fmax(r->kcl,fabs(.5*(now.y+old.y)-current));
            if(c.c) r->kcl=fmax(r->kcl,fabs(c.c*(now.z-old.z)/dt-current));
            double drop=c.r*current+c.l*(now.y-old.y)/dt+.5*(now.z+old.z);
            r->kvl=fmax(r->kvl,fabs(mid-drop));
            if(!driven) {
                loss+=dt*c.r*current*current;
                double stored=energy(b,after,now);
                r->energy=fmax(r->energy,fabs(stored+loss-initial)/initial);
                r->finalEnergy=stored/initial;
                r->dissipated=loss/initial;
            } else if(t>warmup) {
                double complex basis=cexp(-I*omega(b)*t);
                vf+=freeV*basis;
                vt+=v*basis;
                vm+=mid*basis;
                im+=current*basis;
            }
        }
        if(!driven) continue;
        // Frequency-domain reference. Trapezoidal integration maps j*w to
        // j*(2/dt)*tan(theta/2). The grid subtracts K i_(n-1/2) from v_free.
        double w=2/dt*tan(omega(b)/2);
        double complex z=c.r+I*(w*c.l-(c.c?1/(w*c.c):0));
        double coupling=0;
        for(unsigned j=0;j<p.w;j++) {
            simd_float2 edge=edges[k.offset.x+j];
            coupling+=(double)edge.x*edge.y;
        }
        double complex expected=z/(z+coupling*.5*(1.+cexp(-I*omega(b))));
        r->ref=z;
        r->z=vm/im;
        r->transfer=cabs(vt/vf-expected);
    }
}

static void run(id<MTLDevice> device, id<MTLComputePipelineState> pipeline, bool driven) {
    const unsigned steps=driven?warmup+observe:releaseSteps;
    id<MTLCommandQueue> queue=[device newCommandQueue];
    const MTLResourceOptions opt=MTLResourceStorageModeShared;
    id<MTLBuffer> field=[device newBufferWithLength:(steps+1)*fieldBytes options:opt];
    id<MTLBuffer> states=[device newBufferWithLength:(steps+1)*stateBytes options:opt];
    require(field&&states&&queue,"Cannot allocate Metal recording buffers");
    initialize(field.contents,states.contents,steps,driven);
    id<MTLBuffer> liveE=driven?field:[device newBufferWithBytes:field.contents length:fieldBytes options:opt];
    id<MTLBuffer> liveS=[device newBufferWithBytes:states.contents length:stateBytes options:opt];
    id<MTLBuffer> paths=[device newBufferWithBytes:branches length:sizeof(branches) options:opt];
    id<MTLBuffer> weights=[device newBufferWithBytes:edges length:sizeof(edges) options:opt];
    require(liveE&&liveS&&paths&&weights,"Cannot allocate Metal branch buffers");
    for(unsigned start=1;start<=steps;start+=64) @autoreleasepool {
        id<MTLCommandBuffer> command=[queue commandBuffer];
        for(unsigned t=start;t<start+64 && t<=steps;t++) {
            id<MTLComputeCommandEncoder> enc=[command computeCommandEncoder];
            [enc setComputePipelineState:pipeline];
            [enc setBuffer:liveE offset:driven?t*fieldBytes:0 atIndex:0];
            [enc setBuffer:paths offset:0 atIndex:12];
            [enc setBuffer:weights offset:0 atIndex:13];
            [enc setBuffer:liveS offset:0 atIndex:14];
            [enc dispatchThreads:MTLSizeMake(count,1,1) threadsPerThreadgroup:MTLSizeMake(32,1,1)];
            [enc endEncoding];
            // Copy the raw state for inspection. No extra compute kernels.
            id<MTLBlitCommandEncoder> record=[command blitCommandEncoder];
            [record copyFromBuffer:liveS sourceOffset:0 toBuffer:states destinationOffset:t*stateBytes size:stateBytes];
            if(!driven) [record copyFromBuffer:liveE sourceOffset:0 toBuffer:field destinationOffset:t*fieldBytes size:fieldBytes];
            [record endEncoding];
        }
        [command commit];
        [command waitUntilCompleted];
        require(command.status==MTLCommandBufferStatusCompleted,
                command.error.localizedDescription.UTF8String ?: "Failed GPU command");
    }
    analyze(field.contents, states.contents, steps, driven);
}

int main(int argc, char **argv) {
    @autoreleasepool {
        require(argc==2,"Pass the path to fields.metal");
        NSError *error=nil;
        NSString *source=[NSString stringWithContentsOfFile:@(argv[1]) encoding:NSUTF8StringEncoding error:&error];
        require(source!=nil,error.localizedDescription.UTF8String ?: "Missing Metal source");
        id<MTLDevice> gpu=MTLCreateSystemDefaultDevice();
        require(gpu!=nil,"No Metal device available");
        id<MTLLibrary> library=[gpu newLibraryWithSource:source options:nil error:&error];
        require(library!=nil,error.localizedDescription.UTF8String ?: "Cannot compile Metal");
        id<MTLFunction> fn=[library newFunctionWithName:@"update_components"];
        require(fn!=nil,"Missing production update_components");
        id<MTLComputePipelineState> pipeline=[gpu newComputePipelineStateWithFunction:fn error:&error];
        require(pipeline!=nil,error.localizedDescription.UTF8String ?: "Cannot create kernel");
        fprintf(stderr,"Device %s, %u branches, %u forced + %u free steps\n",
                gpu.name.UTF8String,count,warmup+observe,releaseSteps);
        prepare();
        run(gpu,pipeline,true);
        run(gpu,pipeline,false);
        puts("load,axis,edges,period_steps,f_mhz,r_ohm,l_ph,c_pf,ref_re_ohm,ref_im_ohm,gpu_re_ohm,gpu_im_ohm,relative_z_error,abs_transfer_error,max_edge_mismatch_a,max_state_mismatch_v,max_current_residual_a,max_kvl_residual_v,max_energy_residual,final_energy_fraction,dissipated_fraction,continuous_im_ohm,relative_continuous_z_error");
        bool ok=true;
        for(unsigned b=0;b<count;b++) {
            Circuit c=circuits[b%kinds];
            Branch k=branches[b];
            Result r=results[b];
            double err=cabs(r.z-r.ref)/cabs(r.ref);
            double physical=omega(b)/dt;
            double complex continuous=c.r+I*(physical*c.l-(c.c?1/(physical*c.c):0));
            printf("%s,%c,%u,%u,%.9g,%.9g,%.9g,%.9g,%.10g,%.10g,%.10g,%.10g,%.8g,%.8g,%.8g,%.8g,%.8g,%.8g,%.8g,%.8g,%.8g,%.10g,%.8g\n",
                   c.name,k.path.z?'y':'x',k.path.w,period(b),1e6/(dt*period(b)),c.r,c.l,c.c,
                   creal(r.ref),cimag(r.ref),creal(r.z),cimag(r.z),err,r.transfer,r.current,r.voltage,
                   r.kcl,r.kvl,r.energy,r.finalEnergy,r.dissipated,
                   cimag(continuous),cabs(r.z-continuous)/cabs(continuous));
            if(!(err<=5e-4 && r.transfer<=2e-5 && r.current<=2e-6 && r.voltage<=5e-5 &&
                 r.kcl<=2e-6 && r.kvl<=5e-5 && r.energy<=5e-4)) {
                fprintf(stderr,"Failed %s %c, period %u\n",c.name,k.path.z?'y':'x',period(b));
                ok=false;
            }
        }
        return ok?0:1;
    }
}
