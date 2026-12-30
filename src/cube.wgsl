// A slab of glass with a picture inside, its shadow and its reflection. Lengths are half the width of the slab, y goes
// down, and z comes out of the screen.
struct Look {
    pixels: f32, // the width of the target
    turn: f32,   // about the upright axis, within a quarter turn
    cover: f32,  // 1 shows a cover, 0 the note
    light: f32,  // where the reflected window ends
    bars: array<vec4f, 5>,
}
@group(0) @binding(0) var<uniform> look: Look;
@group(0) @binding(1) var smooth_: sampler;
@group(0) @binding(2) var parts: texture_2d<f32>;
@group(0) @binding(3) var cover: texture_2d<f32>;

const POINTS = 228.0; // the width of the target
const HALF = 58.0;
const CENTER = vec2f(124.0, 80.0);
const LEAN = vec2f(-0.2487, 0.9686); // sine and cosine of the lean to the left
const EYE = 7.0;
const DEEP = 0.2;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// The distance to the slab, whose sides and faces are a little round.
fn slab(p: vec3f) -> f32 {
    let r = 0.085;
    let c = min(p * p, vec3f(1.0));
    let h = vec3f(1.0 - 0.055 * c.y, 1.0 - 0.05 * c.x, DEEP * (1.0 - 0.22 * (c.x + c.y))) - r;
    let q = abs(p) - h;
    return length(max(q, vec3f(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0) - r;
}

// Past a side, the glass mirrors what is inside.
fn inside(at: vec2f) -> vec2f {
    let m = at + 1.0 - 4.0 * floor((at + 1.0) / 4.0);
    return 1.0 - abs(m - 2.0);
}

fn over(low: vec3f, high: vec4f) -> vec3f {
    return mix(low, high.rgb, high.a);
}

fn part(n: f32, at: vec2f) -> vec4f {
    let uv = clamp(at * 0.485 + 0.5, vec2f(0.004), vec2f(0.996));
    return textureSampleLevel(parts, smooth_, vec2f((uv.x + n) * 0.5, uv.y), 0.0);
}

// The bars of an equalizer, made of squares.
fn squares(at: vec2f) -> f32 {
    let p = vec2f((at.x * 100.0 + 98.0) / 11.0, (95.0 - at.y * 100.0) / 11.0);
    let cell = floor(p);
    let f = p - cell;
    let i = i32(cell.x);
    if (i < 0 || i > 17 || cell.y < 0.0 || f.x > 0.73 || f.y > 0.73) { return 0.0; }
    let high = look.bars[i / 4][i % 4];
    return select(0.0, 0.62 + 0.38 * (cell.y + 1.0) / max(high, 1.0), cell.y < high);
}

// What is seen at a place of the slab that leans, or nothing.
fn glass(at: vec2f) -> vec4f {
    let s = sin(look.turn);
    let c = cos(look.turn);
    let eye = vec3f(0.0, 0.0, EYE);
    let to = normalize(vec3f(at, DEEP) - eye);
    let ro = vec3f(eye.x * c - eye.z * s, eye.y, eye.x * s + eye.z * c);
    let rd = vec3f(to.x * c - to.z * s, to.y, to.x * s + to.z * c);
    var t = EYE - 1.3;
    var d = 1.0;
    for (var i = 0; i < 48; i++) {
        d = slab(ro + rd * t);
        if (d < 0.002 || t > EYE + 1.5) { break; }
        t += d * 0.85;
    }
    if (d > 0.012) { return vec4f(0.0); }
    let p = ro + rd * t;
    let e = vec2f(0.004, 0.0);
    let n = normalize(vec3f(slab(p + e.xyy) - slab(p - e.xyy), slab(p + e.yxy) - slab(p - e.yxy), slab(p + e.yyx) - slab(p - e.yyx)));
    var r = refract(rd, n, 0.78);
    r.z = min(r.z, -0.3);
    let step = r.xy / -r.z;
    var color: vec3f;
    if (look.cover > 0.5) {
        let uv = inside(p.xy + step * max(p.z + 0.05, 0.0)) * 0.497 + 0.5;
        color = textureSampleLevel(cover, smooth_, uv, 0.0).rgb;
    } else {
        color = over(vec3f(0.24, 0.58, 0.76), part(0.0, inside(p.xy + step * max(p.z + 0.16, 0.0))));
        // The note is a stack of itself, darker further back.
        for (var i = 0; i < 6; i++) {
            let k = f32(i) / 5.0;
            let note = part(1.0, inside(p.xy + step * max(p.z + 0.09 - 0.12 * k, 0.0)));
            color = over(color, vec4f(note.rgb * mix(0.62, 1.0, k * k), note.a));
        }
        color = mix(color, vec3f(1.0), squares(inside(p.xy + step * max(p.z - 0.09, 0.0))) * 0.9);
    }
    // A bright window is mirrored at the upper left, and the lower half of the front lies in shade.
    let front = smoothstep(0.55, 0.95, n.z);
    let soft = 0.02 + 0.5 * max(look.light + 0.3, 0.0);
    let shine = front * smoothstep(look.light + soft, look.light - soft, p.x + 0.05 * p.y) * smoothstep(0.75, -0.7, p.y);
    color = over(color, vec4f(mix(vec3f(0.69, 0.98, 1.0), vec3f(1.0), look.cover * 0.8), shine * mix(0.52, 0.42, look.cover)));
    color *= 1.0 - 0.13 * front * smoothstep(-0.6, 1.0, p.y + 0.4 * p.x);
    // The sides are dark, with light at their corners and along the edges.
    let side = 1.0 - smoothstep(0.1, 0.85, n.z);
    color *= 1.0 - 0.48 * side;
    let corner = pow(abs(n.x * n.y) * 2.0, 3.0);
    color = over(color, vec4f(0.6, 0.87, 0.89, corner * 0.75));
    let rim = smoothstep(0.45, 0.7, n.z) * smoothstep(0.93, 0.75, n.z);
    color = over(color, vec4f(vec3f(1.0), rim * (0.1 + 0.3 * smoothstep(0.3, -0.6, n.x + n.y))));
    return vec4f(color, 1.0);
}

fn scene(pixel: vec2f) -> vec4f {
    let points = pixel * POINTS / look.pixels;
    let d = (points - CENTER) / HALF;
    let at = vec2f(d.x * LEAN.y + d.y * LEAN.x, -d.x * LEAN.x + d.y * LEAN.y);
    let c = cos(look.turn);
    // The shadow lies on the wall behind, down to the left.
    let q = abs(at - vec2f(-0.36, 0.26)) - vec2f(0.72 * c + 0.1, 0.72);
    let far = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0);
    var out = vec4f(0.6, 0.69, 0.87, 0.5 * smoothstep(0.42, -0.2, far));
    var seen = vec4f(0.0);
    let below = at.y - 1.1;
    if (max(abs(at.x), abs(at.y)) < 1.2) { seen = glass(at); }
    if (seen.a == 0.0 && below > 0.0 && below < 1.0 && abs(at.x) < 1.2) {
        seen = glass(vec2f(at.x, 0.98 - below));
        seen.a *= 0.38 * (1.0 - below) * (1.0 - below);
    }
    let a = seen.a + out.a * (1.0 - seen.a);
    out = vec4f((seen.rgb * seen.a + out.rgb * out.a * (1.0 - seen.a)) / max(a, 0.0001), a);
    // Nothing ends at the edge of the target.
    let edge = min(min(points.x, POINTS - points.x) / 14.0, (POINTS - points.y) / 30.0);
    out.a *= clamp(edge, 0.0, 1.0);
    return out;
}

@fragment
fn fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    var sum = vec4f(0.0);
    for (var i = 0; i < 4; i++) {
        let c = scene(floor(at.xy) + vec2f(f32(i & 1) * 0.5 + 0.25, f32(i >> 1) * 0.5 + 0.25));
        sum += vec4f(c.rgb * c.a, c.a);
    }
    return vec4f(sum.rgb / max(sum.a, 0.0001), sum.a * 0.25);
}
