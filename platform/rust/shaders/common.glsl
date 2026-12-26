// SPDX-License-Identifier: MIT
// What every filter shares. A source pixel is read by its place; its bytes are B, G, R, A.
#ifdef GL_ES
precision highp float;
precision highp sampler2D;
#endif
uniform sampler2D src;
uniform vec2 from; // the source's size
uniform vec2 to;   // the output's size
uniform float swap; // 1: write B, G, R (read back into the game's own picture)

vec3 at(vec2 p) {
    p = clamp(p, vec2(0.0), from - 1.0);
    return floor(texture2D(src, (p + 0.5) / from).bgr * 255.0 + 0.5);
}

vec3 rounded(vec3 c) {
    return floor(clamp(c, 0.0, 255.0) + 0.5);
}

void put(vec3 c) {
    vec3 r = rounded(c) / 255.0;
    gl_FragColor = vec4(swap > 0.5 ? r.bgr : r, 1.0);
}
