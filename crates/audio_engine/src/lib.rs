//! `audio_engine` — cross-platform thread-safe SFX & MUS/GENMIDI audio output via `cpal`.

pub mod mus;
pub mod sfx;

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use wad_loader::{load_all_sfx, load_genmidi, load_mus, MusTrack, WadArchive};

pub use mus::MusSynth;
pub use sfx::SfxMixer;

pub enum AudioCommand {
    PlaySfx { name: String, volume: f32, pan: f32 },
    PlayMusic(MusTrack),
    SetVolumes { sfx: f32, music: f32, muted: bool },
}

pub struct AudioEngine {
    tx: Option<Sender<AudioCommand>>,
    _stream: Option<cpal::Stream>,
    pub sfx_count: usize,
    pub sample_rate: u32,
}

impl AudioEngine {
    pub fn start(wad: &WadArchive, enabled: bool) -> Self {
        let sfx_samples = load_all_sfx(wad);
        let sfx_count = sfx_samples.len();
        let genmidi = load_genmidi(wad);

        if !enabled {
            return Self {
                tx: None,
                _stream: None,
                sfx_count,
                sample_rate: 44100,
            };
        }

        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            log::warn!("No audio output device available; running silent.");
            return Self {
                tx: None,
                _stream: None,
                sfx_count,
                sample_rate: 44100,
            };
        };
        let Ok(config) = device.default_output_config() else {
            log::warn!("Failed to query default audio config; running silent.");
            return Self {
                tx: None,
                _stream: None,
                sfx_count,
                sample_rate: 44100,
            };
        };

        let sample_rate = config.sample_rate().0;
        let channels = config.channels() as usize;
        let (tx, rx) = mpsc::channel::<AudioCommand>();
        let rx = Arc::new(Mutex::new(rx));

        let mut mixer = SfxMixer::new(sfx_samples, sample_rate);
        let mut synth = MusSynth::new(genmidi, sample_rate);
        let mut sfx_vol = 0.8f32;
        let mut mus_vol = 0.38f32;
        let mut muted = false;

        let stream_res = device.build_output_stream(
            &config.into(),
            move |data: &mut [f32], _| {
                if let Ok(guard) = rx.try_lock() {
                    while let Ok(cmd) = guard.try_recv() {
                        match cmd {
                            AudioCommand::PlaySfx { name, volume, pan } => {
                                mixer.play(&name, volume, pan);
                            }
                            AudioCommand::PlayMusic(track) => {
                                synth.load_track(track);
                            }
                            AudioCommand::SetVolumes { sfx, music, muted: m } => {
                                sfx_vol = sfx.clamp(0.0, 1.0);
                                mus_vol = music.clamp(0.0, 1.0);
                                muted = m;
                            }
                        }
                    }
                }
                for frame in data.chunks_mut(channels) {
                    let (sl, sr) = mixer.mix_frame(if muted { 0.0 } else { sfx_vol });
                    let m = synth.next_sample(if muted { 0.0 } else { mus_vol });
                    let out_l = (sl + m).clamp(-0.95, 0.95);
                    let out_r = (sr + m).clamp(-0.95, 0.95);
                    if channels >= 2 {
                        frame[0] = out_l;
                        frame[1] = out_r;
                        for ch in &mut frame[2..] {
                            *ch = 0.0;
                        }
                    } else if let Some(ch0) = frame.first_mut() {
                        *ch0 = (out_l + out_r) * 0.5;
                    }
                }
            },
            |err| log::warn!("cpal audio stream error: {err}"),
            None,
        );

        match stream_res {
            Ok(stream) => {
                if let Err(e) = stream.play() {
                    log::warn!("Failed to start audio stream: {e}");
                    return Self {
                        tx: None,
                        _stream: None,
                        sfx_count,
                        sample_rate,
                    };
                }
                log::info!("Audio started ({sample_rate} Hz, {sfx_count} SFX lumps)");
                Self {
                    tx: Some(tx),
                    _stream: Some(stream),
                    sfx_count,
                    sample_rate,
                }
            }
            Err(e) => {
                log::warn!("Failed to build audio stream: {e}");
                Self {
                    tx: None,
                    _stream: None,
                    sfx_count,
                    sample_rate,
                }
            }
        }
    }

    pub fn play_sfx_spatial(&self, name: &str, ex: f32, ey: f32, px: f32, py: f32, player_yaw: f32, volume: f32) {
        let Some(tx) = &self.tx else { return };
        let dx = ex - px;
        let dy = ey - py;
        let dist = (dx * dx + dy * dy).sqrt();
        let atten = (1.0 - dist / 1400.0).clamp(0.0, 1.0);
        if atten <= 0.02 {
            return;
        }
        let right_x = player_yaw.sin();
        let right_y = -player_yaw.cos();
        let pan = if dist > 1.0 {
            ((dx * right_x + dy * right_y) / dist).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let _ = tx.send(AudioCommand::PlaySfx {
            name: name.to_string(),
            volume: volume * atten,
            pan,
        });
    }

    pub fn play_music_lump(&self, wad: &WadArchive, lump_name: &str) {
        let Some(tx) = &self.tx else { return };
        if let Some(track) = load_mus(wad, lump_name) {
            let _ = tx.send(AudioCommand::PlayMusic(track));
        }
    }

    pub fn set_volumes(&self, sfx: f32, music: f32, muted: bool) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(AudioCommand::SetVolumes { sfx, music, muted });
        }
    }
}
