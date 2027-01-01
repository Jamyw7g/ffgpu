// Compile the two MSL files independently, using the actual entry points.
#pragma once
#import <Metal/Metal.h>
#include "package.hpp"

static id<MTLFunction> metalFunction(id<MTLDevice> device, NSString *dir, Dict code) {
    auto bytes = file(dir, code[@"file"]);
    auto source = [[NSString alloc] initWithData:bytes encoding:NSUTF8StringEncoding];
    if (!source)
        throw std::runtime_error("Expected UTF-8 Metal source");
    NSError *error = nil;
    auto library = [device newLibraryWithSource:source options:nil error:&error];
    if (!library)
        throw std::runtime_error(error.localizedDescription.UTF8String);
    auto function = [library newFunctionWithName:code[@"entry"]];
    if (!function)
        throw std::runtime_error("Missing Metal entry point");
    return function;
}

static inline Bytes metalPicture(const PicturePackage &f) {
    auto device = MTLCreateSystemDefaultDevice();
    if (!device)
        throw std::runtime_error("No Metal device");
    auto entry = [&](unsigned i) { return metalFunction(device, f.dir, f.code(i, @"metal")); };
    auto texture = [&](unsigned w, unsigned h, MTLTextureUsage usage) {
        auto desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                                       width:w
                                                                      height:h
                                                                   mipmapped:NO];
        desc.usage = usage;
        desc.storageMode = MTLStorageModeShared;
        auto result = [device newTextureWithDescriptor:desc];
        if (!result)
            throw std::runtime_error("Could not allocate a Metal texture");
        return result;
    };
    auto target = texture(f.width, f.height, MTLTextureUsageRenderTarget);
    auto desc = [MTLRenderPipelineDescriptor new];
    desc.vertexFunction = entry(0);
    desc.fragmentFunction = entry(1);
    desc.colorAttachments[0].pixelFormat = target.pixelFormat;
    NSError *error = nil;
    auto pipeline = [device newRenderPipelineStateWithDescriptor:desc error:&error];
    if (!pipeline)
        throw std::runtime_error(error.localizedDescription.UTF8String);
    auto queue = [device newCommandQueue];
    auto command = [queue commandBuffer];
    auto pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = target;
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    auto enc = [command renderCommandEncoderWithDescriptor:pass];
    [enc setRenderPipelineState:pipeline];
    unsigned i = 0;
    for (Dict img in f.images) {
        unsigned w = [img[@"width"] unsignedIntValue], h = [img[@"height"] unsignedIntValue];
        auto tex = texture(w, h, MTLTextureUsageShaderRead);
        NSData *data = img[@"rgba"];
        [tex replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:data.bytes bytesPerRow:4 * w];
        [enc setFragmentTexture:tex atIndex:f.binding(i++)];
    }
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
    [command commit];
    [command waitUntilCompleted];
    if (command.error)
        throw std::runtime_error(command.error.localizedDescription.UTF8String);
    std::vector<uint8_t> rgba(f.width * f.height * 4);
    [target getBytes:rgba.data()
         bytesPerRow:f.width * 4
          fromRegion:MTLRegionMake2D(0, 0, f.width, f.height)
         mipmapLevel:0];
    return rgba;
}

static inline Frame metalScene(const ScenePackage &s) {
    auto device = MTLCreateSystemDefaultDevice();
    if (!device)
        throw std::runtime_error("Missing Metal device");
    NSMutableDictionary<NSString *, id<MTLBuffer>> *buffers = [NSMutableDictionary dictionary];
    auto buffer = [&](NSString *name) {
        if (!buffers[name]) {
            NSData *data = s.assets[name];
            auto result =
                [device newBufferWithBytes:data.bytes length:data.length options:MTLResourceStorageModeShared];
            if (!result)
                throw std::runtime_error("Could not allocate a Metal buffer");
            buffers[name] = result;
        }
        return buffers[name];
    };
    auto texture = [&](unsigned w, unsigned h, MTLPixelFormat format, MTLTextureUsage usage) {
        auto d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format width:w height:h mipmapped:NO];
        d.usage = usage;
        d.storageMode = (usage & MTLTextureUsageRenderTarget) ? MTLStorageModePrivate : MTLStorageModeShared;
        auto result = [device newTextureWithDescriptor:d];
        if (!result)
            throw std::runtime_error("Could not allocate a Metal texture");
        return result;
    };
    MTLTextureUsage usage = MTLTextureUsageRenderTarget;
    if (s.supersampled())
        usage = MTLTextureUsage(usage | MTLTextureUsageShaderRead);
    auto target = texture(s.rasterWidth, s.rasterHeight, MTLPixelFormatRGBA8Unorm, usage);
    auto depth = texture(s.rasterWidth, s.rasterHeight, MTLPixelFormatDepth32Float, usage);
    NSMutableArray *images = [NSMutableArray array];
    for (Dict t in s.textures) {
        unsigned w = number(t[@"width"]), h = number(t[@"height"]);
        auto image = texture(w, h, MTLPixelFormatRGBA8Unorm, MTLTextureUsageShaderRead);
        [image replaceRegion:MTLRegionMake2D(0, 0, w, h)
                 mipmapLevel:0
                   withBytes:s.assets[t[@"file"]].bytes
                 bytesPerRow:w * 4];
        [images addObject:image];
    }
    auto queue = [device newCommandQueue];
    auto cmd = [queue commandBuffer];
    auto pass = [MTLRenderPassDescriptor new];
    auto color = pass.colorAttachments[0];
    color.texture = target;
    color.clearColor = MTLClearColorMake(s.clear[0], s.clear[1], s.clear[2], s.clear[3]);
    color.loadAction = MTLLoadActionClear;
    color.storeAction = MTLStoreActionStore;
    pass.depthAttachment.texture = depth;
    pass.depthAttachment.clearDepth = 1;
    pass.depthAttachment.loadAction = MTLLoadActionClear;
    pass.depthAttachment.storeAction = MTLStoreActionStore;
    auto enc = [cmd renderCommandEncoderWithDescriptor:pass];
    auto layout = [MTLVertexDescriptor new];
    layout.layouts[1].stride = 64;
    unsigned offsets[] = {0, 12, 24, 32, 48};
    MTLVertexFormat formats[] = {MTLVertexFormatFloat3, MTLVertexFormatFloat3, MTLVertexFormatFloat2,
                                 MTLVertexFormatFloat4, MTLVertexFormatFloat4};
    for (int i = 0; i < 5; ++i) {
        layout.attributes[i].bufferIndex = 1;
        layout.attributes[i].format = formats[i];
        layout.attributes[i].offset = offsets[i];
    }
    // Different meshes or materials can share a pipeline.
    NSMutableDictionary<NSNumber *, id<MTLRenderPipelineState>> *pipelines = [NSMutableDictionary dictionary];
    NSMutableDictionary<NSNumber *, id<MTLDepthStencilState>> *depthStates = [NSMutableDictionary dictionary];
    for (Dict d in s.draws) {
        NSNumber *key = @(2 * number(d[@"program"]) + [d[@"blend"] boolValue]);
        if (!pipelines[key]) {
            auto function = [&](unsigned i) { return metalFunction(device, s.dir, s.code(d, i, @"metal")); };
            auto desc = [MTLRenderPipelineDescriptor new];
            desc.vertexDescriptor = layout;
            desc.vertexFunction = function(0);
            desc.fragmentFunction = function(1);
            auto c = desc.colorAttachments[0];
            c.pixelFormat = target.pixelFormat;
            c.blendingEnabled = [d[@"blend"] boolValue];
            c.sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
            c.sourceAlphaBlendFactor = MTLBlendFactorOne;
            c.destinationRGBBlendFactor = c.destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
            desc.depthAttachmentPixelFormat = depth.pixelFormat;
            NSError *err = nil;
            auto state = [device newRenderPipelineStateWithDescriptor:desc error:&err];
            if (!state)
                throw std::runtime_error(err.localizedDescription.UTF8String);
            pipelines[key] = state;
        }
        [enc setRenderPipelineState:pipelines[key]];
        NSNumber *write = d[@"depth_write"];
        if (!depthStates[write]) {
            auto z = [MTLDepthStencilDescriptor new];
            z.depthCompareFunction = s.test ? MTLCompareFunctionLess : MTLCompareFunctionAlways;
            z.depthWriteEnabled = [d[@"depth_write"] boolValue];
            depthStates[write] = [device newDepthStencilStateWithDescriptor:z];
        }
        [enc setDepthStencilState:depthStates[write]];
        auto u = buffer(d[@"uniform"]);
        [enc setVertexBuffer:u offset:0 atIndex:0];
        [enc setFragmentBuffer:u offset:0 atIndex:0];
        Dict m = s.meshes[number(d[@"mesh"])];
        [enc setVertexBuffer:buffer(m[@"vertices"]) offset:0 atIndex:1];
        for (Dict t in d[@"textures"])
            [enc setFragmentTexture:images[number(t[@"texture"])] atIndex:number(t[@"binding"])];
        [enc drawIndexedPrimitives:MTLPrimitiveTypeTriangle
                        indexCount:number(m[@"index_count"])
                         indexType:MTLIndexTypeUInt32
                       indexBuffer:buffer(m[@"indices"])
                 indexBufferOffset:0];
    }
    [enc endEncoding];
    if (s.supersampled()) {
        // Resolve both attachments before the blit, leaving the full raster on the GPU.
        auto highColor = target, highDepth = depth;
        target = texture(s.width, s.height, target.pixelFormat, MTLTextureUsageRenderTarget);
        depth = texture(s.width, s.height, depth.pixelFormat, MTLTextureUsageRenderTarget);
        color.texture = target;
        pass.depthAttachment.texture = depth;
        auto desc = [MTLRenderPipelineDescriptor new];
        desc.vertexFunction = metalFunction(device, s.dir, s.resolveCode(0, @"metal"));
        desc.fragmentFunction = metalFunction(device, s.dir, s.resolveCode(1, @"metal"));
        desc.colorAttachments[0].pixelFormat = target.pixelFormat;
        desc.depthAttachmentPixelFormat = depth.pixelFormat;
        NSError *err = nil;
        auto pipeline = [device newRenderPipelineStateWithDescriptor:desc error:&err];
        if (!pipeline)
            throw std::runtime_error(err.localizedDescription.UTF8String);
        auto z = [MTLDepthStencilDescriptor new];
        z.depthCompareFunction = MTLCompareFunctionAlways;
        z.depthWriteEnabled = YES;
        enc = [cmd renderCommandEncoderWithDescriptor:pass];
        [enc setRenderPipelineState:pipeline];
        [enc setDepthStencilState:[device newDepthStencilStateWithDescriptor:z]];
        [enc setFragmentTexture:highColor atIndex:0];
        [enc setFragmentTexture:highDepth atIndex:1];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [enc endEncoding];
    }
    auto blit = [cmd blitCommandEncoder];
    unsigned pitch = (s.width * 4 + 255) & ~255u;
    auto copy = [&](id<MTLTexture> tex) {
        auto buf = [device newBufferWithLength:pitch * s.height options:MTLResourceStorageModeShared];
        if (!buf)
            throw std::runtime_error("Cannot allocate Metal staging buffer");
        [blit copyFromTexture:tex
                         sourceSlice:0
                         sourceLevel:0
                        sourceOrigin:MTLOriginMake(0, 0, 0)
                          sourceSize:MTLSizeMake(s.width, s.height, 1)
                            toBuffer:buf
                   destinationOffset:0
              destinationBytesPerRow:pitch
            destinationBytesPerImage:pitch * s.height];
        return buf;
    };
    auto pixels = copy(target), values = copy(depth);
    [blit endEncoding];
    [cmd commit];
    [cmd waitUntilCompleted];
    if (cmd.error)
        throw std::runtime_error(cmd.error.localizedDescription.UTF8String);
    std::vector<uint8_t> bytes(s.width * s.height * 4);
    std::vector<float> z(s.width * s.height);
    for (unsigned i = 0; i < s.height; ++i) {
        memcpy(&bytes[4 * i * s.width], (const uint8_t *)pixels.contents + pitch * i, s.width * 4);
        memcpy(&z[i * s.width], (const uint8_t *)values.contents + pitch * i, s.width * 4);
    }
    return {std::move(bytes), std::move(z)};
}
