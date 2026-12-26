// SPDX-License-Identifier: MIT
// Bicubic (Catmull-Rom) and Lanczos of two lobes: four source pixels across and down.
float kernel(float d) {
    d = abs(d);
#ifdef LANCZOS
    if (d < 0.0001) return 1.0;
    if (d >= 2.0) return 0.0;
    float p = 3.14159265358979 * d;
    return 2.0 * sin(p) * sin(p / 2.0) / (p * p);
#else
    if (d < 1.0) return 1.5 * d * d * d - 2.5 * d * d + 1.0;
    if (d < 2.0) return -0.5 * d * d * d + 2.5 * d * d - 4.0 * d + 2.0;
    return 0.0;
#endif
}

vec4 weights(float f) {
    vec4 w = vec4(kernel(f + 1.0), kernel(f), kernel(f - 1.0), kernel(f - 2.0));
    return w / (w.x + w.y + w.z + w.w);
}

void main() {
    vec2 p = gl_FragCoord.xy * from / to - 0.5;
    vec2 first = floor(p) - 1.0;
    vec4 across = weights(fract(p.x));
    vec4 down = weights(fract(p.y));
    vec3 c = vec3(0.0);
    for (int j = 0; j < 4; j++) {
        vec3 line = vec3(0.0);
        for (int i = 0; i < 4; i++) {
            line += at(first + vec2(float(i), float(j))) * across[i];
        }
        c += line * down[j];
    }
    put(c);
}
