//! Doom graphics decoders: patches (including DeePsea tall patches), wall textures,
//! flats, sprites, HUD patches, and bitmap fonts.

use std::collections::HashMap;

use crate::palette::PlayPal;
use crate::wad::{name_from_str, name_to_string, normalize_name, WadArchive, WadError, WadResult};

/// Indexed image with optional transparent pixels (`None`).
#[derive(Clone, Debug)]
pub struct Patch {
    pub width: u16,
    pub height: u16,
    pub left_offset: i16,
    pub top_offset: i16,
    /// Row-major (`y * width + x`). `None` = transparent.
    pub pixels: Vec<Option<u8>>,
}

impl Patch {
    pub fn decode(data: &[u8], name: &str) -> WadResult<Self> {
        if data.len() < 8 {
            return Err(WadError::MalformedLump {
                name: name.into(),
                reason: "patch shorter than 8-byte header".into(),
            });
        }
        let width = u16::from_le_bytes(data[0..2].try_into().unwrap());
        let height = u16::from_le_bytes(data[2..4].try_into().unwrap());
        let left_offset = i16::from_le_bytes(data[4..6].try_into().unwrap());
        let top_offset = i16::from_le_bytes(data[6..8].try_into().unwrap());

        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return Err(WadError::MalformedLump {
                name: name.into(),
                reason: format!("invalid patch dimensions {width}x{height}"),
            });
        }
        let w = width as usize;
        let h = height as usize;
        let col_table_end = 8 + w * 4;
        if col_table_end > data.len() {
            return Err(WadError::MalformedLump {
                name: name.into(),
                reason: "column offset table truncated".into(),
            });
        }

        let mut pixels = vec![None; w * h];
        for x in 0..w {
            let off_pos = 8 + x * 4;
            let col_off = u32::from_le_bytes(data[off_pos..off_pos + 4].try_into().unwrap()) as usize;
            if col_off >= data.len() {
                continue;
            }
            let mut cursor = col_off;
            let mut prev_top: i32 = -1;
            let mut guard = 0usize;
            while cursor < data.len() && guard < 4096 {
                guard += 1;
                let topdelta = data[cursor];
                if topdelta == 0xFF {
                    break;
                }
                // DeePsea tall-patch support: if topdelta <= prev_top, treat as relative delta.
                let y_start = if (topdelta as i32) <= prev_top {
                    prev_top + topdelta as i32
                } else {
                    topdelta as i32
                };
                prev_top = y_start;

                if cursor + 3 > data.len() {
                    break;
                }
                let length = data[cursor + 1] as usize;
                // Skip topdelta, length, and 1 unused pre-pad byte.
                let data_start = cursor + 3;
                let data_end = data_start + length;
                if data_end > data.len() {
                    break;
                }
                for dy in 0..length {
                    let py = y_start + dy as i32;
                    if py >= 0 && (py as usize) < h {
                        pixels[py as usize * w + x] = Some(data[data_start + dy]);
                    }
                }
                // Advance past pixel bytes + 1 unused post-pad byte.
                cursor = data_end + 1;
            }
        }

        Ok(Self {
            width,
            height,
            left_offset,
            top_offset,
            pixels,
        })
    }

    pub fn to_rgba(&self, pal: &PlayPal, pal_idx: usize) -> Vec<u8> {
        let p = pal.get(pal_idx);
        let mut rgba = Vec::with_capacity(self.pixels.len() * 4);
        for px in &self.pixels {
            match px {
                Some(idx) => {
                    let c = p[*idx as usize];
                    rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
                }
                None => rgba.extend_from_slice(&[0, 0, 0, 0]),
            }
        }
        rgba
    }

    pub fn mirrored(&self) -> Self {
        let w = self.width as usize;
        let h = self.height as usize;
        let mut pixels = vec![None; w * h];
        for y in 0..h {
            for x in 0..w {
                pixels[y * w + (w - 1 - x)] = self.pixels[y * w + x];
            }
        }
        Self {
            width: self.width,
            height: self.height,
            left_offset: (self.width as i16) - self.left_offset,
            top_offset: self.top_offset,
            pixels,
        }
    }
}

/// Composite wall texture (from TEXTURE1/TEXTURE2 + PNAMES).
#[derive(Clone, Debug)]
pub struct TextureImage {
    pub name: String,
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<Option<u8>>,
    pub has_transparency: bool,
}

impl TextureImage {
    pub fn to_rgba(&self, pal: &PlayPal, pal_idx: usize) -> Vec<u8> {
        let p = pal.get(pal_idx);
        let mut rgba = Vec::with_capacity(self.pixels.len() * 4);
        for px in &self.pixels {
            match px {
                Some(idx) => {
                    let c = p[*idx as usize];
                    rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
                }
                None => rgba.extend_from_slice(&[0, 0, 0, 0]),
            }
        }
        rgba
    }
}

/// Raw 64x64 floor/ceiling flat.
#[derive(Clone, Debug)]
pub struct FlatImage {
    pub name: String,
    pub pixels: [u8; 64 * 64],
}

impl FlatImage {
    pub fn to_rgba(&self, pal: &PlayPal, pal_idx: usize) -> Vec<u8> {
        let p = pal.get(pal_idx);
        let mut rgba = Vec::with_capacity(64 * 64 * 4);
        for &idx in &self.pixels {
            let c = p[idx as usize];
            rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
        rgba
    }
}

/// Sprite lookup table keyed by `(4-byte prefix, frame ASCII uppercase, rotation 0..=8)`.
#[derive(Clone, Debug, Default)]
pub struct SpriteStore {
    pub patches: Vec<Patch>,
    pub names: Vec<String>,
    /// Maps `(prefix, frame, rot)` -> `(patch_index, mirrored)`.
    lookup: HashMap<([u8; 4], u8, u8), (usize, bool)>,
}

impl SpriteStore {
    pub fn load(wad: &WadArchive) -> Self {
        let mut store = Self::default();
        let indices = wad.lumps_between(&["S_START", "SS_START"], &["S_END", "SS_END"]);
        for idx in indices {
            let entry = &wad.lumps()[idx];
            let name = entry.name_str();
            let nb = name.as_bytes();
            if nb.len() != 6 && nb.len() != 8 {
                continue;
            }
            let Some(raw) = wad.lump_bytes_by_index(idx) else {
                continue;
            };
            let Ok(patch) = Patch::decode(raw, &name) else {
                continue;
            };
            let p_idx = store.patches.len();
            store.patches.push(patch);
            store.names.push(name.clone());

            let prefix: [u8; 4] = [nb[0], nb[1], nb[2], nb[3]];
            let frame = nb[4].to_ascii_uppercase();
            if nb[5].is_ascii_digit() {
                let rot = nb[5] - b'0';
                store.lookup.insert((prefix, frame, rot), (p_idx, false));
            }
            if nb.len() == 8 && nb[7].is_ascii_digit() {
                let frame2 = nb[6].to_ascii_uppercase();
                let rot2 = nb[7] - b'0';
                store.lookup.insert((prefix, frame2, rot2), (p_idx, true));
            }
        }
        store
    }

    /// Retrieve `(patch_index, mirrored)` for a sprite frame and rotation (0 falls back cleanly).
    pub fn get(&self, prefix: [u8; 4], frame: u8, rotation: u8) -> Option<(usize, bool)> {
        let f = frame.to_ascii_uppercase();
        if let Some(&v) = self.lookup.get(&(prefix, f, rotation)) {
            return Some(v);
        }
        if let Some(&v) = self.lookup.get(&(prefix, f, 0)) {
            return Some(v);
        }
        // Try rotation 1 as last resort.
        self.lookup.get(&(prefix, f, 1)).copied()
    }

    pub fn get_patch(&self, prefix: [u8; 4], frame: u8, rotation: u8) -> Option<(&Patch, bool)> {
        let (idx, mir) = self.get(prefix, frame, rotation)?;
        Some((&self.patches[idx], mir))
    }

    pub fn get_by_lump_name(&self, name: &str) -> Option<&Patch> {
        let upper = name.to_ascii_uppercase();
        let pos = self.names.iter().position(|n| n == &upper)?;
        self.patches.get(pos)
    }

    /// Convenience helper using 4-byte ASCII string prefix.
    pub fn get_str(&self, prefix: &str, frame: char, rotation: u8) -> Option<(usize, bool)> {
        let b = prefix.as_bytes();
        if b.len() < 4 {
            return None;
        }
        self.get([b[0], b[1], b[2], b[3]], frame as u8, rotation)
    }
}

/// Complete decoded graphical asset bank for a WAD.
#[derive(Clone, Debug)]
pub struct AssetBank {
    pub playpal: PlayPal,
    pub textures: HashMap<String, TextureImage>,
    pub texture_order: Vec<String>,
    pub flats: HashMap<String, FlatImage>,
    pub flat_order: Vec<String>,
    pub sprites: SpriteStore,
    pub hud_patches: HashMap<String, Patch>,
}

impl AssetBank {
    pub fn load(wad: &WadArchive) -> WadResult<Self> {
        let playpal = PlayPal::load(wad)?;
        let (textures, texture_order) = load_wall_textures(wad)?;
        let (flats, flat_order) = load_flats(wad);
        let sprites = SpriteStore::load(wad);
        let hud_patches = load_hud_patches(wad);

        Ok(Self {
            playpal,
            textures,
            texture_order,
            flats,
            flat_order,
            sprites,
            hud_patches,
        })
    }

    pub fn get_texture(&self, name: &str) -> Option<&TextureImage> {
        let key = name.trim_end_matches('\0').to_ascii_uppercase();
        if key == "-" || key.is_empty() {
            return None;
        }
        self.textures.get(&key)
    }

    pub fn get_flat(&self, name: &str) -> Option<&FlatImage> {
        let key = name.trim_end_matches('\0').to_ascii_uppercase();
        self.flats.get(&key)
    }

    pub fn get_hud_patch(&self, name: &str) -> Option<&Patch> {
        let key = name.to_ascii_uppercase();
        self.hud_patches.get(&key)
    }
}

fn load_pnames(wad: &WadArchive) -> WadResult<Vec<String>> {
    let raw = wad.require_lump("PNAMES")?;
    if raw.len() < 4 {
        return Err(WadError::MalformedLump {
            name: "PNAMES".into(),
            reason: "shorter than 4 bytes".into(),
        });
    }
    let count = u32::from_le_bytes(raw[0..4].try_into().unwrap()) as usize;
    let mut names = Vec::with_capacity(count);
    for i in 0..count {
        let off = 4 + i * 8;
        if off + 8 > raw.len() {
            break;
        }
        names.push(name_to_string(&normalize_name(&raw[off..off + 8])));
    }
    Ok(names)
}

fn load_wall_textures(wad: &WadArchive) -> WadResult<(HashMap<String, TextureImage>, Vec<String>)> {
    let pnames = load_pnames(wad)?;
    let mut patch_cache: HashMap<String, Option<Patch>> = HashMap::new();
    let mut textures = HashMap::new();
    let mut order = Vec::new();

    for lump_name in ["TEXTURE1", "TEXTURE2"] {
        let Some(raw) = wad.lump_bytes(lump_name) else {
            continue;
        };
        if raw.len() < 4 {
            continue;
        }
        let num_tex = u32::from_le_bytes(raw[0..4].try_into().unwrap()) as usize;
        for i in 0..num_tex {
            let off_pos = 4 + i * 4;
            if off_pos + 4 > raw.len() {
                break;
            }
            let off = u32::from_le_bytes(raw[off_pos..off_pos + 4].try_into().unwrap()) as usize;
            if off + 22 > raw.len() {
                continue;
            }
            let name = name_to_string(&normalize_name(&raw[off..off + 8]));
            let width = u16::from_le_bytes(raw[off + 12..off + 14].try_into().unwrap());
            let height = u16::from_le_bytes(raw[off + 14..off + 16].try_into().unwrap());
            let patch_count = u16::from_le_bytes(raw[off + 20..off + 22].try_into().unwrap()) as usize;
            if width == 0 || height == 0 || width > 4096 || height > 4096 {
                continue;
            }
            let tw = width as usize;
            let th = height as usize;
            let mut pixels = vec![None; tw * th];

            for p in 0..patch_count {
                let po = off + 22 + p * 10;
                if po + 10 > raw.len() {
                    break;
                }
                let origin_x = i16::from_le_bytes(raw[po..po + 2].try_into().unwrap()) as i32;
                let origin_y = i16::from_le_bytes(raw[po + 2..po + 4].try_into().unwrap()) as i32;
                let patch_idx = u16::from_le_bytes(raw[po + 4..po + 6].try_into().unwrap()) as usize;
                let Some(pname) = pnames.get(patch_idx) else {
                    continue;
                };
                let decoded = patch_cache.entry(pname.clone()).or_insert_with(|| {
                    let bytes = wad.lump_bytes(pname)?;
                    Patch::decode(bytes, pname).ok()
                });
                let Some(patch) = decoded.as_ref() else {
                    continue;
                };
                let pw = patch.width as usize;
                let ph = patch.height as usize;
                for py in 0..ph {
                    let dy = origin_y + py as i32;
                    if dy < 0 || dy >= th as i32 {
                        continue;
                    }
                    for px in 0..pw {
                        let dx = origin_x + px as i32;
                        if dx < 0 || dx >= tw as i32 {
                            continue;
                        }
                        if let Some(c) = patch.pixels[py * pw + px] {
                            pixels[dy as usize * tw + dx as usize] = Some(c);
                        }
                    }
                }
            }

            let has_transparency = pixels.iter().any(|p| p.is_none());
            if !textures.contains_key(&name) {
                order.push(name.clone());
            }
            textures.insert(
                name.clone(),
                TextureImage {
                    name,
                    width,
                    height,
                    pixels,
                    has_transparency,
                },
            );
        }
    }

    Ok((textures, order))
}

fn load_flats(wad: &WadArchive) -> (HashMap<String, FlatImage>, Vec<String>) {
    let mut flats = HashMap::new();
    let mut order = Vec::new();
    let indices = wad.lumps_between(&["F_START", "FF_START"], &["F_END", "FF_END"]);
    for idx in indices {
        let entry = &wad.lumps()[idx];
        if entry.size < 4096 {
            continue;
        }
        let Some(raw) = wad.lump_bytes_by_index(idx) else {
            continue;
        };
        let mut pixels = [0u8; 4096];
        pixels.copy_from_slice(&raw[..4096]);
        let name = entry.name_str();
        if !flats.contains_key(&name) {
            order.push(name.clone());
        }
        flats.insert(name.clone(), FlatImage { name, pixels });
    }
    (flats, order)
}

fn load_hud_patches(wad: &WadArchive) -> HashMap<String, Patch> {
    let mut out = HashMap::new();
    let mut try_load = |name: &str| {
        if let Some(bytes) = wad.lump_bytes(name) {
            if let Ok(patch) = Patch::decode(bytes, name) {
                out.insert(name.to_ascii_uppercase(), patch);
            }
        }
    };

    for base in [
        "STBAR", "STARMS", "STTPRCNT", "STTMINUS", "STDISK", "M_DOOM", "TITLEPIC", "INTERPIC",
        "CREDIT", "M_NGAME", "M_OPTION", "M_LOADG", "M_SAVEG", "M_QUITG", "M_SKULL1", "M_SKULL2",
        "M_NEWG", "M_SKILL", "M_JKILL", "M_ROUGH", "M_HURT", "M_ULTRA", "M_NMARE",
        "BRDR_T", "BRDR_B", "BRDR_L", "BRDR_R",
        "STFB0", "STFB1", "STFB2", "STFB3",
        "STFDEAD0", "STFGOD0", "STFOUCH0", "STFEVL0", "STFKILL0",
    ] {
        try_load(base);
    }
    for d in 0..=9 {
        try_load(&format!("STTNUM{d}"));
        try_load(&format!("STYSNUM{d}"));
        try_load(&format!("STGNUM{d}"));
    }
    for k in 0..=5 {
        try_load(&format!("STKEYS{k}"));
    }
    for pain in 0..=4 {
        for dir in 0..=2 {
            try_load(&format!("STFST{pain}{dir}"));
        }
        try_load(&format!("STFTL{pain}0"));
        try_load(&format!("STFTR{pain}0"));
        try_load(&format!("STFOUCH{pain}"));
        try_load(&format!("STFEVL{pain}"));
        try_load(&format!("STFKILL{pain}"));
    }
    for code in 33..=95 {
        try_load(&format!("STCFN{code:03}"));
    }

    // Also include sky patches (RSKY1..3, SKY1..4).
    for sky in ["RSKY1", "RSKY2", "RSKY3", "SKY1", "SKY2", "SKY3", "SKY4"] {
        try_load(sky);
    }

    out
}

pub fn lookup_lump_name_exists(wad: &WadArchive, name: &str) -> bool {
    wad.lump_index(&name_to_string(&name_from_str(name))).is_some()
}
