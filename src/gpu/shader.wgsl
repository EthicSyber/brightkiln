// One pipeline draws both flat-colour quads and image sprites.
// Flat quads sample a 1x1 white texture, so everything blends the same way.

struct Globals {
    size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;

struct VsIn {
    @location(0) pos: vec2<f32>,    // pixel coordinates, origin top-left
    @location(1) texel: vec2<f32>,  // texel coordinates into `tex`
    @location(2) color: vec4<f32>,  // straight-alpha tint
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) texel: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    let ndc = vec2<f32>(v.pos.x / globals.size.x * 2.0 - 1.0, 1.0 - v.pos.y / globals.size.y * 2.0);
    o.clip = vec4<f32>(ndc, 0.0, 1.0);
    o.texel = v.texel;
    o.color = v.color;
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    // Exact integer texel fetch: no filtering, no UV rounding, 1:1 with the software blit.
    let c = textureLoad(tex, vec2<i32>(floor(i.texel)), 0);
    return c * i.color;
}
