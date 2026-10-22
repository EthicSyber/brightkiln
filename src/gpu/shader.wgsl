// One pipeline draws flat-colour quads, image sprites and circles.
// Flat quads and circles sample a 1x1 white texture, so everything blends the same way.

struct Globals {
    size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;

struct VsIn {
    @location(0) pos: vec2<f32>,    // pixel coordinates, origin top-left
    @location(1) texel: vec2<f32>,  // texel coordinates into `tex`
    @location(2) color: vec4<f32>,  // straight-alpha tint
    @location(3) shape: vec4<f32>,  // (kind, centre x, centre y, radius); kind 0 = no shape test
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) texel: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) shape: vec4<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    let ndc = vec2<f32>(v.pos.x / globals.size.x * 2.0 - 1.0, 1.0 - v.pos.y / globals.size.y * 2.0);
    o.clip = vec4<f32>(ndc, 0.0, 1.0);
    o.texel = v.texel;
    o.color = v.color;
    o.shape = v.shape;
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    let kind = i.shape.x;
    if (kind > 0.5) {
        // Circles are tested per pixel with the same integer rule the software renderer uses:
        // pixel (x, y) is inside when (x-cx)^2 + (y-cy)^2 <= r^2. Fragment positions and the centre
        // are both pixel centres, so the distance is exact for the radii the CPU side allows.
        let d = i.clip.xy - i.shape.yz;
        let d2 = dot(d, d);
        let r = i.shape.w;
        let r2 = r * r;
        var inside = d2 <= r2 + 0.5;                                  // filled: d^2 <= r^2
        if (kind > 1.5) {
            inside = d2 <= r2 + r + 0.5 && d2 >= r2 - r + 0.5;        // ring: r^2-r+1 <= d^2 <= r^2+r
        }
        if (!inside) {
            discard;
        }
    }
    // Exact integer texel fetch: no filtering, no UV rounding, 1:1 with the software blit.
    let c = textureLoad(tex, vec2<i32>(floor(i.texel)), 0);
    return c * i.color;
}
