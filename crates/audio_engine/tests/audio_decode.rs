use std::path::PathBuf;

use audio_engine::{MusSynth, SfxMixer};
use wad_loader::{load_all_sfx, load_genmidi, load_mus, WadArchive};

fn freedoom2_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/freedoom/freedoom2.wad")
}

#[test]
fn decodes_and_mixes_dmx_sfx_and_smf_music() {
    let wad = WadArchive::open_iwad(freedoom2_path()).expect("open freedoom2.wad");

    // Verify DMX SFX decoding & mixing
    let sfx_list = load_all_sfx(&wad);
    assert!(sfx_list.len() > 40, "expected >40 DMX SFX lumps");
    let mut mixer = SfxMixer::new(sfx_list, 44100);
    mixer.play("DSPISTOL", 0.9, 0.0);
    let mut peak = 0.0f32;
    for _ in 0..4096 {
        let (l, r) = mixer.mix_frame(1.0);
        assert!(l.abs() <= 1.5 && r.abs() <= 1.5, "SFX mix out of bounds");
        peak = peak.max(l.abs()).max(r.abs());
    }
    assert!(peak > 0.01, "expected non-silent DSPISTOL mix, peak={peak}");

    // Verify Freedoom v0.13.0 Standard MIDI (`MThd`) music synthesis via GENMIDI
    let gm = load_genmidi(&wad);
    let track = load_mus(&wad, "D_RUNNIN").expect("load D_RUNNIN");
    let mut synth = MusSynth::new(gm, 44100);
    synth.load_track(track);
    let mut mus_peak = 0.0f32;
    for _ in 0..22050 {
        let s = synth.next_sample(0.8);
        assert!(s.abs() <= 1.0, "music sample out of bounds: {s}");
        mus_peak = mus_peak.max(s.abs());
    }
    assert!(mus_peak > 0.005, "expected non-silent music synth output, peak={mus_peak}");
}
