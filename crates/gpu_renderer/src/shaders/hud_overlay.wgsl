// GPU 2D compositor for STBAR status bar, weapon psprites, bitmap text,
// live vector automap, subtitles, gamepad glyphs, and telemetry overlay.

@group(0) @binding(0) var hud_atlas: texture_2d<f32>;
@group(0) @binding(1) var hud_samp: sampler;

struct HudIn {
    @location(0) ndc_pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct HudOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(in: HudIn) -> HudOut {
    var out: HudOut;
    out.pos = vec4<f32>(in.ndc_pos, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: HudOut) -> @location(0) vec4<f32> {
    let texel = textureSampleLevel(hud_atlas, hud_samp, in.uv, 0.0);
    let col = texel * in.color;
    if (col.a < 0.02) {
        discard;
    }
    return col;
}
