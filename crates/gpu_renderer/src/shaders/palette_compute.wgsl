// Mode A: GPU-accelerated PLAYPAL palette lookup compute kernel.
// Expands an R8Uint indexed framebuffer into an RGBA8 output texture with tinting.

struct PaletteUniform {
    tint: vec4<f32>,
    dims: vec4<u32>, // width, height, _, _
};

@group(0) @binding(0) var indexed_tex: texture_2d<u32>;
@group(0) @binding(1) var palette_tex: texture_2d<f32>;
@group(0) @binding(2) var output_tex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var<uniform> u: PaletteUniform;

@compute @workgroup_size(8, 8, 1)
fn cs_expand_palette(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= u.dims.x || gid.y >= u.dims.y) {
        return;
    }
    let idx = textureLoad(indexed_tex, vec2<i32>(i32(gid.x), i32(gid.y)), 0).r;
    var color = textureLoad(palette_tex, vec2<i32>(i32(idx), 0), 0);
    // Convert PLAYPAL sRGB -> linear because the swapchain/offscreen target is Rgba8UnormSrgb.
    let srgb = mix(color.rgb, u.tint.rgb, u.tint.a);
    let lin = pow(clamp(srgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2));
    textureStore(output_tex, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(lin, 1.0));
}
