// Mode B: GPU Hardware 3D Rasterizer / Hybrid shader.
// Handles repeating sub-rect atlas sampling, Doom distance light diminishing,
// N/S vs E/W fake contrast, alpha-tested cutouts/sprites, and panoramic sky.

struct CameraUniform {
    view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,   // x, y, z, yaw_rad
    tint: vec4<f32>,      // r, g, b, alpha
    params: vec4<f32>,    // pitch_rad, fog_scale, bloom_boost, _
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
@group(0) @binding(1) var world_atlas: texture_2d<f32>;
@group(0) @binding(2) var sky_tex: texture_2d<f32>;
@group(0) @binding(3) var world_samp: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) atlas_rect: vec4<f32>,
    @location(3) light: f32,
    @location(4) flags: f32,
    @location(5) contrast: f32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) atlas_rect: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
    @location(3) light: f32,
    @location(4) flags: f32,
    @location(5) contrast: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = cam.view_proj * vec4<f32>(in.pos, 1.0);
    out.uv = in.uv;
    out.atlas_rect = in.atlas_rect;
    out.world_pos = in.pos;
    out.light = in.light;
    out.flags = in.flags;
    out.contrast = in.contrast;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Panoramic sky material (flags == 2.0).
    if (in.flags > 1.5) {
        let dir = normalize(in.world_pos - cam.cam_pos.xyz);
        let az = atan2(-dir.z, dir.x);
        let u_sky = fract((az / 6.2831853) * 4.0);
        let v_sky = clamp(0.62 - dir.y * 0.9, 0.02, 0.98);
        let sky_col = textureSampleLevel(sky_tex, world_samp, vec2<f32>(u_sky, v_sky), 0.0);
        return vec4<f32>(mix(sky_col.rgb, cam.tint.rgb, cam.tint.a), 1.0);
    }

    // Wrap UVs within the texture's packed atlas sub-rect.
    let local_uv = fract(in.uv);
    let atlas_uv = mix(in.atlas_rect.xy, in.atlas_rect.zw, local_uv);
    let texel = textureSampleLevel(world_atlas, world_samp, atlas_uv, 0.0);

    // Alpha-tested masked walls and billboard sprites.
    if (in.flags > 0.5 && texel.a < 0.45) {
        discard;
    }

    // Classic Doom distance-diminishing light curve + fake directional wall contrast.
    let dist = length(in.world_pos - cam.cam_pos.xyz);
    let dist_dim = clamp(1.0 - (dist / 1350.0) * cam.params.y, 0.14, 1.0);
    let lit = clamp(in.light * 1.15 * dist_dim * in.contrast, 0.08, 1.25);

    var rgb = texel.rgb * lit;
    // Slight warm fog rolloff at far distances for atmospheric depth.
    let fog_t = clamp((dist - 420.0) / 1450.0, 0.0, 0.65);
    rgb = mix(rgb, vec3<f32>(0.05, 0.045, 0.06), fog_t * (1.0 - in.light * 0.35));

    // Apply damage / bonus / radsuit tint.
    rgb = mix(rgb, cam.tint.rgb, cam.tint.a);
    return vec4<f32>(rgb, 1.0);
}
