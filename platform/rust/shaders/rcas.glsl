// SPDX-License-Identifier: MIT
// The sharpening of AMD FidelityFX Super Resolution 1.0 (RCAS), Copyright (c) 2021 Advanced
// Micro Devices, Inc., MIT (THIRD-PARTY.md). Its source is the enlargement, in R, G, B.

vec3 enlarged(float x, float y) {
    vec2 p = clamp(floor(gl_FragCoord.xy) + vec2(x, y), vec2(0.0), to - 1.0);
    return floor(texture2D(src, (p + 0.5) / to).rgb * 255.0 + 0.5);
}

void main() {
    vec3 b = enlarged(0.0, -1.0), d = enlarged(-1.0, 0.0), e = enlarged(0.0, 0.0);
    vec3 f = enlarged(1.0, 0.0), h = enlarged(0.0, 1.0);
    // The strongest sharpening that no channel clips with.
    vec3 low = min(min(b, d), min(f, h));
    vec3 high = max(max(b, d), max(f, h));
    vec3 at_low = min(low, e) / max(4.0 * high, 0.000001);
    vec3 at_high = (255.0 - max(high, e)) / min(4.0 * low - 1020.0, -0.000001);
    vec3 strongest = max(-at_low, at_high);
    // 2^-SHARPNESS
    float lobe = clamp(max(strongest.r, max(strongest.g, strongest.b)), -0.1875, 0.0) * 0.659754;
    put((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0));
}
