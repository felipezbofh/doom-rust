//! Headless 8-bit `PLAYPAL`-indexed software Doom rasterizer for **Mode A (Purist GPU-Palette Pipeline)**.
//! Outputs a flat `width * height` buffer of palette indices; the GPU performs `PLAYPAL` lookup,
//! tinting, aspect-ratio scaling, and optional CRT/bilinear post-processing.

use wad_loader::{linedef_flags, AssetBank, ColorMap, MapData, NF_SUBSECTOR, NO_SIDEDEF};

use crate::bsp::point_on_side;
use crate::world::SimSnapshot;

pub const STBAR_HEIGHT: u32 = 32;

pub struct SoftRenderer {
    pub width: u32,
    pub height: u32,
    pub indices: Vec<u8>,
    zbuffer: Vec<f32>,
    pixel_z: Vec<f32>,
    upper_clip: Vec<i32>,
    lower_clip: Vec<i32>,
}

impl SoftRenderer {
    pub fn new(width: u32, height: u32) -> Self {
        let size = (width * height) as usize;
        Self {
            width,
            height,
            indices: vec![0; size],
            zbuffer: vec![f32::MAX; width as usize],
            pixel_z: vec![f32::MAX; size],
            upper_clip: vec![0; width as usize],
            lower_clip: vec![0; width as usize],
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        let size = (width * height) as usize;
        self.indices.resize(size, 0);
        self.zbuffer.resize(width as usize, f32::MAX);
        self.pixel_z.resize(size, f32::MAX);
        self.upper_clip.resize(width as usize, 0);
        self.lower_clip.resize(width as usize, 0);
    }

    /// Render the full scene + weapon + authentic WAD `STBAR` status bar into `self.indices`.
    pub fn render(
        &mut self,
        map: &MapData,
        assets: &AssetBank,
        colormap: &ColorMap,
        snap: &SimSnapshot,
        alpha: f32,
    ) -> &[u8] {
        let w = self.width as usize;
        let h = self.height as usize;
        let bar_h = ((STBAR_HEIGHT as f32 * self.height as f32) / 200.0).round() as usize;
        let view_h = h.saturating_sub(bar_h).max(1);
        let half_h = view_h as f32 * 0.5;
        let focal = (w as f32 * 0.5) / (45.0f32.to_radians().tan());

        self.indices.fill(0);
        self.zbuffer.fill(f32::MAX);
        self.pixel_z.fill(f32::MAX);
        for x in 0..w {
            self.upper_clip[x] = 0;
            self.lower_clip[x] = view_h as i32 - 1;
        }

        let (cam_x, cam_y, cam_z_base, cam_ang, cam_pitch) = snap.interpolated_pose(alpha);
        let bob = snap.bob_phase.sin() * snap.bob_amount * 0.65;
        let cam_z = cam_z_base + snap.view_height + bob;
        let pitch_shift = cam_pitch * (view_h as f32 / 90.0);
        let horizon = half_h + pitch_shift;

        let cos_a = cam_ang.cos_f32();
        let sin_a = cam_ang.sin_f32();
        let right_x = sin_a;
        let right_y = -cos_a;

        let sky_patch = assets.get_hud_patch(&snap.sky_patch);
        let cam_yaw_deg = cam_ang.to_degrees() as f32;

        // Pre-fill view with sky ceiling gradient & dark floor base so zero void pixels ever show.
        for y in 0..view_h {
            let row = y * w;
            if (y as f32) < horizon {
                if let Some(sky) = sky_patch {
                    let sy = ((y as f32 / view_h as f32) * sky.height as f32) as usize % sky.height as usize;
                    for x in 0..w {
                        let ang_off = (x as f32 / w as f32) * 90.0 - 45.0;
                        let sx = (((cam_yaw_deg - ang_off).rem_euclid(360.0) / 360.0) * 1024.0) as usize
                            % sky.width as usize;
                        self.indices[row + x] = sky.pixels[sy * sky.width as usize + sx].unwrap_or(0);
                    }
                }
            }
        }

        // Real front-to-back Doom BSP traversal over `map.nodes` rendering subsector `segs`
        // in exact occlusion order with per-column upper_clip/lower_clip and zbuffer.
        let mut seg_order: Vec<usize> = Vec::with_capacity(map.segs.len());
        collect_bsp_segs(map, cam_x, cam_y, &mut seg_order);

        let near = 2.0f32;
        for seg_idx in seg_order {
            let seg = &map.segs[seg_idx];
            let ld = &map.linedefs[seg.linedef as usize];
            if ld.front_sidedef == NO_SIDEDEF {
                continue;
            }
            let v1 = &map.vertices[seg.v1 as usize];
            let v2 = &map.vertices[seg.v2 as usize];

            // Transform seg endpoints to camera space (cx = right, cy = forward).
            let dx1 = v1.x as f32 - cam_x;
            let dy1 = v1.y as f32 - cam_y;
            let dx2 = v2.x as f32 - cam_x;
            let dy2 = v2.y as f32 - cam_y;

            let mut cy1 = dx1 * cos_a + dy1 * sin_a;
            let mut cx1 = dx1 * right_x + dy1 * right_y;
            let mut cy2 = dx2 * cos_a + dy2 * sin_a;
            let mut cx2 = dx2 * right_x + dy2 * right_y;

            if cy1 < near && cy2 < near {
                continue;
            }

            let seg_len = ((v2.x as f32 - v1.x as f32).powi(2) + (v2.y as f32 - v1.y as f32).powi(2)).sqrt();
            let mut u1 = seg.offset as f32;
            let mut u2 = seg.offset as f32 + seg_len;

            if cy1 < near {
                let t = (near - cy1) / (cy2 - cy1);
                cx1 += t * (cx2 - cx1);
                u1 += t * (u2 - u1);
                cy1 = near;
            } else if cy2 < near {
                let t = (near - cy2) / (cy1 - cy2);
                cx2 += t * (cx1 - cx2);
                u2 += t * (u1 - u2);
                cy2 = near;
            }

            let sx1 = w as f32 * 0.5 + (cx1 / cy1) * focal;
            let sx2 = w as f32 * 0.5 + (cx2 / cy2) * focal;
            // In Doom's screen space (left->right), front-facing segs run left-to-right (sx1 < sx2).
            if sx2 <= sx1 || sx2 < 0.0 || sx1 >= w as f32 {
                continue;
            }

            let is_two_sided = (ld.flags & linedef_flags::TWO_SIDED) != 0 && ld.back_sidedef != NO_SIDEDEF;
            let (sd_idx, back_sd_idx) = if seg.direction == 0 {
                (ld.front_sidedef, if is_two_sided { Some(ld.back_sidedef) } else { None })
            } else if is_two_sided {
                (ld.back_sidedef, Some(ld.front_sidedef))
            } else {
                continue;
            };
            if sd_idx == NO_SIDEDEF {
                continue;
            }
            let sd = &map.sidedefs[sd_idx as usize];
            let sec_a = sd.sector as usize;
            let sec_b_opt = back_sd_idx.and_then(|bi| {
                if bi == NO_SIDEDEF {
                    None
                } else {
                    Some(map.sidedefs[bi as usize].sector as usize)
                }
            });

            let sx_l = sx1;
            let sx_r = sx2;
            let f_floor = snap.sector_floors[sec_a];
            let f_ceil = snap.sector_ceilings[sec_a];
            let light = snap.sector_lights[sec_a];

            let start_x = sx_l.max(0.0).floor() as usize;
            let end_x = sx_r.min((w - 1) as f32).ceil() as usize;
            let inv_z1 = 1.0 / cy1;
            let inv_z2 = 1.0 / cy2;
            let u_over_z1 = u1 * inv_z1;
            let u_over_z2 = u2 * inv_z2;

            let f_tex = assets.get_flat(&map.sectors[sec_a].floor_tex);
            let c_tex = assets.get_flat(&map.sectors[sec_a].ceiling_tex);
            let is_sky_ceil = map.sectors[sec_a].ceiling_tex == "F_SKY1";

            let draw_span_tex = |indices: &mut [u8],
                                 pixel_z: &mut [f32],
                                 x: usize,
                                 y0: i32,
                                 y1: i32,
                                 plane_z: f32,
                                 flat: Option<&wad_loader::FlatImage>,
                                 is_sky: bool| {
                if y1 < y0 {
                    return;
                }
                let ray_right = (x as f32 - w as f32 * 0.5) / focal;
                let rdx = cos_a + right_x * ray_right;
                let rdy = sin_a + right_y * ray_right;
                for y in y0.max(0)..=y1.min(view_h as i32 - 1) {
                    if is_sky {
                        continue;
                    }
                    let dy = (y as f32 + 0.5) - horizon;
                    if dy.abs() < 0.25 {
                        continue;
                    }
                    let dist = ((cam_z - plane_z) * focal) / dy;
                    if dist <= 0.0 || dist > 2600.0 {
                        continue;
                    }
                    let wx = cam_x + rdx * dist;
                    let wy = cam_y + rdy * dist;
                    let raw = if let Some(fl) = flat {
                        let tx = (wx as i32).rem_euclid(64) as usize;
                        let ty = (wy as i32).rem_euclid(64) as usize;
                        fl.pixels[ty * 64 + tx]
                    } else {
                        100
                    };
                    let shade = shade_level(light, dist);
                    let idx = y as usize * w + x;
                    indices[idx] = colormap.remap(shade, raw);
                    pixel_z[idx] = dist;
                }
            };

            let mid_tex = assets.get_texture(&sd.middle_tex);
            let up_tex = assets.get_texture(&sd.upper_tex);
            let lo_tex = assets.get_texture(&sd.lower_tex);

            for x in start_x..=end_x {
                let top = self.upper_clip[x];
                let bot = self.lower_clip[x];
                if top > bot {
                    continue;
                }
                let frac = ((x as f32 - sx_l) / (sx_r - sx_l).max(1e-4)).clamp(0.0, 1.0);
                let inv_z = inv_z1 + (inv_z2 - inv_z1) * frac;
                let depth = 1.0 / inv_z.max(1e-5);
                let u_world = (u_over_z1 + (u_over_z2 - u_over_z1) * frac) * depth + sd.x_offset as f32;
                let shade = shade_level(light, depth);

                let y_ceil_f = horizon - ((f_ceil - cam_z) * focal * inv_z);
                let y_floor_f = horizon - ((f_floor - cam_z) * focal * inv_z);
                let y_ceil = y_ceil_f.round() as i32;
                let y_floor = y_floor_f.round() as i32;

                // Draw sector ceiling & floor spans outside wall range.
                if y_ceil - 1 >= top {
                    draw_span_tex(&mut self.indices, &mut self.pixel_z, x, top, (y_ceil - 1).min(bot), f_ceil, c_tex, is_sky_ceil);
                }
                if y_floor + 1 <= bot {
                    draw_span_tex(&mut self.indices, &mut self.pixel_z, x, (y_floor + 1).max(top), bot, f_floor, f_tex, false);
                }

                if let Some(sec_b) = sec_b_opt {
                    let b_floor = snap.sector_floors[sec_b];
                    let b_ceil = snap.sector_ceilings[sec_b];
                    let b_is_sky = map.sectors[sec_b].ceiling_tex == "F_SKY1";

                    let mut new_top = top.max(y_ceil);
                    let mut new_bot = bot.min(y_floor);

                    // Upper wall.
                    if b_ceil < f_ceil && !(is_sky_ceil && b_is_sky) {
                        let yb_ceil = (horizon - ((b_ceil - cam_z) * focal * inv_z)).round() as i32;
                        let wy0 = y_ceil.max(top);
                        let wy1 = yb_ceil.min(bot);
                        if wy1 >= wy0 {
                            draw_wall_col(
                                &mut self.indices,
                                &mut self.pixel_z,
                                w,
                                x,
                                wy0,
                                wy1,
                                y_ceil_f,
                                depth,
                                focal * inv_z,
                                u_world,
                                sd.y_offset as f32,
                                up_tex,
                                colormap,
                                shade,
                                false,
                            );
                        }
                        new_top = new_top.max(yb_ceil + 1);
                    }

                    // Lower wall.
                    if b_floor > f_floor {
                        let yb_floor = (horizon - ((b_floor - cam_z) * focal * inv_z)).round() as i32;
                        let wy0 = yb_floor.max(top);
                        let wy1 = y_floor.min(bot);
                        if wy1 >= wy0 {
                            draw_wall_col(
                                &mut self.indices,
                                &mut self.pixel_z,
                                w,
                                x,
                                wy0,
                                wy1,
                                yb_floor as f32,
                                depth,
                                focal * inv_z,
                                u_world,
                                sd.y_offset as f32,
                                lo_tex,
                                colormap,
                                shade,
                                false,
                            );
                        }
                        new_bot = new_bot.min(yb_floor - 1);
                    }

                    self.upper_clip[x] = new_top.min(bot + 1);
                    self.lower_clip[x] = new_bot.max(top - 1);
                    if self.upper_clip[x] > self.lower_clip[x] {
                        self.zbuffer[x] = depth;
                    }
                } else {
                    // Solid 1-sided wall.
                    let wy0 = y_ceil.max(top);
                    let wy1 = y_floor.min(bot);
                    if wy1 >= wy0 {
                        draw_wall_col(
                            &mut self.indices,
                            &mut self.pixel_z,
                            w,
                            x,
                            wy0,
                            wy1,
                            y_ceil_f,
                            depth,
                            focal * inv_z,
                            u_world,
                            sd.y_offset as f32,
                            mid_tex,
                            colormap,
                            shade,
                            false,
                        );
                    }
                    self.zbuffer[x] = depth;
                    self.upper_clip[x] = view_h as i32;
                    self.lower_clip[x] = -1;
                }
            }
        }

        // Draw sprites back-to-front clipped by column zbuffer.
        let mut sorted_sprites: Vec<(f32, usize)> = snap
            .sprites
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let dx = s.x - cam_x;
                let dy = s.y - cam_y;
                let depth = dx * cos_a + dy * sin_a;
                if depth > 8.0 && depth < 2400.0 {
                    Some((depth, i))
                } else {
                    None
                }
            })
            .collect();
        sorted_sprites.sort_by(|a, b| b.0.total_cmp(&a.0));

        for (depth, s_idx) in sorted_sprites {
            let s = &snap.sprites[s_idx];
            let Some((patch, mirrored)) = assets.sprites.get_patch(s.sprite, s.frame, 1) else {
                continue;
            };
            let dx = s.x - cam_x;
            let dy = s.y - cam_y;
            let side = dx * right_x + dy * right_y;
            let sx = w as f32 * 0.5 + (side / depth) * focal;
            let scale = focal / depth;
            let draw_w = patch.width as f32 * scale;
            let draw_h = patch.height as f32 * scale;
            let x0 = (sx - patch.left_offset as f32 * scale).round() as i32;
            let y1 = (horizon - ((s.z - cam_z) * scale)).round() as i32;
            let y0 = y1 - draw_h.round() as i32;
            let shade = if s.fullbright {
                0
            } else {
                shade_level(s.light, depth)
            };

            let px0 = x0.max(0) as usize;
            let px1 = (x0 + draw_w.round() as i32).min(w as i32 - 1);
            if px1 < px0 as i32 {
                continue;
            }
            for x in px0..=px1 as usize {
                if depth > self.zbuffer[x] {
                    continue;
                }
                let u_f = (x as f32 - x0 as f32) / draw_w.max(1.0);
                let tx = (if mirrored { 1.0 - u_f } else { u_f } * patch.width as f32) as usize;
                if tx >= patch.width as usize {
                    continue;
                }
                let py0 = y0.max(0) as usize;
                let py1 = y1.min(view_h as i32 - 1);
                for y in py0..=py1.max(0) as usize {
                    let v_f = (y as f32 - y0 as f32) / draw_h.max(1.0);
                    let ty = (v_f * patch.height as f32) as usize;
                    if ty >= patch.height as usize {
                        continue;
                    }
                    if let Some(c) = patch.pixels[ty * patch.width as usize + tx] {
                        let pi = y * w + x;
                        if depth <= self.pixel_z[pi] {
                            self.indices[pi] = colormap.remap(shade, c);
                        }
                    }
                }
            }
        }

        // Draw weapon psprite on bottom-center of viewport.
        let spec = snap.weapon.spec();
        if let Some((wp, _)) = assets.sprites.get_patch(spec.sprite, snap.weapon_fire_frame, 0) {
            let scale_x = w as f32 / 320.0;
            let scale_y = h as f32 / 200.0;
            let bob_x = (snap.bob_phase * 0.5).cos() * snap.bob_amount * 1.1;
            let bob_y = (snap.bob_phase.sin().abs()) * snap.bob_amount * 0.7 + snap.weapon_offset_y;
            let ox = ((-wp.left_offset as f32 + bob_x) * scale_x).round() as i32;
            let oy = ((-wp.top_offset as f32 + bob_y) * scale_y).round() as i32;
            blit_patch_scaled(&mut self.indices, w, view_h, wp, ox, oy, scale_x, scale_y);
        }

        // Draw authentic WAD STBAR status bar.
        let bar_y = view_h;
        let sx = w as f32 / 320.0;
        let sy = h as f32 / 200.0;
        if let Some(stbar) = assets.get_hud_patch("STBAR") {
            blit_patch_scaled(&mut self.indices, w, h, stbar, 0, bar_y as i32, sx, sy);
        }
        draw_stbar_number(&mut self.indices, w, h, assets, snap.active_ammo.max(0), 44, 171, sx, sy, false);
        draw_stbar_number(&mut self.indices, w, h, assets, snap.health, 90, 171, sx, sy, true);
        draw_stbar_number(&mut self.indices, w, h, assets, snap.armor, 221, 171, sx, sy, true);
        if let Some(face) = assets.get_hud_patch(&snap.face_lump) {
            blit_patch_scaled(
                &mut self.indices,
                w,
                h,
                face,
                (143.0 * sx).round() as i32,
                (168.0 * sy).round() as i32,
                sx,
                sy,
            );
        }

        &self.indices
    }
}

fn collect_bsp_segs(map: &MapData, cam_x: f32, cam_y: f32, out: &mut Vec<usize>) {
    if map.subsectors.is_empty() {
        return;
    }
    if map.nodes.is_empty() {
        let ss = &map.subsectors[0];
        for i in 0..ss.num_segs {
            let si = ss.first_seg as usize + i as usize;
            if si < map.segs.len() {
                out.push(si);
            }
        }
        return;
    }
    // Iterative front-to-back traversal to prevent stack overflows on deep maps.
    let mut stack: Vec<u16> = Vec::with_capacity(64);
    stack.push((map.nodes.len() - 1) as u16);
    while let Some(node_id) = stack.pop() {
        if (node_id & NF_SUBSECTOR) != 0 {
            let ss_idx = (node_id & !NF_SUBSECTOR) as usize;
            if let Some(ss) = map.subsectors.get(ss_idx) {
                for i in 0..ss.num_segs {
                    let si = ss.first_seg as usize + i as usize;
                    if si < map.segs.len() {
                        out.push(si);
                    }
                }
            }
            continue;
        }
        let Some(node) = map.nodes.get(node_id as usize) else {
            continue;
        };
        let side = point_on_side(
            cam_x,
            cam_y,
            node.x as f32,
            node.y as f32,
            node.dx as f32,
            node.dy as f32,
        );
        // Push back child first so front child is popped & rendered first.
        stack.push(node.children[1 - side]);
        stack.push(node.children[side]);
    }
}

#[inline]
fn shade_level(light: i16, depth: f32) -> usize {
    let base = (255 - light.clamp(0, 255)) as f32 / 8.0;
    let dist_add = (depth / 96.0).min(18.0);
    (base + dist_add).clamp(0.0, 31.0) as usize
}

#[allow(clippy::too_many_arguments)]
fn draw_wall_col(
    indices: &mut [u8],
    pixel_z: &mut [f32],
    fb_w: usize,
    x: usize,
    wy0: i32,
    wy1: i32,
    y_top_f: f32,
    depth: f32,
    scale_px_per_unit: f32,
    u_world: f32,
    y_off: f32,
    tex: Option<&wad_loader::TextureImage>,
    colormap: &ColorMap,
    shade: usize,
    _transparent: bool,
) {
    let Some(t) = tex else {
        for y in wy0..=wy1 {
            let pi = y as usize * fb_w + x;
            indices[pi] = colormap.remap(shade, 96);
            pixel_z[pi] = depth;
        }
        return;
    };
    let tw = t.width as i32;
    let th = t.height as i32;
    let tx = (u_world.floor() as i32).rem_euclid(tw) as usize;
    let inv_scale = 1.0 / scale_px_per_unit.max(1e-4);
    for y in wy0..=wy1 {
        let v_world = (y as f32 - y_top_f) * inv_scale + y_off;
        let ty = (v_world.floor() as i32).rem_euclid(th) as usize;
        if let Some(c) = t.pixels[ty * t.width as usize + tx] {
            let pi = y as usize * fb_w + x;
            indices[pi] = colormap.remap(shade, c);
            pixel_z[pi] = depth;
        }
    }
}

fn blit_patch_scaled(
    indices: &mut [u8],
    fb_w: usize,
    fb_h: usize,
    patch: &wad_loader::Patch,
    dst_x: i32,
    dst_y: i32,
    scale_x: f32,
    scale_y: f32,
) {
    let dw = (patch.width as f32 * scale_x).round() as i32;
    let dh = (patch.height as f32 * scale_y).round() as i32;
    let x0 = dst_x.max(0);
    let y0 = dst_y.max(0);
    let x1 = (dst_x + dw).min(fb_w as i32);
    let y1 = (dst_y + dh).min(fb_h as i32);
    for y in y0..y1 {
        let sy = (((y - dst_y) as f32 / scale_y) as usize).min(patch.height as usize - 1);
        for x in x0..x1 {
            let sx = (((x - dst_x) as f32 / scale_x) as usize).min(patch.width as usize - 1);
            if let Some(c) = patch.pixels[sy * patch.width as usize + sx] {
                indices[y as usize * fb_w + x as usize] = c;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_stbar_number(
    indices: &mut [u8],
    fb_w: usize,
    fb_h: usize,
    assets: &AssetBank,
    value: i32,
    right_x: i32,
    y: i32,
    sx: f32,
    sy: f32,
    percent: bool,
) {
    let mut cursor = right_x;
    if percent {
        if let Some(p) = assets.get_hud_patch("STTPRCNT") {
            blit_patch_scaled(
                indices,
                fb_w,
                fb_h,
                p,
                (cursor as f32 * sx).round() as i32,
                (y as f32 * sy).round() as i32,
                sx,
                sy,
            );
        }
    }
    let s = value.clamp(0, 999).to_string();
    for ch in s.chars().rev() {
        let name = format!("STTNUM{ch}");
        if let Some(p) = assets.get_hud_patch(&name) {
            cursor -= p.width as i32;
            blit_patch_scaled(
                indices,
                fb_w,
                fb_h,
                p,
                (cursor as f32 * sx).round() as i32,
                (y as f32 * sy).round() as i32,
                sx,
                sy,
            );
        }
    }
}
