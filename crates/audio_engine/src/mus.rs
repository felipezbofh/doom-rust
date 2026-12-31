//! Pure-Rust MUS (140 Hz) event sequencer + 2-operator FM synthesizer driven by `GENMIDI`.

use std::f32::consts::TAU;

use wad_loader::{GenMidiInstrument, MusTrack};

const MAX_SYNTH_VOICES: usize = 16;

#[derive(Clone, Copy)]
struct FmVoice {
    active: bool,
    channel: u8,
    note: u8,
    phase_c: f32,
    phase_m: f32,
    freq: f32,
    env: f32,
    env_decay: f32,
    release: bool,
    velocity: f32,
    mod_mult: f32,
    car_mult: f32,
    mod_index: f32,
    is_perc: bool,
    noise_seed: u32,
}

impl Default for FmVoice {
    fn default() -> Self {
        Self {
            active: false,
            channel: 0,
            note: 0,
            phase_c: 0.0,
            phase_m: 0.0,
            freq: 440.0,
            env: 0.0,
            env_decay: 0.9997,
            release: false,
            velocity: 0.5,
            mod_mult: 1.0,
            car_mult: 1.0,
            mod_index: 1.0,
            is_perc: false,
            noise_seed: 0x12345678,
        }
    }
}

pub struct MusSynth {
    instruments: Vec<GenMidiInstrument>,
    track: Option<MusTrack>,
    cursor: usize,
    wait_samples: f64,
    sample_rate: f64,
    voices: [FmVoice; MAX_SYNTH_VOICES],
    chan_vol: [f32; 16],
    chan_inst: [usize; 16],
    chan_pitch: [f32; 16],
    last_vel: [u8; 16],
}

impl MusSynth {
    pub fn new(instruments: Vec<GenMidiInstrument>, output_rate: u32) -> Self {
        Self {
            instruments,
            track: None,
            cursor: 0,
            wait_samples: 0.0,
            sample_rate: output_rate.max(8000) as f64,
            voices: [FmVoice::default(); MAX_SYNTH_VOICES],
            chan_vol: [0.8; 16],
            chan_inst: [0; 16],
            chan_pitch: [0.0; 16],
            last_vel: [96; 16],
        }
    }

    pub fn load_track(&mut self, track: MusTrack) {
        self.cursor = 0;
        self.wait_samples = 0.0;
        for v in &mut self.voices {
            v.active = false;
        }
        if track.format == wad_loader::MusicFormat::Midi {
            // Convert Standard MIDI (`MThd`) into a flat stream or store for SMF playback.
            let converted = convert_smf_to_mus_score(&track.score);
            self.track = Some(MusTrack {
                name: track.name,
                format: wad_loader::MusicFormat::Mus,
                score: converted,
            });
        } else {
            self.track = Some(track);
        }
    }

    fn process_events(&mut self) {
        let Some(score) = self.track.as_ref().map(|t| t.score.clone()) else {
            return;
        };
        if score.is_empty() {
            return;
        }

        let mut guard = 0usize;
        while self.wait_samples <= 0.0 && guard < 128 {
            guard += 1;
            if self.cursor >= score.len() {
                self.cursor = 0;
                break;
            }
            let desc = score[self.cursor];
            self.cursor += 1;
            let last = (desc & 0x80) != 0;
            let ev_type = (desc >> 4) & 0x07;
            let ch = (desc & 0x0F) as usize;

            match ev_type {
                // Release note
                0 => {
                    if self.cursor < score.len() {
                        let note = score[self.cursor] & 0x7F;
                        self.cursor += 1;
                        self.note_off(ch as u8, note);
                    }
                }
                // Play note
                1 => {
                    if self.cursor < score.len() {
                        let b = score[self.cursor];
                        self.cursor += 1;
                        let note = b & 0x7F;
                        let vel = if (b & 0x80) != 0 && self.cursor < score.len() {
                            let v = score[self.cursor] & 0x7F;
                            self.cursor += 1;
                            self.last_vel[ch] = v;
                            v
                        } else {
                            self.last_vel[ch]
                        };
                        self.note_on(ch, note, vel);
                    }
                }
                // Pitch wheel
                2 => {
                    if self.cursor < score.len() {
                        let p = score[self.cursor] as f32;
                        self.cursor += 1;
                        self.chan_pitch[ch] = ((p - 128.0) / 64.0).clamp(-2.0, 2.0);
                    }
                }
                // System event
                3 => {
                    if self.cursor < score.len() {
                        let sys = score[self.cursor];
                        self.cursor += 1;
                        if sys == 10 || sys == 11 {
                            for v in &mut self.voices {
                                v.active = false;
                            }
                        }
                    }
                }
                // Change controller
                4 => {
                    if self.cursor + 1 < score.len() {
                        let ctrl = score[self.cursor];
                        let val = score[self.cursor + 1];
                        self.cursor += 2;
                        match ctrl {
                            0 => self.chan_inst[ch] = val as usize,
                            3 => self.chan_vol[ch] = (val as f32 / 127.0).clamp(0.0, 1.0),
                            _ => {}
                        }
                    }
                }
                // End of score -> loop
                6 => {
                    self.cursor = 0;
                    self.wait_samples = self.sample_rate * 0.05;
                    break;
                }
                _ => {}
            }

            if last {
                let mut ticks: u32 = 0;
                for _ in 0..4 {
                    if self.cursor >= score.len() {
                        break;
                    }
                    let b = score[self.cursor];
                    self.cursor += 1;
                    ticks = (ticks << 7) | (b & 0x7F) as u32;
                    if (b & 0x80) == 0 {
                        break;
                    }
                }
                self.wait_samples += (ticks as f64 / 140.0) * self.sample_rate;
            }
        }
    }

    fn note_on(&mut self, ch: usize, note: u8, vel: u8) {
        let is_perc = ch == 15;
        let inst_idx = if is_perc {
            (128 + note.saturating_sub(35) as usize).min(self.instruments.len() - 1)
        } else {
            self.chan_inst[ch].min(self.instruments.len() - 1)
        };
        let inst = self.instruments[inst_idx];
        let eff_note = if is_perc && inst.fixed_note > 0 {
            inst.fixed_note
        } else {
            note
        };
        let semitones = eff_note as f32 + self.chan_pitch[ch] - 69.0;
        let freq = 440.0 * (semitones / 12.0).exp2();
        let decay = if is_perc {
            0.9988
        } else {
            let d = inst.car_decay as f32 / 15.0;
            0.9992 + (1.0 - d) * 0.00068
        };

        let slot = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or(0);
        self.voices[slot] = FmVoice {
            active: true,
            channel: ch as u8,
            note,
            phase_c: 0.0,
            phase_m: 0.0,
            freq: freq.clamp(40.0, 6000.0),
            env: 1.0,
            env_decay: decay,
            release: false,
            velocity: (vel as f32 / 127.0) * self.chan_vol[ch],
            mod_mult: inst.mod_mult.min(8) as f32,
            car_mult: inst.car_mult.min(4) as f32,
            mod_index: ((63 - inst.mod_level.min(63)) as f32 / 63.0) * 1.8,
            is_perc,
            noise_seed: 0x9E37_79B9u32 ^ (note as u32).wrapping_mul(2654435761),
        };
    }

    fn note_off(&mut self, ch: u8, note: u8) {
        for v in &mut self.voices {
            if v.active && v.channel == ch && v.note == note {
                v.release = true;
            }
        }
    }

    pub fn next_sample(&mut self, music_vol: f32) -> f32 {
        if self.track.is_none() || music_vol <= 0.001 {
            return 0.0;
        }
        self.wait_samples -= 1.0;
        if self.wait_samples <= 0.0 {
            self.process_events();
        }
        let inv_sr = 1.0 / self.sample_rate as f32;
        let mut sum = 0.0f32;
        for v in &mut self.voices {
            if !v.active {
                continue;
            }
            let out = if v.is_perc {
                v.noise_seed = v.noise_seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = ((v.noise_seed >> 16) as f32 / 32768.0) - 1.0;
                let thump = (v.phase_c * TAU).sin();
                v.phase_c = (v.phase_c + (90.0 + v.env * 70.0) * inv_sr).fract();
                n * 0.45 + thump * 0.55
            } else {
                let m = (v.phase_m * TAU).sin() * v.mod_index * v.env;
                let c = (v.phase_c * TAU + m).sin();
                v.phase_m = (v.phase_m + v.freq * v.mod_mult * inv_sr).fract();
                v.phase_c = (v.phase_c + v.freq * v.car_mult * inv_sr).fract();
                c
            };
            sum += out * v.env * v.velocity;
            v.env *= if v.release { 0.996 } else { v.env_decay };
            if v.env < 0.002 {
                v.active = false;
            }
        }
        (sum * 0.14 * music_vol).clamp(-0.6, 0.6)
    }
}

/// Lightweight Standard MIDI File (`MThd`) -> 140 Hz MUS score converter so Freedoom v0.13.0
/// MIDI music lumps play seamlessly through the built-in `GENMIDI` 2-op FM synth.
fn convert_smf_to_mus_score(data: &[u8]) -> Vec<u8> {
    if data.len() < 14 || &data[0..4] != b"MThd" {
        return Vec::new();
    }
    let header_len = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
    let num_tracks = u16::from_be_bytes(data[10..12].try_into().unwrap()) as usize;
    let ticks_per_qn = u16::from_be_bytes(data[12..14].try_into().unwrap()).max(1) as f64;
    let mut pos = 8 + header_len;

    // Collect `(abs_sec, raw_event)` across all tracks.
    let mut events: Vec<(f64, Vec<u8>)> = Vec::new();
    let mut sec_per_qn = 0.5f64; // default 120 BPM

    for _ in 0..num_tracks {
        if pos + 8 > data.len() {
            break;
        }
        let tag = &data[pos..pos + 4];
        let trk_len = u32::from_be_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        let trk_end = (pos + trk_len).min(data.len());
        if tag != b"MTrk" {
            pos = trk_end;
            continue;
        }

        let mut p = pos;
        let mut abs_tick: u64 = 0;
        let mut running_status: u8 = 0;
        while p < trk_end {
            let mut delta: u32 = 0;
            for _ in 0..4 {
                if p >= trk_end {
                    break;
                }
                let b = data[p];
                p += 1;
                delta = (delta << 7) | (b & 0x7F) as u32;
                if (b & 0x80) == 0 {
                    break;
                }
            }
            abs_tick += delta as u64;
            if p >= trk_end {
                break;
            }
            let status = if (data[p] & 0x80) != 0 {
                let s = data[p];
                p += 1;
                if s < 0xF0 {
                    running_status = s;
                }
                s
            } else {
                running_status
            };
            let t_sec = (abs_tick as f64 / ticks_per_qn) * sec_per_qn;

            if status == 0xFF {
                if p >= trk_end { break; }
                let meta = data[p];
                p += 1;
                let mut len: usize = 0;
                for _ in 0..4 {
                    if p >= trk_end { break; }
                    let b = data[p];
                    p += 1;
                    len = (len << 7) | (b & 0x7F) as usize;
                    if (b & 0x80) == 0 { break; }
                }
                if meta == 0x51 && len == 3 && p + 3 <= trk_end {
                    let us = ((data[p] as u32) << 16) | ((data[p + 1] as u32) << 8) | data[p + 2] as u32;
                    if us > 0 {
                        sec_per_qn = us as f64 / 1_000_000.0;
                    }
                }
                p = (p + len).min(trk_end);
            } else if status == 0xF0 || status == 0xF7 {
                let mut len: usize = 0;
                for _ in 0..4 {
                    if p >= trk_end { break; }
                    let b = data[p];
                    p += 1;
                    len = (len << 7) | (b & 0x7F) as usize;
                    if (b & 0x80) == 0 { break; }
                }
                p = (p + len).min(trk_end);
            } else {
                let kind = status & 0xF0;
                let ch = status & 0x0F;
                let mus_ch = if ch == 9 { 15 } else if ch == 15 { 9 } else { ch };
                match kind {
                    0x80 if p + 2 <= trk_end => {
                        let note = data[p] & 0x7F;
                        p += 2;
                        events.push((t_sec, vec![(0 << 4) | mus_ch, note]));
                    }
                    0x90 if p + 2 <= trk_end => {
                        let note = data[p] & 0x7F;
                        let vel = data[p + 1] & 0x7F;
                        p += 2;
                        if vel == 0 {
                            events.push((t_sec, vec![(0 << 4) | mus_ch, note]));
                        } else {
                            events.push((t_sec, vec![(1 << 4) | mus_ch, note | 0x80, vel]));
                        }
                    }
                    0xC0 if p + 1 <= trk_end => {
                        let prog = data[p] & 0x7F;
                        p += 1;
                        events.push((t_sec, vec![(4 << 4) | mus_ch, 0, prog]));
                    }
                    0xB0 if p + 2 <= trk_end => {
                        let ctrl = data[p];
                        let val = data[p + 1];
                        p += 2;
                        if ctrl == 7 {
                            events.push((t_sec, vec![(4 << 4) | mus_ch, 3, val]));
                        }
                    }
                    0xA0 | 0xE0 => p = (p + 2).min(trk_end),
                    0xD0 => p = (p + 1).min(trk_end),
                    _ => {}
                }
            }
        }
        pos = trk_end;
    }

    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut mus = Vec::with_capacity(events.len() * 4);
    for i in 0..events.len() {
        let cur_tick = (events[i].0 * 140.0).round() as u64;
        let next_tick = events
            .get(i + 1)
            .map(|e| (e.0 * 140.0).round() as u64)
            .unwrap_or(cur_tick + 140);
        let gap = next_tick.saturating_sub(cur_tick).min(2000) as u32;
        let ev = &events[i].1;
        if ev.is_empty() {
            continue;
        }
        let header = if gap > 0 { ev[0] | 0x80 } else { ev[0] & 0x7F };
        mus.push(header);
        mus.extend_from_slice(&ev[1..]);
        if gap > 0 {
            let mut bytes = [0u8; 4];
            let mut n = 0;
            let mut val = gap;
            bytes[n] = (val & 0x7F) as u8;
            val >>= 7;
            n += 1;
            while val > 0 && n < 4 {
                bytes[n] = ((val & 0x7F) as u8) | 0x80;
                val >>= 7;
                n += 1;
            }
            for k in (0..n).rev() {
                mus.push(bytes[k]);
            }
        }
    }
    // End marker
    mus.push(0x60);
    mus
}
