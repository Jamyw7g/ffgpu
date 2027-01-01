// Same fixed size and expression as examples/map.ff. No padding is dispatched.
#include <metal_stdlib>
using namespace metal;

kernel void scalar_map(device const float *x [[buffer(0)]],
                       device const float *y [[buffer(1)]],
                       device float *out [[buffer(2)]],
                       uint i [[thread_position_in_grid]]) {
    out[i] = max(2.0f * x[i] + y[i], 0.0f);
}

kernel void vector_map(device const float4 *x [[buffer(0)]],
                       device const float4 *y [[buffer(1)]],
                       device float4 *out [[buffer(2)]],
                       uint i [[thread_position_in_grid]]) {
    out[i] = max(2.0f * x[i] + y[i], float4(0.0f));
}
