// The picture of a window as it moves: turned, squeezed, and blurred along its way. For each of some moments within
// the frame there is a matrix from the pixels of the screen to the place in the picture.
struct Moment {
    x: vec4f,
    y: vec4f,
    z: vec4f, // its w is the opacity
}
struct Look {
    size: vec2f, // of the picture
    floor: f32,  // nothing shows below
    count: f32,
    moments: array<Moment, 16>,
}
@group(0) @binding(0) var<uniform> look: Look;
@group(0) @binding(1) var smooth_: sampler;
@group(0) @binding(2) var picture: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    var sum = vec4f(0.0);
    if (at.y > look.floor) { return sum; }
    let p = vec3f(at.xy, 1.0);
    let count = i32(look.count);
    for (var i = 0; i < count; i++) {
        let m = look.moments[i];
        let w = dot(m.z.xyz, p);
        let uv = vec2f(dot(m.x.xyz, p), dot(m.y.xyz, p)) / w;
        if (w > 0.0 && all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0))) {
            sum += textureSampleLevel(picture, smooth_, uv, 0.0) * m.z.w;
        }
    }
    return sum / look.count;
}
