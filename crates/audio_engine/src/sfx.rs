//! Spatial stereo SFX voice mixer for Doom DMX samples.

use std::collections::HashMap;
use std::sync::Arc;

use wad_loader::SfxSample;

const MAX_VOICES: usize = 16;

struct Voice {
    sample: Arc<SfxSample>,
    pos: f64,
    gain_l: f32,
    gain_r: f32,
    active: bool,
}

pub struct SfxMixer {
    bank: HashMap<String, Arc<SfxSample>>,
    voices: Vec<Voice>,
    sample_rate: f64,
}

impl SfxMixer {
    pub fn new(samples: Vec<SfxSample>, output_rate: u32) -> Self {
        let mut bank = HashMap::new();
        for s in samples {
            bank.insert(s.name.to_ascii_uppercase(), Arc::new(s));
        }
        Self {
            bank,
            voices: Vec::with_capacity(MAX_VOICES),
            sample_rate: output_rate.max(8000) as f64,
        }
    }

    pub fn play(&mut self, name: &str, volume: f32, pan: f32) {
        let key = name.to_ascii_uppercase();
        let Some(sample) = self.bank.get(&key).cloned() else {
            return;
        };
        let p = pan.clamp(-1.0, 1.0);
        let gain_l = volume * ((1.0 - p) * 0.5).sqrt();
        let gain_r = volume * ((1.0 + p) * 0.5).sqrt();

        if let Some(slot) = self.voices.iter_mut().find(|v| !v.active) {
            *slot = Voice {
                sample,
                pos: 0.0,
                gain_l,
                gain_r,
                active: true,
            };
        } else if self.voices.len() < MAX_VOICES {
            self.voices.push(Voice {
                sample,
                pos: 0.0,
                gain_l,
                gain_r,
                active: true,
            });
        } else if let Some(first) = self.voices.first_mut() {
            *first = Voice {
                sample,
                pos: 0.0,
                gain_l,
                gain_r,
                active: true,
            };
        }
    }

    pub fn mix_frame(&mut self, master: f32) -> (f32, f32) {
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        for v in &mut self.voices {
            if !v.active {
                continue;
            }
            let idx = v.pos as usize;
            if idx >= v.sample.samples.len() {
                v.active = false;
                continue;
            }
            let s0 = v.sample.samples[idx];
            let s1 = v.sample.samples.get(idx + 1).copied().unwrap_or(s0);
            let frac = (v.pos - idx as f64) as f32;
            let sample = s0 + (s1 - s0) * frac;
            l += sample * v.gain_l;
            r += sample * v.gain_r;
            v.pos += v.sample.sample_rate as f64 / self.sample_rate;
        }
        (l * master, r * master)
    }

    pub fn sample_count(&self) -> usize {
        self.bank.len()
    }
}
