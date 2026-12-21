#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

typedef struct {
    uint32_t nx, ny, nz, port_xy, low, high, step, min_steps;
    float drive; uint32_t count; float loss, dz; uint32_t extra_loss;
} Config;
typedef void (*Progress)(uint32_t, uint32_t);
static int failed(char *err, NSString *reason) {
    snprintf(err, 2048, "%s", reason.UTF8String ?: "Metal error");
    return 1;
}

// No runtime dependencies outside the macOS system frameworks. The source
// string is embedded by the Rust build, never supplied by an input project.
int run_metal(const char *source, Config p, const float *material, const float *axis, const float *ports, const float *loss,
              const void *branches, uint32_t nbranches, const float *edges, uint32_t nedges,
              uint32_t nominal_steps, uint32_t steps, const float *wave, float *trace, float coupled_z0,
              const uint32_t *indices, uint32_t nindices, const float *phasors,
              uint32_t interval, float *fields, Progress progress, char *err) {
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return failed(err, @"本机没有可用的 Metal 设备");
        NSError *error = nil;
        NSString *text = [NSString stringWithUTF8String:source];
        id<MTLLibrary> library = [device newLibraryWithSource:text options:nil error:&error];
        if (!library) return failed(err, error.localizedDescription);
        id<MTLComputePipelineState> h = [device newComputePipelineStateWithFunction:
            [library newFunctionWithName:@"update_h"] error:&error];
        if (!h) return failed(err, error.localizedDescription);
        id<MTLComputePipelineState> e = [device newComputePipelineStateWithFunction:
            [library newFunctionWithName:@"update_e"] error:&error];
        if (!e) return failed(err, error.localizedDescription);
        id<MTLCommandQueue> queue = [device newCommandQueue];
        NSUInteger bytes = (NSUInteger)p.nx*p.ny*p.nz*16;
        const BOOL coupled=coupled_z0>0;
        const uint32_t slices=(p.high-p.low)*p.count;
        const uint32_t stride=coupled ? 4 : slices;
        NSUInteger outSize=(NSUInteger)steps*stride*sizeof(float);
        id<MTLBuffer> buffers[20] = {nil};
        id<MTLComputePipelineState> portSolve=nil;
        if(coupled) {
            portSolve=[device newComputePipelineStateWithFunction:
                [library newFunctionWithName:@"update_port"] error:&error];
            if (!portSolve) return failed(err, error.localizedDescription);
            for(uint32_t j=0;j<p.count;j++)
                if (!(ports[2*j]>0) || !(ports[2*j+1]>0))
                    return failed(err, @"端口网格存在无效权重");
        }
        buffers[19]=[device newBufferWithLength:(coupled ? slices : 1)*sizeof(float)
            options:MTLResourceStorageModeShared];
        if(!buffers[19]) return failed(err, @"Metal 端口缓冲区分配失败");
        id<MTLComputePipelineState> monitor = nil;
        if (nindices) {
            monitor = [device newComputePipelineStateWithFunction:
                [library newFunctionWithName:@"record_fields"] error:&error];
            if (!monitor) return failed(err, error.localizedDescription);
            buffers[15]=[device newBufferWithBytes:indices length:nindices*4 options:MTLResourceStorageModeShared];
            buffers[16]=[device newBufferWithBytes:phasors length:steps*16 options:MTLResourceStorageModeShared];
            buffers[17]=[device newBufferWithLength:nindices*64 options:MTLResourceStorageModeShared];
            if (!buffers[15] || !buffers[16] || !buffers[17] || !interval)
                return failed(err, @"Metal 场观测缓冲区分配失败");
            memset(buffers[17].contents,0,nindices*64);
        }
        id<MTLComputePipelineState> loads = nil;
        if (nbranches) {
            loads = [device newComputePipelineStateWithFunction:
                [library newFunctionWithName:@"update_components"] error:&error];
            if (!loads) return failed(err, error.localizedDescription);
            buffers[12] = [device newBufferWithBytes:branches length:nbranches*48 options:MTLResourceStorageModeShared];
            buffers[13] = [device newBufferWithBytes:edges length:nedges*8 options:MTLResourceStorageModeShared];
            buffers[14] = [device newBufferWithLength:nbranches*16 options:MTLResourceStorageModeShared];
            if (!buffers[12] || !buffers[13] || !buffers[14]) return failed(err, @"Metal 贴片分配失败");
            memset(buffers[14].contents, 0, nbranches*16);
        }
        for (int i=0;i<6;++i) {
            buffers[i] = [device newBufferWithLength:bytes options:MTLResourceStorageModeShared];
            if (!buffers[i]) return failed(err, @"Metal 场分配失败");
            memset(buffers[i].contents,0,bytes);
        }
        buffers[6] = [device newBufferWithBytes:material length:bytes options:MTLResourceStorageModeShared];
        buffers[7] = [device newBufferWithBytes:axis length:(p.nx+p.ny+p.nz)*32 options:MTLResourceStorageModeShared];
        buffers[9] = [device newBufferWithLength:outSize options:MTLResourceStorageModeShared];
        buffers[10] = [device newBufferWithBytes:ports length:p.count*2*sizeof(float) options:MTLResourceStorageModeShared];
        buffers[11] = p.extra_loss ? [device newBufferWithBytes:loss length:bytes options:MTLResourceStorageModeShared] : buffers[6];
        if (!buffers[10] || !buffers[11] || !buffers[6] || !buffers[7] || !buffers[9] || !queue) return failed(err, @"Metal 资源分配失败");
        MTLSize count = MTLSizeMake(p.nx,p.ny,p.nz);
        MTLSize group = MTLSizeMake(32,4,1);
        // Serial compute dispatches form global barriers between Yee half-steps.
        const uint32_t batch=192;
        const uint32_t channels=coupled ? 1 : slices;
        double peak=0;
        for (uint32_t start=0;start<steps;start+=batch) @autoreleasepool {
            id<MTLCommandBuffer> cmd = [queue commandBuffer];
            id<MTLComputeCommandEncoder> enc = [cmd computeCommandEncoder];
            for (int i=0;i<20;i++) if(i!=8 && buffers[i]) [enc setBuffer:buffers[i] offset:0 atIndex:i];
            [enc setBytes:&coupled_z0 length:sizeof(coupled_z0) atIndex:18];
            const uint32_t stop = MIN(start+batch,steps);
            for(uint32_t n=start;n<stop;n++) {
                p.step=n; p.drive=coupled ? wave[n] : wave[n]/(p.dz*(p.high-p.low));
                [enc setBytes:&p length:sizeof(p) atIndex:8];
                [enc setComputePipelineState:h];
                [enc dispatchThreads:count threadsPerThreadgroup:group];
                [enc setComputePipelineState:e];
                [enc dispatchThreads:count threadsPerThreadgroup:group];
                if (coupled) {
                    [enc setComputePipelineState:portSolve];
                    [enc dispatchThreads:MTLSizeMake(1,1,1) threadsPerThreadgroup:MTLSizeMake(1,1,1)];
                }
                if (nbranches) {
                    [enc setComputePipelineState:loads];
                    [enc dispatchThreads:MTLSizeMake(nbranches,1,1)
                         threadsPerThreadgroup:MTLSizeMake(MIN(nbranches,32),1,1)];
                }
                if (nindices && n % interval == 0) {
                    [enc setComputePipelineState:monitor];
                    [enc dispatchThreads:MTLSizeMake(nindices,1,1) threadsPerThreadgroup:MTLSizeMake(128,1,1)];
                }
            }
            [enc endEncoding];
            [cmd commit];
            [cmd waitUntilCompleted];
            if (cmd.status!=MTLCommandBufferStatusCompleted) return failed(err,cmd.error.localizedDescription);
            if (nbranches) {
                const float *state = buffers[14].contents;
                for (uint32_t i=0;i<nbranches*4;i++)
                    if (!isfinite(state[i])) return failed(err, @"贴片状态发散，请检查参数");
            }
            // A quiet port for a full trailing 10% window after the pulse
            // limits the truncation error without a fixed frequency grid.
            const float *port=buffers[9].contents;
            for(uint32_t i=start;i<stop;++i) {
                double v=0;
                for(uint32_t k=0;k<channels;++k) v+=port[i*stride+k];
                if (coupled && !(isfinite(port[i*stride+1]) && isfinite(port[i*stride+2]) &&
                                 isfinite(port[i*stride+3]))) return failed(err,@"射频端口电流异常");
                if (!isfinite(v) || fabs(v)>10.) return failed(err,@"时域场发散，请检查介质和网格");
                peak=fmax(peak,fabs(v));
            }
            if(stop>p.min_steps && peak>1.e-8) {
                double tail=0;
                for(uint32_t i=stop*9/10;i<stop;++i) {
                    double v=0;
                    for(uint32_t k=0;k<channels;++k) v+=port[i*stride+k];
                    tail=fmax(tail,fabs(v));
                }
                // After the ordinary window, an extended run can finish
                // with a factor-of-two margin on the 0.01 acceptance gate.
                const double threshold = stop > nominal_steps ? 0.005 : 0.0005;
                if (tail < peak*threshold) {
                    progress(steps,steps);
                    memcpy(trace,port,(NSUInteger)stop*stride*sizeof(*trace));
                    if (nindices) memcpy(fields,buffers[17].contents,nindices*64);
                    return (int)stop;
                }
            }
            progress(stop,steps);
        }
        memcpy(trace,buffers[9].contents,outSize);
        if (nindices) memcpy(fields,buffers[17].contents,nindices*64);
        return (int)steps;
    }
}
