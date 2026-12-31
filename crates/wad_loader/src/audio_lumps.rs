//! DMX digital sound effects, MUS music lumps, and GENMIDI OPL2 instrument bank.

use crate::wad::WadArchive;

/// Decoded DMX format-3 digital SFX lump (normalized `f32` samples in `-1.0..=1.0`).
#[derive(Clone, Debug)]
pub struct SfxSample {
    pub name: String,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

impl SfxSample {
    pub fn decode_dmx(name: &str, data: &[u8]) -> Option<Self> {
        if data.len() < 8 {
            return None;
        }
        let format = u16::from_le_bytes(data[0..2].try_into().ok()?);
        if format != 3 {
            return None;
        }
        let sample_rate = u16::from_le_bytes(data[2..4].try_into().ok()?) as u32;
        let count = u32::from_le_bytes(data[4..8].try_into().ok()?) as usize;
        if sample_rate == 0 || count == 0 {
            return None;
        }
        // Standard DMX format-3 has 16 leading pad bytes and 16 trailing pad bytes when present.
        let available = data.len() - 8;
        let (start, len) = if count >= 32 && count <= available {
            (8 + 16, count - 32)
        } else {
            (8, count.min(available))
        };
        let end = (start + len).min(data.len());
        let samples: Vec<f32> = data[start..end]
            .iter()
            .map(|&s| (s as f32 - 128.0) / 128.0)
            .collect();
        if samples.is_empty() {
            return None;
        }
        Some(Self {
            name: name.to_ascii_uppercase(),
            sample_rate,
            samples,
        })
    }
}

/// Music lump format stored inside Doom/Freedoom IWADs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicFormat {
    Mus,
    Midi,
}

/// Raw MUS or Standard MIDI (`MThd`) music lump.
#[derive(Clone, Debug)]
pub struct MusTrack {
    pub name: String,
    pub format: MusicFormat,
    pub score: Vec<u8>,
}

impl MusTrack {
    pub fn parse(name: &str, data: &[u8]) -> Option<Self> {
        if data.len() >= 16 && &data[0..4] == b"MUS\x1a" {
            let score_len = u16::from_le_bytes(data[4..6].try_into().ok()?) as usize;
            let score_start = u16::from_le_bytes(data[6..8].try_into().ok()?) as usize;
            let score_end = score_start.checked_add(score_len)?;
            if score_end > data.len() {
                return None;
            }
            return Some(Self {
                name: name.to_ascii_uppercase(),
                format: MusicFormat::Mus,
                score: data[score_start..score_end].to_vec(),
            });
        }
        if data.len() >= 14 && &data[0..4] == b"MThd" {
            return Some(Self {
                name: name.to_ascii_uppercase(),
                format: MusicFormat::Midi,
                score: data.to_vec(),
            });
        }
        None
    }
}

/// Simplified OPL2 voice parameters extracted from `GENMIDI` lump.
#[derive(Clone, Copy, Debug)]
pub struct GenMidiInstrument {
    pub flags: u16,
    pub fixed_note: u8,
    pub mod_mult: u8,
    pub mod_level: u8,
    pub mod_attack: u8,
    pub mod_decay: u8,
    pub mod_sustain: u8,
    pub mod_release: u8,
    pub car_mult: u8,
    pub car_level: u8,
    pub car_attack: u8,
    pub car_decay: u8,
    pub car_sustain: u8,
    pub car_release: u8,
    pub feedback: u8,
}

impl Default for GenMidiInstrument {
    fn default() -> Self {
        Self {
            flags: 0,
            fixed_note: 0,
            mod_mult: 1,
            mod_level: 32,
            mod_attack: 12,
            mod_decay: 6,
            mod_sustain: 6,
            mod_release: 6,
            car_mult: 1,
            car_level: 0,
            car_attack: 14,
            car_decay: 6,
            car_sustain: 8,
            car_release: 6,
            feedback: 2,
        }
    }
}

pub fn load_genmidi(wad: &WadArchive) -> Vec<GenMidiInstrument> {
    let Some(raw) = wad.lump_bytes("GENMIDI") else {
        return vec![GenMidiInstrument::default(); 175];
    };
    if raw.len() < 8 || &raw[0..8] != b"#OPL_II#" {
        return vec![GenMidiInstrument::default(); 175];
    }
    let mut out = Vec::with_capacity(175);
    for i in 0..175 {
        let base = 8 + i * 36;
        if base + 36 > raw.len() {
            out.push(GenMidiInstrument::default());
            continue;
        }
        let flags = u16::from_le_bytes(raw[base..base + 2].try_into().unwrap());
        let fixed_note = raw[base + 3];
        // Voice 0 starts at base + 4 (16 bytes).
        let v = &raw[base + 4..base + 20];
        let mod_mult = v[0] & 0x0F;
        let mod_attack = (v[1] >> 4) & 0x0F;
        let mod_decay = v[1] & 0x0F;
        let mod_sustain = (v[2] >> 4) & 0x0F;
        let mod_release = v[2] & 0x0F;
        let mod_level = v[5] & 0x3F;
        let feedback = (v[6] >> 1) & 0x07;
        let car_mult = v[7] & 0x0F;
        let car_attack = (v[8] >> 4) & 0x0F;
        let car_decay = v[8] & 0x0F;
        let car_sustain = (v[9] >> 4) & 0x0F;
        let car_release = v[9] & 0x0F;
        let car_level = v[12] & 0x3F;
        out.push(GenMidiInstrument {
            flags,
            fixed_note,
            mod_mult: mod_mult.max(1),
            mod_level,
            mod_attack,
            mod_decay,
            mod_sustain,
            mod_release,
            car_mult: car_mult.max(1),
            car_level,
            car_attack,
            car_decay,
            car_sustain,
            car_release,
            feedback,
        });
    }
    out
}

pub fn load_all_sfx(wad: &WadArchive) -> Vec<SfxSample> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // Iterate in reverse so PWAD overrides win.
    for idx in (0..wad.lumps().len()).rev() {
        let name = wad.lumps()[idx].name_str();
        if !name.starts_with("DS") || !seen.insert(name.clone()) {
            continue;
        }
        if let Some(raw) = wad.lump_bytes_by_index(idx) {
            if let Some(s) = SfxSample::decode_dmx(&name, raw) {
                out.push(s);
            }
        }
    }
    out
}

pub fn load_mus(wad: &WadArchive, name: &str) -> Option<MusTrack> {
    let raw = wad.lump_bytes(name)?;
    MusTrack::parse(name, raw)
}
