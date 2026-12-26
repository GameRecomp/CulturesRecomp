// SPDX-License-Identifier: MIT
// The lines of a tube screen: each source row is bright at its top and darker towards its
// foot; with MASK, also red, green and blue stripes of the screen itself.
void main() {
    vec2 o = floor(gl_FragCoord.xy);
    vec2 p = gl_FragCoord.xy * from / to;
    float off = fract(p.y);
    float light = 1.0 - 0.5 * off * off;
    float x = p.x - 0.5;
    float first = floor(x);
    float a = max(1.0 - abs(x - first), 0.0);
    float b = max(1.0 - abs(x - first - 1.0), 0.0);
    vec3 c = (at(vec2(first, floor(p.y))) * a + at(vec2(first + 1.0, floor(p.y))) * b) / (a + b);
    c *= light * 1.12;
#ifdef MASK
    float stripe = mod(o.x, 3.0);
    c *= vec3(
        stripe < 0.5 ? 1.18 : 0.86,
        stripe > 0.5 && stripe < 1.5 ? 1.18 : 0.86,
        stripe > 1.5 ? 1.18 : 0.86);
#endif
    put(c);
}
