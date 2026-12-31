//! Shelf-packing GPU texture atlas builder for wall textures, flats, sprites, and HUD patches.

use std::collections::HashMap;

use wad_loader::{AssetBank, MapData, Patch, PlayPal};

#[derive(Clone, Copy, Debug)]
pub struct AtlasRegion {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub width: u32,
    pub height: u32,
    pub left_offset: i16,
    pub top_offset: i16,
    pub has_alpha: bool,
}

pub struct ShelfPacker {
    pub size: u32,
    pub pixels: Vec<u8>,
    cur_x: u32,
    cur_y: u32,
    row_h: u32,
}

impl ShelfPacker {
    pub fn new(size: u32) -> Self {
        Self {
            size,
            pixels: vec![0; (size * size * 4) as usize],
            cur_x: 1,
            cur_y: 1,
            row_h: 0,
        }
    }

    pub fn insert(&mut self, w: u32, h: u32, rgba: &[u8], has_alpha: bool) -> Option<AtlasRegion> {
        if w == 0 || h == 0 || w + 2 > self.size || h + 2 > self.size {
            return None;
        }
        if self.cur_x + w + 2 > self.size {
            self.cur_x = 1;
            self.cur_y += self.row_h + 2;
            self.row_h = 0;
        }
        if self.cur_y + h + 2 > self.size {
            return None;
        }

        let ox = self.cur_x;
        let oy = self.cur_y;
        let stride = self.size as usize * 4;
        for y in 0..h {
            let src_start = (y * w * 4) as usize;
            let src_end = src_start + (w * 4) as usize;
            let dst_start = (oy + y) as usize * stride + (ox * 4) as usize;
            if src_end <= rgba.len() && dst_start + (w * 4) as usize <= self.pixels.len() {
                self.pixels[dst_start..dst_start + (w * 4) as usize]
                    .copy_from_slice(&rgba[src_start..src_end]);
            }
        }
        // 1px border clamp to reduce mip/linear bleeding.
        for x in 0..w {
            let top_src = (oy as usize) * stride + ((ox + x) * 4) as usize;
            let top_dst = ((oy - 1) as usize) * stride + ((ox + x) * 4) as usize;
            let bot_src = ((oy + h - 1) as usize) * stride + ((ox + x) * 4) as usize;
            let bot_dst = ((oy + h) as usize) * stride + ((ox + x) * 4) as usize;
            for c in 0..4 {
                self.pixels[top_dst + c] = self.pixels[top_src + c];
                self.pixels[bot_dst + c] = self.pixels[bot_src + c];
            }
        }

        self.cur_x += w + 2;
        self.row_h = self.row_h.max(h);

        let inv = 1.0 / self.size as f32;
        Some(AtlasRegion {
            u0: (ox as f32 + 0.5) * inv,
            v0: (oy as f32 + 0.5) * inv,
            u1: (ox as f32 + w as f32 - 0.5) * inv,
            v1: (oy as f32 + h as f32 - 0.5) * inv,
            width: w,
            height: h,
            left_offset: 0,
            top_offset: 0,
            has_alpha,
        })
    }
}

pub struct BuiltAtlases {
    pub world_size: u32,
    pub world_rgba: Vec<u8>,
    pub walls: HashMap<String, AtlasRegion>,
    pub flats: HashMap<String, AtlasRegion>,
    pub sprites: HashMap<( [u8; 4], u8, u8 ), (AtlasRegion, bool)>,
    pub fallback_region: AtlasRegion,

    pub hud_size: u32,
    pub hud_rgba: Vec<u8>,
    pub hud_patches: HashMap<String, AtlasRegion>,
    pub weapons: HashMap<([u8; 4], u8), AtlasRegion>,
    pub white_region: AtlasRegion,

    pub sky_width: u32,
    pub sky_height: u32,
    pub sky_rgba: Vec<u8>,
}

impl BuiltAtlases {
    pub fn build(map: &MapData, assets: &AssetBank, max_dim: u32) -> Self {
        let atlas_size = max_dim.clamp(1024, 4096);
        let mut world = ShelfPacker::new(atlas_size);

        // Insert a neutral gray fallback swatch first.
        let mut gray = vec![0u8; 16 * 16 * 4];
        for px in gray.chunks_exact_mut(4) {
            px.copy_from_slice(&[110, 108, 104, 255]);
        }
        let fallback_region = world.insert(16, 16, &gray, false).unwrap();

        // Collect all wall textures referenced by this map first so they are guaranteed to fit.
        let mut used_walls = std::collections::BTreeSet::new();
        for sd in &map.sidedefs {
            for name in [&sd.upper_tex, &sd.middle_tex, &sd.lower_tex] {
                if !name.is_empty() && name != "-" {
                    used_walls.insert(name.clone());
                }
            }
        }
        let mut walls = HashMap::new();
        for name in used_walls {
            if let Some(tex) = assets.get_texture(&name) {
                let rgba = tex.to_rgba(&assets.playpal, 0);
                if let Some(reg) = world.insert(tex.width as u32, tex.height as u32, &rgba, tex.has_transparency) {
                    walls.insert(name, reg);
                }
            }
        }

        // Pack all flats referenced by this map (plus extra if room remains).
        let mut used_flats = std::collections::BTreeSet::new();
        for s in &map.sectors {
            if !s.floor_tex.is_empty() && s.floor_tex != "F_SKY1" {
                used_flats.insert(s.floor_tex.clone());
            }
            if !s.ceiling_tex.is_empty() && s.ceiling_tex != "F_SKY1" {
                used_flats.insert(s.ceiling_tex.clone());
            }
        }
        let mut flats = HashMap::new();
        for name in used_flats {
            if let Some(flat) = assets.get_flat(&name) {
                let rgba = flat.to_rgba(&assets.playpal, 0);
                if let Some(reg) = world.insert(64, 64, &rgba, false) {
                    flats.insert(name, reg);
                }
            }
        }

        // Pack world sprites (monsters, pickups, decorations, projectiles, effects).
        let mut sprites = HashMap::new();
        let sprite_prefixes: &[[u8; 4]] = &[
            *b"POSS", *b"SPOS", *b"CPOS", *b"TROO", *b"SARG", *b"HEAD", *b"SKUL",
            *b"BOSS", *b"BOS2", *b"VILE", *b"SKEL", *b"FATT", *b"BSPI", *b"PAIN",
            *b"SPID", *b"CYBR", *b"SSWV", *b"BAR1", *b"BEXP",
            *b"SHOT", *b"SGN2", *b"MGUN", *b"LAUN", *b"PLAS", *b"CSAW", *b"BFUG",
            *b"CLIP", *b"AMMO", *b"SHEL", *b"SBOX", *b"ROCK", *b"BROK", *b"CELL", *b"CELP", *b"BPAK",
            *b"STIM", *b"MEDI", *b"SOUL", *b"BON1", *b"BON2", *b"ARM1", *b"ARM2", *b"MEGA",
            *b"PINV", *b"PSTR", *b"PINS", *b"SUIT", *b"PMAP", *b"PVIS",
            *b"BKEY", *b"YKEY", *b"RKEY", *b"BSKU", *b"YSKU", *b"RSKU",
            *b"COLU", *b"ELEC", *b"TLMP", *b"TLP2", *b"COL1", *b"COL2", *b"COL3", *b"COL4", *b"COL6",
            *b"CAND", *b"CBRA", *b"TBLU", *b"TGRN", *b"TRED", *b"SMBT", *b"SMGT", *b"SMRT",
            *b"PLAY", *b"POL1", *b"POL2", *b"POL3", *b"POL4", *b"POL5", *b"POL6",
            *b"CEYE", *b"FSKU", *b"TRE1", *b"TRE2", *b"SMIT", *b"FCAN",
            *b"HDB1", *b"HDB2", *b"HDB3", *b"POB1",
            *b"MISL", *b"PLSS", *b"BFS1", *b"BAL1", *b"BAL2", *b"BAL7", *b"MANF",
            *b"PUFF", *b"BLUD", *b"TFOG",
        ];
        // Pack rotation 0 and 1 (front-facing billboard) + a few frames for each prefix.
        let mut packed_patch_idx: HashMap<usize, AtlasRegion> = HashMap::new();
        for &prefix in sprite_prefixes {
            for frame in b'A'..=b'N' {
                for rot in [0u8, 1u8] {
                    let Some((p_idx, mirrored)) = assets.sprites.get(prefix, frame, rot) else {
                        continue;
                    };
                    let region = if let Some(&existing) = packed_patch_idx.get(&p_idx) {
                        existing
                    } else {
                        let patch = &assets.sprites.patches[p_idx];
                        let rgba = patch.to_rgba(&assets.playpal, 0);
                        let Some(mut reg) = world.insert(patch.width as u32, patch.height as u32, &rgba, true) else {
                            continue;
                        };
                        reg.left_offset = patch.left_offset;
                        reg.top_offset = patch.top_offset;
                        packed_patch_idx.insert(p_idx, reg);
                        reg
                    };
                    sprites.insert((prefix, frame, rot), (region, mirrored));
                }
            }
        }

        // HUD atlas (STBAR, numbers, face, keys, bitmap font, weapons, white pixel).
        let hud_size = 2048.min(max_dim).max(1024);
        let mut hud = ShelfPacker::new(hud_size);
        let white_region = hud.insert(4, 4, &[255u8; 4 * 4 * 4], false).unwrap();

        let mut hud_patches = HashMap::new();
        for (name, patch) in &assets.hud_patches {
            if name.starts_with("RSKY") || name.starts_with("SKY") || name == "INTERPIC" {
                continue;
            }
            let mut rgba = patch.to_rgba(&assets.playpal, 0);
            // Freedoom's STCFN* font patches are pre-colored red; convert to bright grayscale
            // so vertex color tinting in hud_overlay.wgsl produces crisp green/cyan/yellow/white text.
            if name.starts_with("STCFN") {
                for px in rgba.chunks_exact_mut(4) {
                    if px[3] > 0 {
                        let peak = px[0].max(px[1]).max(px[2]);
                        let lum = ((peak as f32 * 1.15).min(255.0)) as u8;
                        px[0] = lum;
                        px[1] = lum;
                        px[2] = lum;
                    }
                }
            }
            if let Some(mut reg) = hud.insert(patch.width as u32, patch.height as u32, &rgba, true) {
                reg.left_offset = patch.left_offset;
                reg.top_offset = patch.top_offset;
                hud_patches.insert(name.clone(), reg);
            }
        }

        let mut weapons = HashMap::new();
        let weapon_prefixes: &[[u8; 4]] = &[
            *b"PUNG", *b"SAWG", *b"PISG", *b"SHTG", *b"SHT2", *b"CHGG", *b"MISG", *b"PLSG", *b"BFGG",
        ];
        for &prefix in weapon_prefixes {
            for frame in b'A'..=b'D' {
                if let Some((patch, _)) = assets.sprites.get_patch(prefix, frame, 0) {
                    let rgba = patch.to_rgba(&assets.playpal, 0);
                    if let Some(mut reg) = hud.insert(patch.width as u32, patch.height as u32, &rgba, true) {
                        reg.left_offset = patch.left_offset;
                        reg.top_offset = patch.top_offset;
                        weapons.insert((prefix, frame), reg);
                    }
                }
            }
        }

        // Sky texture.
        let (sky_width, sky_height, sky_rgba) = build_sky_texture(map.sky_patch_name(), assets, &assets.playpal);

        Self {
            world_size: atlas_size,
            world_rgba: world.pixels,
            walls,
            flats,
            sprites,
            fallback_region,
            hud_size,
            hud_rgba: hud.pixels,
            hud_patches,
            weapons,
            white_region,
            sky_width,
            sky_height,
            sky_rgba,
        }
    }
}

fn build_sky_texture(name: &str, assets: &AssetBank, pal: &PlayPal) -> (u32, u32, Vec<u8>) {
    if let Some(p) = assets.get_hud_patch(name) {
        return (p.width as u32, p.height as u32, p.to_rgba(pal, 0));
    }
    if let Some(t) = assets.get_texture("SKY1") {
        return (t.width as u32, t.height as u32, t.to_rgba(pal, 0));
    }
    // Procedural fallback sky gradient (never solid black).
    let w = 256u32;
    let h = 128u32;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let t = y as f32 / h as f32;
        let r = (36.0 + t * 92.0) as u8;
        let g = (48.0 + t * 62.0) as u8;
        let b = (84.0 + t * 38.0) as u8;
        for _ in 0..w {
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    (w, h, rgba)
}

#[allow(dead_code)]
fn _unused_patch_ref(_p: &Patch) {}
