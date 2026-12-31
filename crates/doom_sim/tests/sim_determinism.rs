use std::path::PathBuf;

use doom_sim::{buttons, DoomSim, Fixed32, TicCmd};
use wad_loader::{MapData, WadArchive};

fn load_map01() -> MapData {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/freedoom/freedoom2.wad");
    let wad = WadArchive::open_iwad(&p).expect("open freedoom2.wad");
    MapData::load(&wad, "MAP01").expect("load MAP01")
}

#[test]
fn fixed_point_math_matches_doom_semantics() {
    let a = Fixed32::from_f32(2.5);
    let b = Fixed32::from_int(4);
    assert_eq!((a * b).to_int(), 10);
    assert_eq!((Fixed32::from_int(15) / Fixed32::from_int(3)).to_int(), 5);
}

#[test]
fn deterministic_state_hash_across_runs() {
    let map = load_map01();
    let run = |m: MapData| {
        let mut sim = DoomSim::new(m, 3);
        for tic in 0..140u32 {
            let cmd = TicCmd {
                forward_move: if tic < 60 { 40 } else { 0 },
                side_move: if (60..90).contains(&tic) { 25 } else { 0 },
                angle_turn: if tic % 15 < 7 { 120 } else { -60 },
                buttons: if tic == 70 || tic == 95 {
                    buttons::BT_ATTACK
                } else if tic == 50 {
                    buttons::BT_USE
                } else {
                    0
                },
                ..Default::default()
            };
            sim.tick(cmd);
        }
        (sim.state_hash(), sim.player.ammo[1])
    };

    let (h1, ammo1) = run(map.clone());
    let (h2, ammo2) = run(map);
    assert_eq!(h1, h2, "simulation must be bit-for-bit deterministic");
    assert!(ammo1 < 50 && ammo1 == ammo2, "firing pistol must consume bullets deterministically");
}

#[test]
fn save_load_roundtrip_preserves_hash() {
    let map = load_map01();
    let mut sim = DoomSim::new(map.clone(), 3);
    for _ in 0..40 {
        sim.tick(TicCmd {
            forward_move: 35,
            angle_turn: 90,
            ..Default::default()
        });
    }
    let expected = sim.state_hash();
    let json = sim.save_to_json().expect("save");

    let mut sim2 = DoomSim::new(map, 3);
    sim2.load_from_json(&json).expect("load");
    assert_eq!(sim2.state_hash(), expected);

    // Next tic must also match.
    let next_cmd = TicCmd {
        forward_move: 25,
        buttons: buttons::BT_ATTACK,
        ..Default::default()
    };
    sim.tick(next_cmd);
    sim2.tick(next_cmd);
    assert_eq!(sim.state_hash(), sim2.state_hash());
}

#[test]
fn no_ghost_player_spawns_on_map01_or_e1m1() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/freedoom");
    for (iwad, map_name) in [("freedoom2.wad", "MAP01"), ("freedoom1.wad", "E1M1")] {
        let wad = WadArchive::open_iwad(base.join(iwad)).expect("open iwad");
        let map = MapData::load(&wad, map_name).expect("load map");
        let sim = DoomSim::new(map, 3);
        let ghosts: Vec<_> = sim
            .mobjs
            .iter()
            .filter(|m| matches!(m.ed_num, 1..=4 | 11) || (m.sprite == *b"PLAY" && m.frame == b'A'))
            .collect();
        assert!(
            ghosts.is_empty(),
            "found ghost player start mobjs on {iwad} {map_name}: {ghosts:?}"
        );
    }
}
