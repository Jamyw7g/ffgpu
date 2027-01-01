// PNG output and image input using the macOS frameworks, independent of FFGPU.
#pragma once
#include "package.hpp"
#import <CoreGraphics/CoreGraphics.h>
#import <ImageIO/ImageIO.h>

static void createParents(NSString *path) {
    auto parent = path.stringByDeletingLastPathComponent;
    if (!parent.length)
        return;
    NSError *error = nil;
    if (![NSFileManager.defaultManager createDirectoryAtPath:parent
                                 withIntermediateDirectories:YES
                                                  attributes:nil
                                                       error:&error])
        throw std::runtime_error(error.localizedDescription.UTF8String);
}

static void savePNG(NSString *path, unsigned w, unsigned h, const Bytes &rgba) {
    if (rgba.size() != size_t(w) * h * 4)
        throw std::runtime_error("Invalid output length");
    createParents(path);
    auto space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    auto provider = CGDataProviderCreateWithData(nullptr, rgba.data(), rgba.size(), nullptr);
    auto image =
        CGImageCreate(w, h, 8, 32, w * 4, space, kCGBitmapByteOrder32Big | (CGBitmapInfo)kCGImageAlphaLast,
                      provider, nullptr, false, kCGRenderingIntentDefault);
    CGDataProviderRelease(provider);
    CGColorSpaceRelease(space);
    if (!image)
        throw std::runtime_error("Could not create output image");
    auto url = [NSURL fileURLWithPath:path];
    auto dest = CGImageDestinationCreateWithURL((__bridge CFURLRef)url, CFSTR("public.png"), 1, nullptr);
    if (dest)
        CGImageDestinationAddImage(dest, image, nullptr);
    CGImageRelease(image);
    bool written = dest && CGImageDestinationFinalize(dest);
    if (dest)
        CFRelease(dest);
    if (!written)
        throw std::runtime_error("Could not write PNG");
}

static inline Dict openImage(NSString *path) {
    auto url = [NSURL fileURLWithPath:path];
    auto src = CGImageSourceCreateWithURL((__bridge CFURLRef)url, nullptr);
    if (!src)
        throw std::runtime_error("Could not open input image");
    auto image = CGImageSourceCreateImageAtIndex(src, 0, nullptr);
    CFRelease(src);
    if (!image)
        throw std::runtime_error("Could not decode input image");
    auto w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (!w || !h || w > 16384 || h > 16384) {
        CGImageRelease(image);
        throw std::runtime_error("Input size must be within 1..16384 pixels per axis");
    }
    auto data = [NSMutableData dataWithLength:w * h * 4];
    auto pixels = (uint8_t *)data.mutableBytes;
    auto alpha = CGImageGetAlphaInfo(image);
    auto order = CGImageGetBitmapInfo(image) & kCGBitmapByteOrderMask;
    if (CGImageGetBitsPerComponent(image) == 8 && CGImageGetBitsPerPixel(image) == 32 &&
        alpha == kCGImageAlphaLast &&
        (order == kCGBitmapByteOrder32Big || order == kCGBitmapByteOrderDefault)) {
        // An RGBA8 PNG from the CLI can be uploaded without premultiplication.
        auto original = CGDataProviderCopyData(CGImageGetDataProvider(image));
        size_t pitch = CGImageGetBytesPerRow(image);
        if (!original || size_t(CFDataGetLength(original)) < pitch * h) {
            if (original)
                CFRelease(original);
            CGImageRelease(image);
            throw std::runtime_error("Incomplete image data");
        }
        for (size_t y = 0; y < h; ++y)
            memcpy(pixels + y * w * 4, CFDataGetBytePtr(original) + y * pitch, w * 4);
        CFRelease(original);
    } else {
        // Normalize other formats to sRGB, then undo Core Graphics premultiplication.
        auto space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        auto ctx =
            CGBitmapContextCreate(pixels, w, h, 8, w * 4, space,
                                  kCGBitmapByteOrder32Big | (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(space);
        if (!ctx) {
            CGImageRelease(image);
            throw std::runtime_error("Could not create input bitmap");
        }
        CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), image);
        CGContextRelease(ctx);
        for (size_t i = 0; i < w * h * 4; i += 4) {
            unsigned a = pixels[i + 3];
            if (a && a < 255)
                for (int j = 0; j < 3; ++j)
                    pixels[i + j] = (uint8_t)std::min(255u, (pixels[i + j] * 255u + a / 2) / a);
        }
    }
    CGImageRelease(image);
    return @{@"width" : @(w), @"height" : @(h), @"rgba" : data};
}
