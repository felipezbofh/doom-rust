use std::path::PathBuf;
use wad_loader::{load_all_sfx, load_genmidi, load_mus, AssetBank, ColorMap, GameMode, MapData, WadArchive};

fn freedoom_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/freedoom")
        .join(name)
}

#[test]
fn parse_freedoom2_maps_and_assets() {
    let p = freedoom_path("freedoom2.wad");
    assert!(p.exists(), "freedoom2.wad missing at {p:?}");
    let wad = WadArchive::open_iwad(&p).expect("open freedoom2.wad");
    assert_eq!(wad.game_mode, GameMode::Doom2);

    let maps = wad.list_maps();
    assert!(maps.len() >= 32, "expected 32 maps, got {}", maps.len());
    assert!(maps.contains(&"MAP01".to_string()));
    assert!(maps.contains(&"MAP32".to_string()));

    let m1 = MapData::load(&wad, "MAP01").expect("load MAP01");
    assert!(!m1.vertices.is_empty());
    assert!(!m1.linedefs.is_empty());
    assert!(!m1.sectors.is_empty());
    assert!(!m1.nodes.is_empty());

    let assets = AssetBank::load(&wad).expect("load AssetBank");
    assert!(assets.playpal.palettes.len() >= 14);
    assert!(assets.textures.len() > 200);
    assert!(assets.flats.len() > 80);
    assert!(assets.sprites.patches.len() > 400);
    assert!(assets.get_hud_patch("STBAR").is_some());
    assert!(assets.get_hud_patch("RSKY1").is_some());

    let cm = ColorMap::load(&wad).expect("load COLORMAP");
    assert!(cm.maps.len() >= 32);

    let sfx = load_all_sfx(&wad);
    assert!(sfx.len() > 40, "expected >40 SFX, got {}", sfx.len());
    let mus = load_mus(&wad, "D_RUNNIN").expect("load D_RUNNIN");
    assert!(!mus.score.is_empty());
    let gm = load_genmidi(&wad);
    assert_eq!(gm.len(), 175);
}

#[test]
fn parse_freedoom1_maps() {
    let p = freedoom_path("freedoom1.wad");
    assert!(p.exists(), "freedoom1.wad missing at {p:?}");
    let wad = WadArchive::open_iwad(&p).expect("open freedoom1.wad");
    assert_eq!(wad.game_mode, GameMode::Doom1);
    let maps = wad.list_maps();
    assert!(maps.contains(&"E1M1".to_string()));
    assert!(maps.contains(&"E4M9".to_string()));
    let e1m1 = MapData::load(&wad, "E1M1").expect("load E1M1");
    assert!(!e1m1.sectors.is_empty());
}

#[test]
fn rejects_malformed_wads_safely() {
    assert!(WadArchive::from_bytes(vec![]).is_err());
    assert!(WadArchive::from_bytes(b"NOPE\x00\x00\x00\x00\x0c\x00\x00\x00".to_vec()).is_err());
    // Out-of-bounds directory
    assert!(WadArchive::from_bytes(b"IWAD\x05\x00\x00\x00\x0c\x00\x00\x00".to_vec()).is_err());
    // Negative lump count
    assert!(WadArchive::from_bytes(b"IWAD\xff\xff\xff\xff\x0c\x00\x00\x00".to_vec()).is_err());
}
