// The main pipeline draws flat-colour quads, image sprites and circles; vs_ex/fs_ex draw
// transformed sprites (Canvas::blit_ex).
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

// Transformed sprites. Each quad is one row span of covered pixels, worked out on the CPU by the
// same integer rule the software renderer uses (src/sprite.rs). The shader only recomputes the
// texel: u = u0 + k * du for the k-th pixel of the span (plus r * du_row for the r-th row of a
// whole-tile quad from Canvas::draw_tiles), in 16.16 fixed point modulo 2^32 (exact,
// because every texel of a span lies inside the image). Nothing is interpolated.

struct ExIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec4<u32>,    // (u0, v0, du, dv)
    @location(2) span: vec4<u32>,  // (x0, area x, area y, flags: 1 flip x, 2 flip y, 4 additive)
    @location(3) area: vec4<u32>,  // (area w, area h, opacity, y0)
    @location(4) steps: vec4<u32>, // (du, dv) per row down from y0 (0 for one-row spans), tint, 0
};

struct ExOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) uv: vec4<u32>,
    @location(1) @interpolate(flat) span: vec4<u32>,
    @location(2) @interpolate(flat) area: vec4<u32>,
    @location(3) @interpolate(flat) steps: vec4<u32>,
};

@vertex
fn vs_ex(v: ExIn) -> ExOut {
    var o: ExOut;
    let ndc = vec2<f32>(v.pos.x / globals.size.x * 2.0 - 1.0, 1.0 - v.pos.y / globals.size.y * 2.0);
    o.clip = vec4<f32>(ndc, 0.0, 1.0);
    o.uv = v.uv;
    o.span = v.span;
    o.area = v.area;
    o.steps = v.steps;
    return o;
}

@fragment
fn fs_ex(i: ExOut) -> @location(0) vec4<f32> {
    let k = u32(i32(floor(i.clip.x)) - i32(i.span.x)); // pixel index within the span
    let r = u32(i32(floor(i.clip.y)) - i32(i.area.w)); // row index from y0 (whole-tile quads)
    var tu = (i.uv.x + k * i.uv.z + r * i.steps.x) >> 16u;
    var tv = (i.uv.y + k * i.uv.w + r * i.steps.y) >> 16u;
    if ((i.span.w & 1u) != 0u) {
        tu = i.area.x - 1u - tu;
    }
    if ((i.span.w & 2u) != 0u) {
        tv = i.area.y - 1u - tv;
    }
    var c = textureLoad(tex, vec2<i32>(i32(i.span.y + tu), i32(i.span.z + tv)), 0);
    let fade = i.area.z;
    let tint = i.steps.z;
    let add = (i.span.w & 4u) != 0u;
    if (tint != 0xffffffffu || fade < 255u || add) {
        // round(c * t / 255) on each 8-bit channel, then the opacity on alpha, as the software
        // renderer does (src/sprite.rs). Additive sprites hand the blender round(c * a / 255), so
        // the sum is exact (the additive pipeline adds the colour as it is).
        let q = vec4<u32>(round(c * 255.0));
        let t = vec4<u32>(tint & 0xffu, (tint >> 8u) & 0xffu, (tint >> 16u) & 0xffu, tint >> 24u);
        let m = (q * t + vec4<u32>(127u)) / vec4<u32>(255u);
        let a = (m.w * fade + 127u) / 255u;
        var rgb = m.xyz;
        if (add) {
            rgb = (rgb * a + vec3<u32>(127u)) / vec3<u32>(255u);
        }
        c = vec4<f32>(vec3<f32>(rgb) / 255.0, f32(a) / 255.0);
    }
    return c;
}
