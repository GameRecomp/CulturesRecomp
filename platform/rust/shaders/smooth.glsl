// SPDX-License-Identifier: MIT
// Bilinear, where the renderer does not do it itself (the wheel zoom's picture).
void main() {
    vec2 p = gl_FragCoord.xy * from / to - 0.5;
    vec2 q = floor(p);
    vec2 f = p - q;
    put(mix(
        mix(at(q), at(q + vec2(1.0, 0.0)), f.x),
        mix(at(q + vec2(0.0, 1.0)), at(q + vec2(1.0, 1.0)), f.x),
        f.y));
}
