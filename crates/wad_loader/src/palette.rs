//! PLAYPAL (14 palettes x 256 RGB) and COLORMAP (34 x 256 index tables).

use crate::wad::{WadArchive, WadError, WadResult};

pub const NUM_PALETTES: usize = 14;
pub const PALETTE_LEN: usize = 256;
pub const COLORMAP_LEVELS: usize = 34;

#[derive(Clone, Debug)]
pub struct PlayPal {
    pub palettes: Vec<[[u8; 3]; PALETTE_LEN]>,
}

impl PlayPal {
    pub fn load(wad: &WadArchive) -> WadResult<Self> {
        let raw = wad.require_lump("PLAYPAL")?;
        if raw.len() < 768 {
            return Err(WadError::MalformedLump {
                name: "PLAYPAL".into(),
                reason: format!("expected at least 768 bytes, got {}", raw.len()),
            });
        }
        let count = (raw.len() / 768).min(NUM_PALETTES);
        let mut palettes = Vec::with_capacity(count);
        for p in 0..count {
            let mut pal = [[0u8; 3]; PALETTE_LEN];
            let base = p * 768;
            for i in 0..PALETTE_LEN {
                pal[i] = [raw[base + i * 3], raw[base + i * 3 + 1], raw[base + i * 3 + 2]];
            }
            palettes.push(pal);
        }
        Ok(Self { palettes })
    }

    #[inline]
    pub fn base(&self) -> &[[u8; 3]; PALETTE_LEN] {
        &self.palettes[0]
    }

    #[inline]
    pub fn get(&self, pal_idx: usize) -> &[[u8; 3]; PALETTE_LEN] {
        &self.palettes[pal_idx.min(self.palettes.len() - 1)]
    }

    /// Return a 256x4 RGBA8 slice for GPU LUT upload.
    pub fn rgba_table(&self, pal_idx: usize) -> [u8; PALETTE_LEN * 4] {
        let pal = self.get(pal_idx);
        let mut out = [255u8; PALETTE_LEN * 4];
        for i in 0..PALETTE_LEN {
            out[i * 4] = pal[i][0];
            out[i * 4 + 1] = pal[i][1];
            out[i * 4 + 2] = pal[i][2];
            out[i * 4 + 3] = 255;
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct ColorMap {
    pub maps: Vec<[u8; PALETTE_LEN]>,
}

impl ColorMap {
    pub fn load(wad: &WadArchive) -> WadResult<Self> {
        let raw = wad.require_lump("COLORMAP")?;
        if raw.len() < 256 {
            return Err(WadError::MalformedLump {
                name: "COLORMAP".into(),
                reason: format!("expected at least 256 bytes, got {}", raw.len()),
            });
        }
        let count = (raw.len() / 256).min(COLORMAP_LEVELS);
        let mut maps = Vec::with_capacity(count);
        for m in 0..count {
            let mut row = [0u8; PALETTE_LEN];
            row.copy_from_slice(&raw[m * 256..(m + 1) * 256]);
            maps.push(row);
        }
        Ok(Self { maps })
    }

    /// Shade index 0 = brightest, 31 = darkest. Map 32 = invulnerability inverse.
    #[inline]
    pub fn remap(&self, map_idx: usize, color: u8) -> u8 {
        self.maps[map_idx.min(self.maps.len() - 1)][color as usize]
    }
}
