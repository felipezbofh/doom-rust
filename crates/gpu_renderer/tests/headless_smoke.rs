use std::path::PathBuf;

use doom_sim::DoomSim;
use gpu_renderer::{GpuRenderer, OverlayOptions, PresentFilter, RendererMode};
use wad_loader::{AssetBank, ColorMap, MapData, WadArchive};

fn load_map01() -> (MapData, AssetBank, ColorMap) {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/freedoom/freedoom2.wad");
    let wad = WadArchive::open_iwad(&p).expect("open freedoom2.wad");
    let map = MapData::load(&wad, "MAP01").expect("load MAP01");
    let assets = AssetBank::load(&wad).expect("load AssetBank");
    let cm = ColorMap::load(&wad).expect("load COLORMAP");
    (map, assets, cm)
}

#[test]
fn headless_mode_a_and_mode_b_render_non_uniform_frames() {
    let (map, assets, cm) = load_map01();
    let sim = DoomSim::new(map.clone(), 3);
    let snap = sim.snapshot();
    let overlay = OverlayOptions {
        fov_deg: 72.0,
        flash_intensity: 1.0,
        ..Default::default()
    };

    for mode in [RendererMode::ModeA, RendererMode::ModeB] {
        let mut r = GpuRenderer::new_headless(
            320,
            200,
            map.clone(),
            assets.clone(),
            cm.clone(),
            Some(mode),
            Some(PresentFilter::Nearest),
            Some((320, 200)),
        )
        .expect("init headless GpuRenderer");
        let rgba = r.render_to_rgba(&snap, 1.0, &overlay).expect("render_to_rgba");
        assert_eq!(rgba.len(), 320 * 200 * 4);
        let first = &rgba[0..4];
        let varied = rgba.chunks_exact(4).any(|px| px != first);
        assert!(varied, "expected non-uniform framebuffer for {mode:?}");
    }
}
