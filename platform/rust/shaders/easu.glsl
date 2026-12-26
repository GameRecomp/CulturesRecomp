// SPDX-License-Identifier: MIT
// The edge-adapting enlargement of AMD FidelityFX Super Resolution 1.0 (EASU),
// Copyright (c) 2021 Advanced Micro Devices, Inc., MIT (THIRD-PARTY.md).

float brightness(vec3 c) {
    return c.g + 0.5 * (c.r + c.b);
}

// The slope through a pixel and how straight it is.
vec2 axis(float before, float m, float after) {
    float most = max(abs(after - m), abs(m - before));
    float d = after - before;
    float l = most > 0.0 ? clamp(abs(d) / most, 0.0, 1.0) : 0.0;
    return vec2(d, l * l);
}

vec4 edge(float left, float right, float above, float below, float m) {
    vec2 across = axis(left, m, right), down = axis(above, m, below);
    return vec4(across.x, down.x, across.y, down.y);
}

vec2 dir;
vec2 size;
float lobe;
vec2 pp;
vec3 sum;
float total;

void tap(vec3 colour, float x, float y) {
    vec2 off = vec2(x, y) - pp;
    float u = (off.x * dir.x + off.y * dir.y) * size.x;
    float v = (off.y * dir.x - off.x * dir.y) * size.y;
    float d2 = min(u * u + v * v, 1.0 / lobe);
    float base = 0.4 * d2 - 1.0;
    float window = lobe * d2 - 1.0;
    float w = (1.5625 * base * base - 0.5625) * window * window;
    sum += colour * w;
    total += w;
}

void main() {
    vec2 p = gl_FragCoord.xy * from / to - 0.5;
    vec2 q = floor(p);
    pp = p - q;
    //      b c
    //    e f g h
    //    i j k l
    //      n o
    vec3 b = at(q + vec2(0.0, -1.0)), c = at(q + vec2(1.0, -1.0));
    vec3 e = at(q + vec2(-1.0, 0.0)), f = at(q), g = at(q + vec2(1.0, 0.0)), h = at(q + vec2(2.0, 0.0));
    vec3 i = at(q + vec2(-1.0, 1.0)), j = at(q + vec2(0.0, 1.0)), k = at(q + vec2(1.0, 1.0)), l = at(q + vec2(2.0, 1.0));
    vec3 n = at(q + vec2(0.0, 2.0)), o = at(q + vec2(1.0, 2.0));
    float bL = brightness(b), cL = brightness(c), eL = brightness(e), fL = brightness(f);
    float gL = brightness(g), hL = brightness(h), iL = brightness(i), jL = brightness(j);
    float kL = brightness(k), lL = brightness(l), nL = brightness(n), oL = brightness(o);

    // The edge at the place, between those of the four pixels around it.
    vec4 around = (1.0 - pp.x) * (1.0 - pp.y) * edge(eL, gL, bL, jL, fL)
        + pp.x * (1.0 - pp.y) * edge(fL, hL, cL, kL, gL)
        + (1.0 - pp.x) * pp.y * edge(iL, kL, fL, nL, jL)
        + pp.x * pp.y * edge(jL, lL, gL, oL, kL);
    dir = around.xy;
    float len = (around.z + around.w) * 0.5;
    float r = dot(dir, dir);
    if (r < 255.0 * 255.0 / 32768.0) {
        dir = vec2(1.0, 0.0);
    } else {
        dir *= inversesqrt(r);
    }
    len *= len;
    float stretch = dot(dir, dir) / max(abs(dir.x), abs(dir.y));
    size = vec2(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    lobe = 0.5 - 0.29 * len;
    sum = vec3(0.0);
    total = 0.0;
    tap(b, 0.0, -1.0);
    tap(c, 1.0, -1.0);
    tap(e, -1.0, 0.0);
    tap(f, 0.0, 0.0);
    tap(g, 1.0, 0.0);
    tap(h, 2.0, 0.0);
    tap(i, -1.0, 1.0);
    tap(j, 0.0, 1.0);
    tap(k, 1.0, 1.0);
    tap(l, 2.0, 1.0);
    tap(n, 0.0, 2.0);
    tap(o, 1.0, 2.0);
    // No ringing beyond the four pixels nearest the place.
    put(clamp(sum / total, min(min(f, g), min(j, k)), max(max(f, g), max(j, k))));
}
