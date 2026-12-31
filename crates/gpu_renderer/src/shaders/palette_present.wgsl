// Mode A: Fullscreen GPU present shader with aspect-ratio fitting and
// Nearest / Sharp Bilinear / Retro CRT filtering.

struct PresentUniform {
    // x = filter_mode (0=nearest, 1=sharp bilinear, 2=retro crt)
    // y = src_width, z = src_height, w = dst_aspect
    params: vec4<f32>,
    tint: vec4<f32>,
    screen_size: vec4<f32>, // dst_w, dst_h, src_aspect, _
};

@group(0) @binding(0) var expanded_tex: texture_2d<f32>;
@group(0) @binding(1) var linear_samp: sampler;
@group(0) @binding(2) var<uniform> u: PresentUniform;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 3.0,  1.0),
    );
    var out: VsOut;
    let p = positions[vid];
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

fn sample_nearest(uv: vec2<f32>) -> vec3<f32> {
    let dims = vec2<f32>(u.params.y, u.params.z);
    let p = clamp(floor(uv * dims), vec2<f32>(0.0), dims - vec2<f32>(1.0));
    return textureLoad(expanded_tex, vec2<i32>(i32(p.x), i32(p.y)), 0).rgb;
}

fn sample_sharp_bilinear(uv: vec2<f32>) -> vec3<f32> {
    let dims = vec2<f32>(u.params.y, u.params.z);
    let texel = uv * dims;
    let fl = floor(texel);
    let f = fract(texel);
    let sharp = clamp((f - 0.5) * 4.0 + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let suv = (fl + sharp) / dims;
    return textureSampleLevel(expanded_tex, linear_samp, suv, 0.0).rgb;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Classic 4:3 pillarbox/letterbox inside arbitrary window aspect.
    let dst_aspect = u.params.w;
    let src_aspect = u.screen_size.z;
    var uv = in.uv;
    if (dst_aspect > src_aspect) {
        let scale = dst_aspect / src_aspect;
        uv.x = (uv.x - 0.5) * scale + 0.5;
    } else {
        let scale = src_aspect / dst_aspect;
        uv.y = (uv.y - 0.5) * scale + 0.5;
    }
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return vec4<f32>(0.015, 0.015, 0.02, 1.0);
    }

    let mode = i32(round(u.params.x));
    var col = vec3<f32>(0.0);

    if (mode == 0) {
        col = sample_nearest(uv);
    } else if (mode == 1) {
        col = sample_sharp_bilinear(uv);
    } else {
        // Retro CRT: subtle barrel curvature, scanlines, shadow mask & vignette.
        let cc = uv * 2.0 - 1.0;
        let r2 = dot(cc, cc);
        let cuv = (cc * (1.0 + 0.045 * r2)) * 0.5 + 0.5;
        if (cuv.x < 0.0 || cuv.x > 1.0 || cuv.y < 0.0 || cuv.y > 1.0) {
            return vec4<f32>(0.01, 0.01, 0.015, 1.0);
        }
        col = sample_sharp_bilinear(cuv);

        let scan = sin(cuv.y * u.params.z * 3.14159265) * 0.5 + 0.5;
        let scan_mul = mix(0.66, 1.08, scan);
        let px = cuv.x * u.screen_size.x;
        let mask_phase = fract(px / 3.0);
        var mask = vec3<f32>(1.0);
        if (mask_phase < 0.333) {
            mask = vec3<f32>(1.08, 0.94, 0.94);
        } else if (mask_phase < 0.666) {
            mask = vec3<f32>(0.94, 1.08, 0.94);
        } else {
            mask = vec3<f32>(0.94, 0.94, 1.08);
        }
        let vig = 1.0 - clamp(r2 * 0.24, 0.0, 0.45);
        col = col * scan_mul * mask * vig * 1.12;
    }

    col = mix(col, u.tint.rgb, u.tint.a);
    return vec4<f32>(col, 1.0);
}
