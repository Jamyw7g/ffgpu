// Common file and manifest handling for trusted FFGPU exports on macOS.
// This example needs no FFGPU, wgpu or shader translator at runtime.
#pragma once
#import <Foundation/Foundation.h>
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

using Dict = NSDictionary<NSString *, id> *;
using Bytes = std::vector<uint8_t>;

static inline unsigned number(id obj) {
    return [obj unsignedIntValue];
}

static inline NSData *file(NSString *dir, NSString *name) {
    if (![name isKindOfClass:NSString.class] || ![name isEqual:name.lastPathComponent] || [name isEqual:@"."] ||
        [name isEqual:@".."])
        throw std::runtime_error("Expected a local package filename");
    NSString *path = [dir stringByAppendingPathComponent:name];
    NSData *data = [NSData dataWithContentsOfFile:path];
    if (!data)
        throw std::runtime_error(std::string("Could not open ") + path.UTF8String);
    return data;
}

static inline id parseJSON(NSData *data) {
    NSError *err = nil;
    id value = [NSJSONSerialization JSONObjectWithData:data options:0 error:&err];
    if (!value)
        throw std::runtime_error(err.localizedDescription.UTF8String);
    return value;
}

static inline Dict json(NSString *dir, NSString *name) {
    id obj = parseJSON(file(dir, name));
    if (![obj isKindOfClass:NSDictionary.class])
        throw std::runtime_error("Expected a JSON object");
    return obj;
}

static inline Dict shader(Dict stage, NSString *target) {
    for (Dict item in stage[@"shaders"])
        if ([item[@"target"] isEqual:target])
            return item;
    throw std::runtime_error(std::string("Missing shader. Rebuild with -t ") + target.UTF8String);
}

static inline void checkSize(unsigned w, unsigned h) {
    if (!w || !h || w > 16384 || h > 16384)
        throw std::runtime_error("Width and height must be in 1..16384");
}

struct Frame {
    Bytes rgba;
    std::vector<float> depth;
};

struct GraphicsPackage {
    NSString *dir;
    Dict spec;
    unsigned width, height;
    GraphicsPackage(NSString *path, Dict m, NSString *kind)
        : dir(path), spec(m), width(number(m[@"output"][@"width"])), height(number(m[@"output"][@"height"])) {
        if (number(m[@"version"]) != 1 || ![m[@"kind"] isEqual:kind] ||
            ![m[@"output"][@"format"] isEqual:@"rgba8unorm"])
            throw std::runtime_error("Expected a v1 RGBA8 graphics package");
        checkSize(width, height);
    }
};

struct PicturePackage : GraphicsPackage {
    // Input pixels are tightly packed, straight-alpha RGBA8 in top-to-bottom order.
    NSArray *images;
    PicturePackage(NSString *path, Dict m, NSArray *inputs)
        : GraphicsPackage(path, m, @"render"), images(inputs) {
        if (images.count != [spec[@"inputs"] count] || [spec[@"stages"] count] != 2)
            throw std::runtime_error("Check the number of images against manifest.inputs");
        for (Dict img in images) {
            auto w = number(img[@"width"]), h = number(img[@"height"]);
            checkSize(w, h);
            if ([img[@"rgba"] length] != 4 * w * h)
                throw std::runtime_error("Unexpected RGBA8 size");
        }
    }
    Dict code(unsigned stage, NSString *backend) const { return shader(spec[@"stages"][stage], backend); }
    unsigned binding(unsigned i) const { return number(spec[@"inputs"][i][@"binding"]); }
};

struct ScenePackage : GraphicsPackage {
    std::array<float, 4> clear;
    bool test, generic;
    unsigned rasterWidth, rasterHeight;
    bool supersampled() const { return rasterWidth != width; }
    Dict resolveCode(unsigned stage, NSString *target) const {
        return selectShader(spec[@"resolve"][@"stages"][stage], target);
    }
    NSArray *draws, *meshes, *textures;
    NSMutableDictionary<NSString *, NSData *> *assets = [NSMutableDictionary dictionary];
    // Tests may substitute another compiler's SPIR-V here.
    Dict (*selectShader)(Dict, NSString *) = shader;

    ScenePackage(NSString *path, Dict m, bool useGeneric = false, std::optional<float> time = {})
        : GraphicsPackage(path, m, @"scene"), test([m[@"depth"][@"compare"] isEqual:@"less"]),
          generic(useGeneric), draws(m[@"draws"]), meshes(m[@"meshes"]), textures(m[@"textures"]) {
        if (![spec[@"depth"][@"format"] isEqual:@"depth32float"] || !draws.count ||
            number(spec[@"geometry"][@"stride"]) != 64 || number(spec[@"uniform"][@"bytes"]) != 560 ||
            ![spec[@"geometry"][@"index_format"] isEqual:@"uint32"] || [spec[@"output"][@"clear"] count] != 4)
            throw std::runtime_error("Unexpected v1 scene layout");
        const unsigned samples = m[@"samples_per_pixel"] ? number(m[@"samples_per_pixel"]) : 1;
        rasterWidth = width;
        rasterHeight = height;
        if (samples != 1) {
            Dict resolve = m[@"resolve"];
            unsigned grid = number(resolve[@"grid"]);
            if ((grid != 2 && grid != 4) || grid * grid != samples ||
                number(resolve[@"width"]) != width * grid || number(resolve[@"height"]) != height * grid ||
                number(resolve[@"color_binding"]) != 0 || number(resolve[@"depth_binding"]) != 1 ||
                [resolve[@"stages"] count] != 2)
                throw std::runtime_error("Invalid supersampling settings");
            rasterWidth *= grid;
            rasterHeight *= grid;
            checkSize(rasterWidth, rasterHeight);
        }
        for (unsigned i = 0; i < 4; ++i)
            clear[i] = [spec[@"output"][@"clear"][i] floatValue];

        auto load = [&](NSString *name, size_t bytes) {
            NSData *data = file(dir, name);
            if (!bytes || data.length != bytes)
                throw std::runtime_error("Bad size for " + std::string(name.UTF8String));
            assets[name] = data;
            return data;
        };
        for (Dict mesh in meshes) {
            size_t count = number(mesh[@"index_count"]), vertices = number(mesh[@"vertex_count"]);
            load(mesh[@"vertices"], vertices * 64);
            NSData *indices = load(mesh[@"indices"], count * 4);
            auto index = static_cast<const uint32_t *>(indices.bytes);
            if (count % 3 || *std::max_element(index, index + count) >= vertices)
                throw std::runtime_error("Invalid triangle indices");
        }
        for (Dict t in textures) {
            unsigned w = number(t[@"width"]), h = number(t[@"height"]);
            checkSize(w, h);
            load(t[@"file"], w * h * 4);
        }
        for (Dict d in draws) {
            if (number(d[@"mesh"]) >= meshes.count || number(d[@"program"]) >= [spec[@"programs"] count])
                throw std::runtime_error("Missing mesh or program");
            for (Dict t in d[@"textures"]) {
                unsigned b = number(t[@"binding"]);
                if (!b || b > 5 || number(t[@"texture"]) >= textures.count)
                    throw std::runtime_error("Invalid scene texture binding");
            }
            NSData *block = load(d[@"uniform"], number(spec[@"uniform"][@"bytes"]));
            if (time) {
                // The same uniform block goes to both shader stages.
                auto offset = number(spec[@"uniform"][@"offsets"][@"time"]);
                if (offset != 204)
                    throw std::runtime_error("Unexpected time offset");
                NSMutableData *copy = [block mutableCopy];
                [copy replaceBytesInRange:NSMakeRange(offset, sizeof(float)) withBytes:&*time];
                assets[d[@"uniform"]] = copy;
            }
        }
    }
    Dict code(Dict d, unsigned stage, NSString *target) const {
        Dict program = spec[@"programs"][number(d[@"program"])];
        if (generic && program[@"generic"])
            program = program[@"generic"];
        if ([program[@"stages"] count] != 2)
            throw std::runtime_error("Expected vertex and fragment stages");
        return selectShader(program[@"stages"][stage], target);
    }
};
