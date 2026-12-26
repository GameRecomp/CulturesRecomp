// SPDX-License-Identifier: MIT
// What every filter shares. A source pixel is read by its place. Before this comes what differs
// between the graphics interfaces: the source (SAMPLE, its bytes in ORDER), `from` (its size),
// `to` (the output's) and `swap` (1: write B, G, R, to be read back into the game's picture).

vec3 at(vec2 p) {
    p = clamp(p, vec2(0.0), from - 1.0);
    return floor(SAMPLE((p + 0.5) / from).ORDER * 255.0 + 0.5);
}

vec3 rounded(vec3 c) {
    return floor(clamp(c, 0.0, 255.0) + 0.5);
}

void put(vec3 c) {
    vec3 r = rounded(c) / 255.0;
    gl_FragColor = vec4(swap > 0.5 ? r.bgr : r, 1.0);
}
