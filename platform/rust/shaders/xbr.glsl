// SPDX-License-Identifier: MIT
// Hyllian's xBR-lv2 (the edge rules of its "noblend" shader, with the corners mixed by how much
// of a pixel an edge line covers), Copyright (C) 2011-2016 Hyllian - sergiogdb@gmail.com,
// MIT (THIRD-PARTY.md). The four corners of a pixel are the four components.

float luma(vec3 c) {
    return floor(dot(c, vec3(2126.0, 7152.0, 722.0)) / 10000.0);
}

vec2 s;

float l(float x, float y) {
    return luma(at(s + vec2(x, y)));
}

vec4 df(vec4 a, vec4 b) {
    return abs(a - b);
}

vec4 ne(vec4 a, vec4 b) {
    return vec4(notEqual(a, b));
}

vec4 le_(vec4 a, vec4 b) {
    return vec4(lessThanEqual(a, b));
}

void main() {
    vec2 p = gl_FragCoord.xy * from / to;
    s = min(floor(p), from - 1.0);
    vec2 f = fract(p);
    vec3 E = at(s);
    float le = l(0.0, 0.0);
    float ld = l(-1.0, 0.0), lf = l(1.0, 0.0), lb = l(0.0, -1.0), lh = l(0.0, 1.0);
    // No corner is cut unless two neighbours at it differ from the pixel.
    if ((le == lf || le == lh) && (le == lb || le == lf) && (le == ld || le == lb) &&
        (le == lh || le == ld)) {
        put(E);
        return;
    }
    float a1 = l(-1.0, -2.0), b1 = l(0.0, -2.0), c1 = l(1.0, -2.0);
    float la = l(-1.0, -1.0), lc = l(1.0, -1.0);
    float lg = l(-1.0, 1.0), li = l(1.0, 1.0);
    float g5 = l(-1.0, 2.0), h5 = l(0.0, 2.0), i5 = l(1.0, 2.0);
    float a0 = l(-2.0, -1.0), d0 = l(-2.0, 0.0), g0 = l(-2.0, 1.0);
    float c4 = l(2.0, -1.0), f4 = l(2.0, 0.0), i4 = l(2.0, 1.0);

    vec4 e = vec4(le);
    vec4 b = vec4(lb, ld, lh, lf);
    vec4 c = vec4(lc, la, lg, li);
    vec4 dr = vec4(ld, lh, lf, lb);
    vec4 fr = vec4(lf, lb, ld, lh);
    vec4 gr = vec4(lg, li, lc, la);
    vec4 hr = vec4(lh, lf, lb, ld);
    vec4 ir = vec4(li, lc, la, lg);
    vec4 i4r = vec4(i4, c1, a0, g5);
    vec4 i5r = vec4(i5, c4, a1, g0);
    vec4 h5r = vec4(h5, f4, b1, d0);
    vec4 f4r = vec4(f4, b1, d0, h5);

    vec4 wd1 = df(e, c) + df(e, gr) + df(ir, h5r) + df(ir, f4r) + 4.0 * df(hr, fr);
    vec4 wd2 = df(hr, dr) + df(hr, i5r) + df(fr, i4r) + df(fr, b) + 4.0 * df(e, ir);
    vec4 edr = ne(e, fr) * ne(e, hr) * vec4(greaterThanEqual(wd2, wd1 + 26.0));
    if (dot(edr, vec4(1.0)) == 0.0) {
        put(E);
        return;
    }
    vec4 left = edr * ne(e, gr) * ne(dr, gr) * le_(2.0 * df(fr, gr), df(hr, c));
    vec4 up = edr * ne(e, c) * ne(b, c) * le_(2.0 * df(hr, c), df(fr, gr));
    vec4 first = le_(df(e, fr), df(e, hr));

    // How much of a source pixel an output pixel is, and so how much of it lies beyond each
    // of the three edge lines.
    float fine = 2.0 / (from.x / to.x + from.y / to.y);
    vec4 A = vec4(1.0, -1.0, -1.0, 1.0);
    vec4 past0 = A * f.y + vec4(1.0, 1.0, -1.0, -1.0) * f.x - vec4(1.5, 0.5, -0.5, 0.5);
    vec4 past1 = A * f.y + vec4(0.5, 2.0, -0.5, -2.0) * f.x - vec4(1.0, 1.0, -0.5, 0.0);
    vec4 past2 = A * f.y + vec4(2.0, 0.5, -2.0, -0.5) * f.x - vec4(2.0, 0.0, -1.0, 0.5);
    vec4 beyond0 = clamp(past0 * (fine / 2.0) + 0.5, 0.0, 1.0);
    vec4 beyond1 = clamp(past1 * (fine / 2.5) + 0.5, 0.0, 1.0);
    vec4 beyond2 = clamp(past2 * (fine / 2.5) + 0.5, 0.0, 1.0);
    vec4 share = max(max(edr * beyond0, left * beyond1), up * beyond2);
    // At twice the size pixels lie on the lines themselves: nothing of them is beyond.
    share *= step(0.0001, share);
    if (dot(share, vec4(1.0)) == 0.0) {
        put(E);
        return;
    }

    // Which neighbour each corner takes: of F, H / B, F / D, B / H, D.
    vec3 B = at(s + vec2(0.0, -1.0)), D = at(s + vec2(-1.0, 0.0));
    vec3 H = at(s + vec2(0.0, 1.0)), F = at(s + vec2(1.0, 0.0));
    vec3 m0 = rounded(mix(E, first.x > 0.5 ? F : H, share.x));
    vec3 m1 = rounded(mix(E, first.y > 0.5 ? B : F, share.y));
    vec3 m2 = rounded(mix(E, first.z > 0.5 ? D : B, share.z));
    vec3 m3 = rounded(mix(E, first.w > 0.5 ? H : D, share.w));
    // Of two corners meeting here, the one that changes the pixel more.
    vec3 one = share.x > 0.0 ? m0 : share.y > 0.0 ? m1 : share.z > 0.0 ? m2 : E;
    vec3 two = share.w > 0.0 ? m3 : share.z > 0.0 ? m2 : share.y > 0.0 ? m1 : E;
    put(abs(luma(two) - luma(E)) >= abs(luma(one) - luma(E)) ? two : one);
}
