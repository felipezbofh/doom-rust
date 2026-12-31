//! Core headless 35 Hz deterministic Doom simulation (`DoomSim`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use wad_loader::{linedef_flags, MapData, NO_SIDEDEF};

use crate::bsp::{has_line_of_sight, intersect_segments, point_to_segment_dist_sq, sector_at};
use crate::defs::{lookup_thing, AmmoKind, ProjectileKind, ThingClass, WeaponKind};
use crate::fixed::Bam;
use crate::input::{buttons, TicCmd};
use crate::rng::DoomRng;
use crate::save::{SaveEnvelope, SaveError, SAVE_MAGIC, SAVE_VERSION};

pub const TIC_RATE: f64 = 35.0;
pub const TIC_DT: f64 = 1.0 / TIC_RATE;
pub const PLAYER_RADIUS: f32 = 16.0;
pub const PLAYER_HEIGHT: f32 = 56.0;
pub const PLAYER_VIEW_HEIGHT: f32 = 41.0;
pub const MAX_STEP_HEIGHT: f32 = 24.0;
pub const GRAVITY: f32 = 1.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AudioEvent {
    pub sfx_name: String,
    pub world_x: f32,
    pub world_y: f32,
    pub volume: f32,
    pub is_music: bool,
    pub subtitle: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mobj {
    pub id: u32,
    pub ed_num: u16,
    pub class: ThingClass,
    pub sprite: [u8; 4],
    pub frame: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub prev_x: f32,
    pub prev_y: f32,
    pub prev_z: f32,
    pub vx: f32,
    pub vy: f32,
    pub vz: f32,
    pub angle: Bam,
    pub radius: f32,
    pub height: f32,
    pub hp: i32,
    pub max_hp: i32,
    pub speed: f32,
    pub solid: bool,
    pub fullbright: bool,
    pub melee_only: bool,
    pub active: bool,
    pub alive: bool,
    pub alert: bool,
    pub attack_cooldown: i32,
    pub pain_tics: i32,
    pub death_tics: i32,
    pub anim_tics: i32,
    pub projectile: Option<ProjectileKind>,
    pub from_player: bool,
    pub ttl: i32,
    pub sight_sfx: String,
    pub pain_sfx: String,
    pub death_sfx: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SectorActionKind {
    DoorOpenWaitClose,
    DoorOpenStay,
    LiftLowerWaitRaise,
    FloorLowerToLowest,
    Crusher,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SectorThinker {
    pub sector: usize,
    pub kind: SectorActionKind,
    pub direction: i8, // 1 = up, -1 = down, 0 = waiting
    pub target_height: f32,
    pub original_height: f32,
    pub speed: f32,
    pub wait_tics: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SectorState {
    pub floor: f32,
    pub ceiling: f32,
    pub base_light: i16,
    pub light: i16,
    pub special: u16,
    pub floor_tex: String,
    pub ceiling_tex: String,
    pub dirty: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlayerState {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub prev_x: f32,
    pub prev_y: f32,
    pub prev_z: f32,
    pub vx: f32,
    pub vy: f32,
    pub vz: f32,
    pub angle: Bam,
    pub prev_angle: Bam,
    pub pitch_deg: f32,
    pub prev_pitch_deg: f32,
    pub view_height: f32,
    pub bob_phase: f32,
    pub bob_amount: f32,
    pub health: i32,
    pub armor: i32,
    pub armor_type: u8,
    pub keys: [bool; 6], // blue card, yellow card, red card, blue skull, yellow skull, red skull
    pub owned_weapons: [bool; 9],
    pub weapon: WeaponKind,
    pub pending_weapon: Option<WeaponKind>,
    pub weapon_cooldown: i32,
    pub flash_tics: i32,
    pub weapon_offset_y: f32,
    pub ammo: [i32; 5], // None, Bullets, Shells, Rockets, Cells
    pub max_ammo: [i32; 5],
    pub damage_flash: f32,
    pub bonus_flash: f32,
    pub screen_shake: f32,
    pub radsuit_tics: i32,
    pub noclip: bool,
    pub god_mode: bool,
    pub invuln_tics: i32,
    pub face_timer: i32,
    pub face_dir: u8,
    pub dead: bool,
}

impl Default for PlayerState {
    fn default() -> Self {
        let mut owned = [false; 9];
        owned[WeaponKind::Fist as usize] = true;
        owned[WeaponKind::Pistol as usize] = true;
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            prev_x: 0.0,
            prev_y: 0.0,
            prev_z: 0.0,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            angle: Bam::ZERO,
            prev_angle: Bam::ZERO,
            pitch_deg: 0.0,
            prev_pitch_deg: 0.0,
            view_height: PLAYER_VIEW_HEIGHT,
            bob_phase: 0.0,
            bob_amount: 0.0,
            health: 100,
            armor: 0,
            armor_type: 0,
            keys: [false; 6],
            owned_weapons: owned,
            weapon: WeaponKind::Pistol,
            pending_weapon: None,
            weapon_cooldown: 0,
            flash_tics: 0,
            weapon_offset_y: 0.0,
            ammo: [0, 50, 0, 0, 0],
            max_ammo: [0, 200, 50, 50, 300],
            damage_flash: 0.0,
            bonus_flash: 0.0,
            screen_shake: 0.0,
            radsuit_tics: 0,
            noclip: false,
            god_mode: false,
            invuln_tics: 0,
            face_timer: 0,
            face_dir: 1,
            dead: false,
        }
    }
}

/// Snapshot of a single visible mobj passed to the renderer.
#[derive(Clone, Debug)]
pub struct SpriteSnapshot {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub angle: Bam,
    pub sprite: [u8; 4],
    pub frame: u8,
    pub radius: f32,
    pub height: f32,
    pub fullbright: bool,
    pub light: i16,
    pub is_effect: bool,
}

#[derive(Clone, Debug)]
pub struct SubtitleEntry {
    pub text: String,
    pub ttl_tics: i32,
}

/// Immutable snapshot of simulation state consumed by `gpu_renderer` and `soft_render`.
#[derive(Clone, Debug)]
pub struct SimSnapshot {
    pub map_name: String,
    pub tic: u64,
    pub player_x: f32,
    pub player_y: f32,
    pub player_z: f32,
    pub prev_player_x: f32,
    pub prev_player_y: f32,
    pub prev_player_z: f32,
    pub player_angle: Bam,
    pub prev_player_angle: Bam,
    pub player_pitch_deg: f32,
    pub prev_player_pitch_deg: f32,
    pub view_height: f32,
    pub bob_phase: f32,
    pub bob_amount: f32,
    pub health: i32,
    pub armor: i32,
    pub keys: [bool; 6],
    pub owned_weapons: [bool; 9],
    pub weapon: WeaponKind,
    pub weapon_flash: bool,
    pub weapon_fire_frame: u8,
    pub weapon_offset_y: f32,
    pub ammo: [i32; 5],
    pub max_ammo: [i32; 5],
    pub active_ammo: i32,
    pub damage_flash: f32,
    pub bonus_flash: f32,
    pub radsuit_active: bool,
    pub screen_shake: f32,
    pub face_lump: String,
    pub message: Option<String>,
    pub subtitles: Vec<String>,
    pub kills: u32,
    pub total_monsters: u32,
    pub items: u32,
    pub total_items: u32,
    pub secrets: u32,
    pub total_secrets: u32,
    pub sector_floors: Vec<f32>,
    pub sector_ceilings: Vec<f32>,
    pub sector_lights: Vec<i16>,
    pub dirty_sectors: Vec<usize>,
    pub sprites: Vec<SpriteSnapshot>,
    pub seen_linedefs: Vec<bool>,
    pub sky_patch: String,
    pub state_hash: u64,
    pub exit_requested: Option<bool>, // Some(true) = secret exit, Some(false) = normal exit
}

impl SimSnapshot {
    pub fn interpolated_pose(&self, alpha: f32) -> (f32, f32, f32, Bam, f32) {
        let a = alpha.clamp(0.0, 1.0);
        let x = self.prev_player_x + (self.player_x - self.prev_player_x) * a;
        let y = self.prev_player_y + (self.player_y - self.prev_player_y) * a;
        let z = self.prev_player_z + (self.player_z - self.prev_player_z) * a;
        let ang = self.prev_player_angle.lerp(self.player_angle, a);
        let pitch = self.prev_player_pitch_deg + (self.player_pitch_deg - self.prev_player_pitch_deg) * a;
        (x, y, z, ang, pitch)
    }

    pub fn playpal_index(&self) -> usize {
        if self.damage_flash > 0.05 {
            let idx = (self.damage_flash * 8.0).ceil() as usize;
            return idx.clamp(1, 8);
        }
        if self.bonus_flash > 0.05 {
            let idx = 9 + (self.bonus_flash * 4.0).floor() as usize;
            return idx.clamp(9, 12);
        }
        if self.radsuit_active {
            return 13;
        }
        0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SimSavePayload {
    pub tic: u64,
    pub skill: u8,
    pub rng: DoomRng,
    pub player: PlayerState,
    pub sectors: Vec<SectorState>,
    pub thinkers: Vec<SectorThinker>,
    pub mobjs: Vec<Mobj>,
    pub next_mobj_id: u32,
    pub kills: u32,
    pub items: u32,
    pub secrets: u32,
    pub seen_linedefs: Vec<bool>,
    pub secrets_found: Vec<bool>,
}

pub struct DoomSim {
    pub map: MapData,
    pub skill: u8,
    pub tic: u64,
    pub rng: DoomRng,
    pub player: PlayerState,
    pub sectors: Vec<SectorState>,
    pub thinkers: Vec<SectorThinker>,
    pub mobjs: Vec<Mobj>,
    pub teleport_dests: HashMap<u16, (f32, f32, Bam)>,
    pub next_mobj_id: u32,
    pub kills: u32,
    pub total_monsters: u32,
    pub items: u32,
    pub total_items: u32,
    pub secrets: u32,
    pub total_secrets: u32,
    pub seen_linedefs: Vec<bool>,
    pub secrets_found: Vec<bool>,
    pub message: Option<String>,
    pub message_tics: i32,
    pub subtitles: Vec<SubtitleEntry>,
    pub audio_events: Vec<AudioEvent>,
    pub prev_use_button: bool,
    pub prev_noclip_btn: bool,
    pub prev_god_btn: bool,
    pub exit_requested: Option<bool>,
    pub dirty_sectors: Vec<usize>,
    pub rumble_intensity: f32,
    pub head_bob_enabled: bool,
    pub freelook_enabled: bool,
}

impl DoomSim {
    pub fn new(map: MapData, skill: u8) -> Self {
        let mut sim = Self {
            sectors: Vec::with_capacity(map.sectors.len()),
            thinkers: Vec::new(),
            mobjs: Vec::new(),
            teleport_dests: HashMap::new(),
            next_mobj_id: 1,
            kills: 0,
            total_monsters: 0,
            items: 0,
            total_items: 0,
            secrets: 0,
            total_secrets: 0,
            seen_linedefs: vec![false; map.linedefs.len()],
            secrets_found: vec![false; map.sectors.len()],
            message: None,
            message_tics: 0,
            subtitles: Vec::new(),
            audio_events: Vec::new(),
            prev_use_button: false,
            prev_noclip_btn: false,
            prev_god_btn: false,
            exit_requested: None,
            dirty_sectors: Vec::new(),
            rumble_intensity: 0.0,
            head_bob_enabled: true,
            freelook_enabled: false,
            rng: DoomRng::new(),
            player: PlayerState::default(),
            skill: skill.clamp(1, 5),
            tic: 0,
            map,
        };
        sim.populate_level();
        sim
    }

    fn populate_level(&mut self) {
        self.sectors.clear();
        for s in &self.map.sectors {
            if s.special == 9 {
                self.total_secrets += 1;
            }
            self.sectors.push(SectorState {
                floor: s.floor_height as f32,
                ceiling: s.ceiling_height as f32,
                base_light: s.light_level,
                light: s.light_level,
                special: s.special,
                floor_tex: s.floor_tex.clone(),
                ceiling_tex: s.ceiling_tex.clone(),
                dirty: false,
            });
        }

        let skill_bit = match self.skill {
            1 | 2 => 0x0001,
            3 => 0x0002,
            _ => 0x0004,
        };

        let mut spawn_found = false;
        let things = self.map.things.clone();
        for th in things {
            let Some(def) = lookup_thing(th.thing_type) else {
                continue;
            };
            let x = th.x as f32;
            let y = th.y as f32;
            let z = self.floor_height_at(x, y);
            let angle = Bam::from_degrees(th.angle_deg as f64);

            match def.class {
                ThingClass::PlayerStart if th.thing_type == 1 => {
                    self.player.x = x;
                    self.player.y = y;
                    self.player.z = z;
                    self.player.prev_x = x;
                    self.player.prev_y = y;
                    self.player.prev_z = z;
                    self.player.angle = angle;
                    self.player.prev_angle = angle;
                    spawn_found = true;
                }
                ThingClass::TeleportDest => {
                    if let Some(sec_idx) = sector_at(&self.map, x, y) {
                        let tag = self.map.sectors[sec_idx].tag;
                        self.teleport_dests.insert(tag, (x, y, angle));
                    }
                }
                _ if !matches!(th.thing_type, 1..=4 | 11 | 14)
                    && !matches!(
                        def.class,
                        ThingClass::PlayerStart | ThingClass::DeathmatchStart | ThingClass::TeleportDest
                    ) => {
                    // Filter monsters/pickups by skill flag if flags are non-zero (ignore multiplayer-only 0x10).
                    if (th.flags & 0x0010) != 0 {
                        continue;
                    }
                    if def.class == ThingClass::Monster && (th.flags & 0x0007) != 0 && (th.flags & skill_bit) == 0 {
                        continue;
                    }
                    if def.class == ThingClass::Monster {
                        self.total_monsters += 1;
                    } else if def.class == ThingClass::Pickup {
                        self.total_items += 1;
                    }
                    let id = self.next_mobj_id;
                    self.next_mobj_id += 1;
                    self.mobjs.push(Mobj {
                        id,
                        ed_num: th.thing_type,
                        class: def.class,
                        sprite: def.sprite,
                        frame: def.frame,
                        x,
                        y,
                        z,
                        prev_x: x,
                        prev_y: y,
                        prev_z: z,
                        vx: 0.0,
                        vy: 0.0,
                        vz: 0.0,
                        angle,
                        radius: def.radius,
                        height: def.height,
                        hp: def.hp,
                        max_hp: def.hp,
                        speed: def.speed,
                        solid: def.solid,
                        fullbright: def.fullbright,
                        melee_only: def.melee_only,
                        active: true,
                        alive: true,
                        alert: false,
                        attack_cooldown: 0,
                        pain_tics: 0,
                        death_tics: 0,
                        anim_tics: (id as i32 * 3) % 16,
                        projectile: None,
                        from_player: false,
                        ttl: -1,
                        sight_sfx: def.sight_sfx.into(),
                        pain_sfx: def.pain_sfx.into(),
                        death_sfx: def.death_sfx.into(),
                        name: def.name.into(),
                    });
                }
                _ => {}
            }
        }

        if !spawn_found {
            if let Some(s) = self.map.sectors.first() {
                self.player.z = s.floor_height as f32;
                self.player.prev_z = self.player.z;
            }
        }

        // Queue map music lump.
        let music = self.map.music_lump_name();
        self.audio_events.push(AudioEvent {
            sfx_name: music,
            world_x: 0.0,
            world_y: 0.0,
            volume: 1.0,
            is_music: true,
            subtitle: None,
        });
        self.mark_visible_automap_lines();
    }

    pub fn floor_height_at(&self, x: f32, y: f32) -> f32 {
        sector_at(&self.map, x, y)
            .and_then(|i| self.sectors.get(i))
            .map(|s| s.floor)
            .unwrap_or(0.0)
    }

    pub fn ceiling_height_at(&self, x: f32, y: f32) -> f32 {
        sector_at(&self.map, x, y)
            .and_then(|i| self.sectors.get(i))
            .map(|s| s.ceiling)
            .unwrap_or(128.0)
    }

    pub fn drain_audio_events(&mut self) -> Vec<AudioEvent> {
        std::mem::take(&mut self.audio_events)
    }

    pub fn set_message(&mut self, msg: impl Into<String>) {
        self.message = Some(msg.into());
        self.message_tics = 120;
    }

    fn emit_sfx(&mut self, sfx_name: &str, x: f32, y: f32, volume: f32, subtitle: Option<&str>) {
        if sfx_name.is_empty() {
            return;
        }
        self.audio_events.push(AudioEvent {
            sfx_name: sfx_name.to_ascii_uppercase(),
            world_x: x,
            world_y: y,
            volume,
            is_music: false,
            subtitle: subtitle.map(str::to_string),
        });
        if let Some(st) = subtitle {
            self.subtitles.push(SubtitleEntry {
                text: st.to_string(),
                ttl_tics: 55,
            });
            if self.subtitles.len() > 4 {
                self.subtitles.remove(0);
            }
        }
    }

    /// Advance the deterministic simulation by exactly one 35 Hz tic.
    pub fn tick(&mut self, cmd: TicCmd) {
        self.tic += 1;
        self.dirty_sectors.clear();
        self.rumble_intensity *= 0.72;

        self.player.prev_x = self.player.x;
        self.player.prev_y = self.player.y;
        self.player.prev_z = self.player.z;
        self.player.prev_angle = self.player.angle;
        self.player.prev_pitch_deg = self.player.pitch_deg;

        for m in &mut self.mobjs {
            m.prev_x = m.x;
            m.prev_y = m.y;
            m.prev_z = m.z;
        }

        // Handle cheat toggles (edge-triggered).
        let noclip_now = (cmd.buttons & buttons::BT_NOCLIP) != 0;
        if noclip_now && !self.prev_noclip_btn {
            self.player.noclip = !self.player.noclip;
            self.set_message(if self.player.noclip {
                "No Clipping Mode ON"
            } else {
                "No Clipping Mode OFF"
            });
        }
        self.prev_noclip_btn = noclip_now;

        let god_now = (cmd.buttons & buttons::BT_GODMODE) != 0;
        if god_now && !self.prev_god_btn {
            self.player.god_mode = !self.player.god_mode;
            self.set_message(if self.player.god_mode {
                "Degreelessness Mode ON"
            } else {
                "Degreelessness Mode OFF"
            });
        }
        self.prev_god_btn = god_now;

        if self.message_tics > 0 {
            self.message_tics -= 1;
            if self.message_tics == 0 {
                self.message = None;
            }
        }
        for s in &mut self.subtitles {
            s.ttl_tics -= 1;
        }
        self.subtitles.retain(|s| s.ttl_tics > 0);

        self.player.damage_flash = (self.player.damage_flash - 0.045).max(0.0);
        self.player.bonus_flash = (self.player.bonus_flash - 0.055).max(0.0);
        self.player.screen_shake = (self.player.screen_shake - 0.12).max(0.0);
        if self.player.radsuit_tics > 0 {
            self.player.radsuit_tics -= 1;
        }
        if self.player.invuln_tics > 0 {
            self.player.invuln_tics -= 1;
        }

        if !self.player.dead {
            self.update_player(&cmd);
            self.update_weapons(&cmd);
            self.check_pickups();
            self.check_sector_specials();
        } else {
            self.player.view_height = (self.player.view_height - 1.5).max(8.0);
        }

        self.update_thinkers();
        self.update_sector_lights();
        self.update_mobjs();
        self.mark_visible_automap_lines();
    }

    fn update_player(&mut self, cmd: &TicCmd) {
        // Turn and optional freelook pitch.
        self.player.angle = self.player.angle.add_signed((cmd.angle_turn as i32) << 16);
        if self.freelook_enabled && cmd.pitch_delta != 0 {
            self.player.pitch_deg =
                (self.player.pitch_deg + cmd.pitch_delta as f32 * 0.1).clamp(-45.0, 45.0);
        } else if !self.freelook_enabled {
            self.player.pitch_deg *= 0.8;
        }

        let speed_scale = if cmd.run() { 0.40 } else { 0.25 };
        let fwd = cmd.forward_move.clamp(-50, 50) as f32 * speed_scale * 0.28;
        let side = cmd.side_move.clamp(-50, 50) as f32 * speed_scale * 0.28;

        let cos_a = self.player.angle.cos_f32();
        let sin_a = self.player.angle.sin_f32();
        let ax = cos_a * fwd + sin_a * side;
        let ay = sin_a * fwd - cos_a * side;

        self.player.vx += ax;
        self.player.vy += ay;

        // Doom-style friction (0.90625 per tic when on floor).
        self.player.vx *= 0.86;
        self.player.vy *= 0.86;
        if self.player.vx.abs() < 0.02 {
            self.player.vx = 0.0;
        }
        if self.player.vy.abs() < 0.02 {
            self.player.vy = 0.0;
        }

        let old_x = self.player.x;
        let old_y = self.player.y;
        let target_x = old_x + self.player.vx;
        let target_y = old_y + self.player.vy;

        if self.player.noclip {
            self.player.x = target_x;
            self.player.y = target_y;
            self.player.z = self.floor_height_at(target_x, target_y);
        } else {
            // Try full move, then slide along X or Y axis independently for crisp wall sliding.
            if self.can_occupy(target_x, target_y, self.player.z, PLAYER_RADIUS, PLAYER_HEIGHT) {
                self.player.x = target_x;
                self.player.y = target_y;
            } else if self.can_occupy(target_x, old_y, self.player.z, PLAYER_RADIUS, PLAYER_HEIGHT) {
                self.player.x = target_x;
                self.player.vy = 0.0;
            } else if self.can_occupy(old_x, target_y, self.player.z, PLAYER_RADIUS, PLAYER_HEIGHT) {
                self.player.y = target_y;
                self.player.vx = 0.0;
            } else {
                self.player.vx = 0.0;
                self.player.vy = 0.0;
            }

            // Walk-trigger linedefs (W1/WR doors, teleporters, exits).
            self.check_walk_triggers(old_x, old_y, self.player.x, self.player.y);

            let floor_z = self.floor_height_at(self.player.x, self.player.y);
            if self.player.z <= floor_z + MAX_STEP_HEIGHT && self.player.vz <= 0.0 {
                self.player.z = floor_z;
                self.player.vz = 0.0;
            } else {
                self.player.vz -= GRAVITY;
                self.player.z += self.player.vz;
                if self.player.z < floor_z {
                    self.player.z = floor_z;
                    self.player.vz = 0.0;
                }
            }
        }

        // Bobbing calculation.
        let horiz_speed = (self.player.vx * self.player.vx + self.player.vy * self.player.vy).sqrt();
        if self.head_bob_enabled {
            self.player.bob_phase += 0.28;
            self.player.bob_amount = (horiz_speed * 0.65).min(6.0);
        } else {
            self.player.bob_amount = 0.0;
        }

        // USE key (edge-triggered).
        let use_now = cmd.use_pressed();
        if use_now && !self.prev_use_button {
            self.try_use();
        }
        self.prev_use_button = use_now;
    }

    fn can_occupy(&self, x: f32, y: f32, z: f32, radius: f32, height: f32) -> bool {
        let mut floor_z = self.floor_height_at(x, y);
        let mut ceil_z = self.ceiling_height_at(x, y);
        if ceil_z - floor_z < height {
            return false;
        }

        for ld in &self.map.linedefs {
            let v1 = &self.map.vertices[ld.v1 as usize];
            let v2 = &self.map.vertices[ld.v2 as usize];
            let d2 = point_to_segment_dist_sq(x, y, v1.x as f32, v1.y as f32, v2.x as f32, v2.y as f32);
            if d2 >= radius * radius {
                continue;
            }
            if (ld.flags & linedef_flags::TWO_SIDED) == 0
                || ld.back_sidedef == NO_SIDEDEF
                || (ld.flags & linedef_flags::BLOCKING) != 0
            {
                return false;
            }
            let f_sec = self.map.sidedefs[ld.front_sidedef as usize].sector as usize;
            let b_sec = self.map.sidedefs[ld.back_sidedef as usize].sector as usize;
            let hi_floor = self.sectors[f_sec].floor.max(self.sectors[b_sec].floor);
            let lo_ceil = self.sectors[f_sec].ceiling.min(self.sectors[b_sec].ceiling);
            floor_z = floor_z.max(hi_floor);
            ceil_z = ceil_z.min(lo_ceil);
            if hi_floor - z > MAX_STEP_HEIGHT {
                return false;
            }
            if ceil_z - hi_floor < height {
                return false;
            }
        }
        true
    }

    fn try_use(&mut self) {
        let reach = 64.0;
        let cos_a = self.player.angle.cos_f32();
        let sin_a = self.player.angle.sin_f32();
        let ax = self.player.x;
        let ay = self.player.y;
        let bx = ax + cos_a * reach;
        let by = ay + sin_a * reach;

        let mut best_ld: Option<(f32, usize)> = None;
        for (idx, ld) in self.map.linedefs.iter().enumerate() {
            if ld.special == 0 {
                continue;
            }
            let v1 = &self.map.vertices[ld.v1 as usize];
            let v2 = &self.map.vertices[ld.v2 as usize];
            if let Some((t, _)) = intersect_segments(
                ax, ay, bx, by, v1.x as f32, v1.y as f32, v2.x as f32, v2.y as f32,
            ) {
                if best_ld.map_or(true, |(bt, _)| t < bt) {
                    best_ld = Some((t, idx));
                }
            }
        }

        if let Some((_, ld_idx)) = best_ld {
            let special = self.map.linedefs[ld_idx].special;
            let tag = self.map.linedefs[ld_idx].tag;
            let back_sd = self.map.linedefs[ld_idx].back_sidedef;
            let back_sec = if back_sd != NO_SIDEDEF {
                Some(self.map.sidedefs[back_sd as usize].sector as usize)
            } else {
                None
            };
            self.activate_use_special(special, tag, back_sec);
        } else {
            self.emit_sfx("DSNOWAY", ax, ay, 0.55, None);
        }
    }

    fn activate_use_special(&mut self, special: u16, tag: u16, back_sector: Option<usize>) {
        match special {
            // Normal DR / D1 doors
            1 | 31 => {
                if let Some(sec) = back_sector {
                    self.start_door(sec, if special == 1 { SectorActionKind::DoorOpenWaitClose } else { SectorActionKind::DoorOpenStay }, 2.0);
                }
            }
            // Keyed doors (Blue=26/32, Yellow=27/34, Red=28/33)
            26 | 32 => {
                if self.player.keys[0] || self.player.keys[3] {
                    if let Some(sec) = back_sector {
                        self.start_door(sec, SectorActionKind::DoorOpenWaitClose, 2.0);
                    }
                } else {
                    self.set_message("You need a blue key to open this door");
                    self.emit_sfx("DSOOF", self.player.x, self.player.y, 0.7, None);
                }
            }
            27 | 34 => {
                if self.player.keys[1] || self.player.keys[4] {
                    if let Some(sec) = back_sector {
                        self.start_door(sec, SectorActionKind::DoorOpenWaitClose, 2.0);
                    }
                } else {
                    self.set_message("You need a yellow key to open this door");
                    self.emit_sfx("DSOOF", self.player.x, self.player.y, 0.7, None);
                }
            }
            28 | 33 => {
                if self.player.keys[2] || self.player.keys[5] {
                    if let Some(sec) = back_sector {
                        self.start_door(sec, SectorActionKind::DoorOpenWaitClose, 2.0);
                    }
                } else {
                    self.set_message("You need a red key to open this door");
                    self.emit_sfx("DSOOF", self.player.x, self.player.y, 0.7, None);
                }
            }
            // Fast doors
            117 | 118 => {
                if let Some(sec) = back_sector {
                    self.start_door(sec, if special == 117 { SectorActionKind::DoorOpenWaitClose } else { SectorActionKind::DoorOpenStay }, 6.0);
                }
            }
            // Switches opening tagged doors
            29 | 63 | 103 | 111 | 112 | 114 | 115 => {
                let speed = if special >= 111 { 6.0 } else { 2.0 };
                let kind = if matches!(special, 103 | 112 | 115) {
                    SectorActionKind::DoorOpenStay
                } else {
                    SectorActionKind::DoorOpenWaitClose
                };
                for sec in self.sectors_with_tag(tag) {
                    self.start_door(sec, kind, speed);
                }
                self.emit_sfx("DSSWTCHN", self.player.x, self.player.y, 0.8, Some("[Switch activated]"));
            }
            // Lifts / platforms
            62 | 88 | 120 | 123 => {
                for sec in self.sectors_with_tag(tag) {
                    self.start_lift(sec);
                }
                self.emit_sfx("DSSWTCHN", self.player.x, self.player.y, 0.8, None);
            }
            // Lower floor switches
            23 | 45 | 60 | 70 | 71 | 98 | 102 => {
                for sec in self.sectors_with_tag(tag) {
                    self.start_floor_lower(sec);
                }
                self.emit_sfx("DSSWTCHN", self.player.x, self.player.y, 0.8, None);
            }
            // Exits
            11 => {
                self.set_message("Level Complete!");
                self.emit_sfx("DSSWTCHX", self.player.x, self.player.y, 0.9, Some("[Exit switch]"));
                self.exit_requested = Some(false);
            }
            51 => {
                self.set_message("Secret Exit Found!");
                self.emit_sfx("DSSWTCHX", self.player.x, self.player.y, 0.9, Some("[Secret exit]"));
                self.exit_requested = Some(true);
            }
            _ => {
                // Fallback: if tagged to a door or sector, gently raise ceiling.
                if tag > 0 {
                    for sec in self.sectors_with_tag(tag) {
                        self.start_door(sec, SectorActionKind::DoorOpenWaitClose, 2.0);
                    }
                } else if let Some(sec) = back_sector {
                    self.start_door(sec, SectorActionKind::DoorOpenWaitClose, 2.0);
                }
            }
        }
    }

    fn check_walk_triggers(&mut self, ox: f32, oy: f32, nx: f32, ny: f32) {
        if (nx - ox).abs() < 1e-4 && (ny - oy).abs() < 1e-4 {
            return;
        }
        let mut triggered = Vec::new();
        for (i, ld) in self.map.linedefs.iter().enumerate() {
            if ld.special == 0 {
                continue;
            }
            let v1 = &self.map.vertices[ld.v1 as usize];
            let v2 = &self.map.vertices[ld.v2 as usize];
            if intersect_segments(
                ox, oy, nx, ny, v1.x as f32, v1.y as f32, v2.x as f32, v2.y as f32,
            )
            .is_some()
            {
                triggered.push((i, ld.special, ld.tag));
            }
        }

        for (_, special, tag) in triggered {
            match special {
                // Teleporters
                39 | 97 => {
                    if let Some(&(tx, ty, tang)) = self.teleport_dests.get(&tag) {
                        self.emit_sfx("DSTELEPT", self.player.x, self.player.y, 0.9, Some("[Teleport]"));
                        self.player.x = tx;
                        self.player.y = ty;
                        self.player.prev_x = tx;
                        self.player.prev_y = ty;
                        self.player.z = self.floor_height_at(tx, ty);
                        self.player.prev_z = self.player.z;
                        self.player.angle = tang;
                        self.player.prev_angle = tang;
                        self.player.vx = 0.0;
                        self.player.vy = 0.0;
                    }
                }
                // Walk-open doors
                2 | 4 | 86 | 90 | 105 | 108 => {
                    for sec in self.sectors_with_tag(tag) {
                        self.start_door(sec, SectorActionKind::DoorOpenWaitClose, 2.5);
                    }
                }
                // Walk-exit
                52 => self.exit_requested = Some(false),
                124 => self.exit_requested = Some(true),
                // Walk-trigger lift
                10 | 88 => {
                    for sec in self.sectors_with_tag(tag) {
                        self.start_lift(sec);
                    }
                }
                _ => {}
            }
        }
    }

    fn sectors_with_tag(&self, tag: u16) -> Vec<usize> {
        if tag == 0 {
            return Vec::new();
        }
        self.map
            .sectors
            .iter()
            .enumerate()
            .filter_map(|(i, s)| if s.tag == tag { Some(i) } else { None })
            .collect()
    }

    fn lowest_neighbor_ceiling(&self, sec_idx: usize) -> f32 {
        let mut lowest = self.sectors[sec_idx].ceiling.max(self.sectors[sec_idx].floor + 128.0);
        let mut found = false;
        for ld in &self.map.linedefs {
            if ld.front_sidedef == NO_SIDEDEF || ld.back_sidedef == NO_SIDEDEF {
                continue;
            }
            let a = self.map.sidedefs[ld.front_sidedef as usize].sector as usize;
            let b = self.map.sidedefs[ld.back_sidedef as usize].sector as usize;
            if a == sec_idx && b != sec_idx {
                let c = self.sectors[b].ceiling;
                if !found || c < lowest {
                    lowest = c;
                    found = true;
                }
            } else if b == sec_idx && a != sec_idx {
                let c = self.sectors[a].ceiling;
                if !found || c < lowest {
                    lowest = c;
                    found = true;
                }
            }
        }
        (lowest - 4.0).max(self.sectors[sec_idx].floor + 4.0)
    }

    fn lowest_neighbor_floor(&self, sec_idx: usize) -> f32 {
        let mut lowest = self.sectors[sec_idx].floor;
        for ld in &self.map.linedefs {
            if ld.front_sidedef == NO_SIDEDEF || ld.back_sidedef == NO_SIDEDEF {
                continue;
            }
            let a = self.map.sidedefs[ld.front_sidedef as usize].sector as usize;
            let b = self.map.sidedefs[ld.back_sidedef as usize].sector as usize;
            if a == sec_idx && b != sec_idx {
                lowest = lowest.min(self.sectors[b].floor);
            } else if b == sec_idx && a != sec_idx {
                lowest = lowest.min(self.sectors[a].floor);
            }
        }
        lowest
    }

    fn start_door(&mut self, sec_idx: usize, kind: SectorActionKind, speed: f32) {
        if self.thinkers.iter().any(|t| t.sector == sec_idx) {
            return;
        }
        let target = self.lowest_neighbor_ceiling(sec_idx);
        let original = self.sectors[sec_idx].floor;
        self.thinkers.push(SectorThinker {
            sector: sec_idx,
            kind,
            direction: 1,
            target_height: target,
            original_height: original,
            speed,
            wait_tics: 150,
        });
        self.emit_sfx("DSDOROPN", self.player.x, self.player.y, 0.85, Some("[Door opening]"));
    }

    fn start_lift(&mut self, sec_idx: usize) {
        if self.thinkers.iter().any(|t| t.sector == sec_idx) {
            return;
        }
        let original = self.sectors[sec_idx].floor;
        let target = self.lowest_neighbor_floor(sec_idx);
        if (target - original).abs() < 1.0 {
            return;
        }
        self.thinkers.push(SectorThinker {
            sector: sec_idx,
            kind: SectorActionKind::LiftLowerWaitRaise,
            direction: -1,
            target_height: target,
            original_height: original,
            speed: 4.0,
            wait_tics: 105,
        });
        self.emit_sfx("DSPSTART", self.player.x, self.player.y, 0.8, Some("[Lift moving]"));
    }

    fn start_floor_lower(&mut self, sec_idx: usize) {
        if self.thinkers.iter().any(|t| t.sector == sec_idx) {
            return;
        }
        let target = self.lowest_neighbor_floor(sec_idx);
        let original = self.sectors[sec_idx].floor;
        if (target - original).abs() < 1.0 {
            return;
        }
        self.thinkers.push(SectorThinker {
            sector: sec_idx,
            kind: SectorActionKind::FloorLowerToLowest,
            direction: -1,
            target_height: target,
            original_height: original,
            speed: 1.5,
            wait_tics: 0,
        });
    }

    fn update_thinkers(&mut self) {
        let mut finished = Vec::new();
        let mut door_close_sfx = false;
        for (i, th) in self.thinkers.iter_mut().enumerate() {
            let s = &mut self.sectors[th.sector];
            match th.kind {
                SectorActionKind::DoorOpenWaitClose | SectorActionKind::DoorOpenStay => {
                    if th.direction == 1 {
                        s.ceiling += th.speed;
                        s.dirty = true;
                        self.dirty_sectors.push(th.sector);
                        if s.ceiling >= th.target_height {
                            s.ceiling = th.target_height;
                            if th.kind == SectorActionKind::DoorOpenStay {
                                finished.push(i);
                            } else {
                                th.direction = 0;
                            }
                        }
                    } else if th.direction == 0 {
                        th.wait_tics -= 1;
                        if th.wait_tics <= 0 {
                            th.direction = -1;
                            door_close_sfx = true;
                        }
                    } else {
                        s.ceiling -= th.speed;
                        s.dirty = true;
                        self.dirty_sectors.push(th.sector);
                        if s.ceiling <= th.original_height {
                            s.ceiling = th.original_height;
                            finished.push(i);
                        }
                    }
                }
                SectorActionKind::LiftLowerWaitRaise => {
                    if th.direction == -1 {
                        s.floor -= th.speed;
                        s.dirty = true;
                        self.dirty_sectors.push(th.sector);
                        if s.floor <= th.target_height {
                            s.floor = th.target_height;
                            th.direction = 0;
                        }
                    } else if th.direction == 0 {
                        th.wait_tics -= 1;
                        if th.wait_tics <= 0 {
                            th.direction = 1;
                        }
                    } else {
                        s.floor += th.speed;
                        s.dirty = true;
                        self.dirty_sectors.push(th.sector);
                        if s.floor >= th.original_height {
                            s.floor = th.original_height;
                            finished.push(i);
                        }
                    }
                }
                SectorActionKind::FloorLowerToLowest => {
                    s.floor -= th.speed;
                    s.dirty = true;
                    self.dirty_sectors.push(th.sector);
                    if s.floor <= th.target_height {
                        s.floor = th.target_height;
                        finished.push(i);
                    }
                }
                SectorActionKind::Crusher => {}
            }
        }
        if door_close_sfx {
            self.emit_sfx("DSDORCLS", self.player.x, self.player.y, 0.75, None);
        }
        for i in finished.into_iter().rev() {
            self.thinkers.remove(i);
        }
    }

    fn update_sector_lights(&mut self) {
        let t = self.tic as f32;
        for s in &mut self.sectors {
            match s.special {
                1 | 2 | 3 | 4 => {
                    let flicker = ((t * 0.25).sin() * 0.5 + 0.5) > 0.7;
                    s.light = if flicker { (s.base_light - 48).max(32) } else { s.base_light };
                }
                8 => {
                    let wave = ((t * 0.08).sin() * 0.5 + 0.5) * 64.0;
                    s.light = (s.base_light as f32 - wave).max(64.0) as i16;
                }
                _ => s.light = s.base_light,
            }
        }
    }

    fn check_sector_specials(&mut self) {
        let Some(sec_idx) = sector_at(&self.map, self.player.x, self.player.y) else {
            return;
        };
        let special = self.sectors[sec_idx].special;
        if special == 9 && !self.secrets_found[sec_idx] {
            self.secrets_found[sec_idx] = true;
            self.secrets += 1;
            self.set_message("You found a secret area!");
            self.emit_sfx("DSGETPOW", self.player.x, self.player.y, 0.85, Some("[Secret found!]"));
        }
        if matches!(special, 4 | 5 | 7 | 16) && self.tic % 32 == 0 && self.player.radsuit_tics == 0 {
            let dmg = match special {
                7 => 5,
                5 => 10,
                _ => 20,
            };
            self.damage_player(dmg);
        }
    }

    fn update_weapons(&mut self, cmd: &TicCmd) {
        if cmd.weapon_impulse > 0 {
            if let Some(next) = WeaponKind::from_slot(cmd.weapon_impulse, &self.player.owned_weapons, self.player.weapon) {
                if next != self.player.weapon {
                    self.player.pending_weapon = Some(next);
                }
            }
        }
        if (cmd.buttons & buttons::BT_NEXT_WEAPON) != 0 {
            self.cycle_weapon(1);
        } else if (cmd.buttons & buttons::BT_PREV_WEAPON) != 0 {
            self.cycle_weapon(-1);
        }

        if let Some(next) = self.player.pending_weapon.take() {
            self.player.weapon = next;
            self.player.weapon_offset_y = 32.0;
            self.player.weapon_cooldown = 8;
            let spec = next.spec();
            self.set_message(spec.name);
        }

        if self.player.weapon_offset_y > 0.0 {
            self.player.weapon_offset_y = (self.player.weapon_offset_y - 4.0).max(0.0);
        }
        if self.player.weapon_cooldown > 0 {
            self.player.weapon_cooldown -= 1;
        }
        if self.player.flash_tics > 0 {
            self.player.flash_tics -= 1;
        }

        if cmd.attack() && self.player.weapon_cooldown == 0 {
            self.fire_weapon();
        }
    }

    fn cycle_weapon(&mut self, dir: i32) {
        let all = WeaponKind::ALL;
        let cur = all.iter().position(|&w| w == self.player.weapon).unwrap_or(0) as i32;
        for step in 1..=all.len() as i32 {
            let idx = (cur + dir * step).rem_euclid(all.len() as i32) as usize;
            let cand = all[idx];
            if self.player.owned_weapons[cand as usize] {
                self.player.pending_weapon = Some(cand);
                return;
            }
        }
    }

    fn fire_weapon(&mut self) {
        let weapon = self.player.weapon;
        let spec = weapon.spec();
        let ammo_idx = spec.ammo as usize;
        if spec.ammo != AmmoKind::None && self.player.ammo[ammo_idx] < spec.ammo_per_shot {
            // Auto-switch to fist if out of ammo.
            self.player.weapon = WeaponKind::Fist;
            self.set_message("Out of ammo!");
            return;
        }
        if spec.ammo != AmmoKind::None {
            self.player.ammo[ammo_idx] -= spec.ammo_per_shot;
        }

        self.player.weapon_cooldown = spec.fire_tics;
        self.player.flash_tics = spec.flash_tics;
        self.player.screen_shake = (self.player.screen_shake + 0.35).min(1.0);
        self.rumble_intensity = (self.rumble_intensity + 0.85).min(1.0);
        self.emit_sfx(spec.fire_sfx, self.player.x, self.player.y, 0.9, Some(&format!("[{} fire]", spec.name)));

        // Alert nearby monsters with LOS.
        for i in 0..self.mobjs.len() {
            if self.mobjs[i].class == ThingClass::Monster && self.mobjs[i].alive && !self.mobjs[i].alert {
                let dx = self.mobjs[i].x - self.player.x;
                let dy = self.mobjs[i].y - self.player.y;
                if dx * dx + dy * dy < 900.0 * 900.0 {
                    let sfx = self.mobjs[i].sight_sfx.clone();
                    let mx = self.mobjs[i].x;
                    let my = self.mobjs[i].y;
                    self.mobjs[i].alert = true;
                    self.emit_sfx(&sfx, mx, my, 0.75, Some("[Enemy alerted]"));
                }
            }
        }

        if spec.is_hitscan {
            for _ in 0..spec.pellets {
                let spread = (self.rng.p_sub_random() as f32 / 255.0) * spec.spread_deg;
                let ang = self.player.angle.to_radians_f32() + spread.to_radians();
                let dmg = spec.damage_min * ((self.rng.p_random() as i32 % spec.damage_steps) + 1);
                self.trace_hitscan(self.player.x, self.player.y, ang, spec.range, dmg);
            }
        } else if let Some(pk) = spec.projectile_type {
            self.spawn_projectile(pk, self.player.x, self.player.y, self.player.z + 32.0, self.player.angle, true);
        }
    }

    fn trace_hitscan(&mut self, ox: f32, oy: f32, angle: f32, range: f32, dmg: i32) {
        let dx = angle.cos();
        let dy = angle.sin();
        let ex = ox + dx * range;
        let ey = oy + dy * range;

        // Find closest solid wall distance.
        let mut max_t = range;
        for ld in &self.map.linedefs {
            if (ld.flags & linedef_flags::TWO_SIDED) != 0 && ld.back_sidedef != NO_SIDEDEF {
                let f_sec = self.map.sidedefs[ld.front_sidedef as usize].sector as usize;
                let b_sec = self.map.sidedefs[ld.back_sidedef as usize].sector as usize;
                if self.sectors[f_sec].ceiling > self.sectors[b_sec].floor
                    && self.sectors[b_sec].ceiling > self.sectors[f_sec].floor
                {
                    continue;
                }
            }
            let v1 = &self.map.vertices[ld.v1 as usize];
            let v2 = &self.map.vertices[ld.v2 as usize];
            if let Some((t, _)) = intersect_segments(ox, oy, ex, ey, v1.x as f32, v1.y as f32, v2.x as f32, v2.y as f32) {
                let dist = t * range;
                if dist < max_t {
                    max_t = dist;
                }
            }
        }

        // Find closest monster/barrel along ray.
        let mut hit_idx: Option<(f32, usize)> = None;
        for (i, m) in self.mobjs.iter().enumerate() {
            if !m.alive || !m.solid || !matches!(m.class, ThingClass::Monster | ThingClass::Barrel) {
                continue;
            }
            let mx = m.x - ox;
            let my = m.y - oy;
            let proj = mx * dx + my * dy;
            if proj < 0.0 || proj > max_t {
                continue;
            }
            let perp = (mx * dy - my * dx).abs();
            if perp <= m.radius + 4.0 && hit_idx.map_or(true, |(bt, _)| proj < bt) {
                hit_idx = Some((proj, i));
            }
        }

        if let Some((dist, idx)) = hit_idx {
            let hx = ox + dx * dist;
            let hy = oy + dy * dist;
            let hz = self.mobjs[idx].z + self.mobjs[idx].height * 0.55;
            self.spawn_effect(*b"BLUD", hx, hy, hz, 8);
            self.damage_mobj(idx, dmg);
        } else if max_t < range {
            let hx = ox + dx * (max_t - 2.0);
            let hy = oy + dy * (max_t - 2.0);
            self.spawn_effect(*b"PUFF", hx, hy, self.player.z + 36.0, 10);
        }
    }

    fn spawn_effect(&mut self, sprite: [u8; 4], x: f32, y: f32, z: f32, ttl: i32) {
        let id = self.next_mobj_id;
        self.next_mobj_id += 1;
        self.mobjs.push(Mobj {
            id,
            ed_num: 0,
            class: ThingClass::Effect,
            sprite,
            frame: b'A',
            x,
            y,
            z,
            prev_x: x,
            prev_y: y,
            prev_z: z,
            vx: 0.0,
            vy: 0.0,
            vz: 0.3,
            angle: Bam::ZERO,
            radius: 4.0,
            height: 8.0,
            hp: 0,
            max_hp: 0,
            speed: 0.0,
            solid: false,
            fullbright: true,
            melee_only: false,
            active: true,
            alive: true,
            alert: false,
            attack_cooldown: 0,
            pain_tics: 0,
            death_tics: 0,
            anim_tics: 0,
            projectile: None,
            from_player: false,
            ttl,
            sight_sfx: String::new(),
            pain_sfx: String::new(),
            death_sfx: String::new(),
            name: "Effect".into(),
        });
    }

    fn spawn_projectile(&mut self, kind: ProjectileKind, x: f32, y: f32, z: f32, angle: Bam, from_player: bool) {
        let id = self.next_mobj_id;
        self.next_mobj_id += 1;
        let spd = kind.speed();
        self.mobjs.push(Mobj {
            id,
            ed_num: 0,
            class: ThingClass::Projectile,
            sprite: kind.sprite(),
            frame: b'A',
            x: x + angle.cos_f32() * 18.0,
            y: y + angle.sin_f32() * 18.0,
            z,
            prev_x: x,
            prev_y: y,
            prev_z: z,
            vx: angle.cos_f32() * spd,
            vy: angle.sin_f32() * spd,
            vz: 0.0,
            angle,
            radius: kind.radius(),
            height: 12.0,
            hp: 1,
            max_hp: 1,
            speed: spd,
            solid: false,
            fullbright: true,
            melee_only: false,
            active: true,
            alive: true,
            alert: false,
            attack_cooldown: 0,
            pain_tics: 0,
            death_tics: 0,
            anim_tics: 0,
            projectile: Some(kind),
            from_player,
            ttl: 200,
            sight_sfx: String::new(),
            pain_sfx: String::new(),
            death_sfx: String::new(),
            name: "Projectile".into(),
        });
    }

    fn damage_mobj(&mut self, idx: usize, dmg: i32) {
        if !self.mobjs[idx].alive {
            return;
        }
        self.mobjs[idx].hp -= dmg;
        self.mobjs[idx].alert = true;
        if self.mobjs[idx].hp <= 0 {
            self.mobjs[idx].alive = false;
            self.mobjs[idx].solid = false;
            self.mobjs[idx].death_tics = 18;
            let class = self.mobjs[idx].class;
            let sfx = self.mobjs[idx].death_sfx.clone();
            let mx = self.mobjs[idx].x;
            let my = self.mobjs[idx].y;
            let mz = self.mobjs[idx].z;
            self.emit_sfx(&sfx, mx, my, 0.85, if class == ThingClass::Barrel { Some("[Barrel explosion]") } else { Some("[Enemy down]") });
            if class == ThingClass::Monster {
                self.kills += 1;
            } else if class == ThingClass::Barrel {
                self.spawn_effect(*b"MISL", mx, my, mz + 16.0, 14);
                self.apply_splash_damage(mx, my, 128.0, 128);
            }
        } else {
            self.mobjs[idx].pain_tics = 6;
            let sfx = self.mobjs[idx].pain_sfx.clone();
            let mx = self.mobjs[idx].x;
            let my = self.mobjs[idx].y;
            self.emit_sfx(&sfx, mx, my, 0.7, None);
        }
    }

    fn apply_splash_damage(&mut self, x: f32, y: f32, radius: f32, max_dmg: i32) {
        let mut hits = Vec::new();
        for (i, m) in self.mobjs.iter().enumerate() {
            if !m.alive || !matches!(m.class, ThingClass::Monster | ThingClass::Barrel) {
                continue;
            }
            let d = ((m.x - x).powi(2) + (m.y - y).powi(2)).sqrt();
            if d < radius {
                let dmg = ((1.0 - d / radius) * max_dmg as f32) as i32;
                if dmg > 0 {
                    hits.push((i, dmg));
                }
            }
        }
        for (i, dmg) in hits {
            self.damage_mobj(i, dmg);
        }
        let pd = ((self.player.x - x).powi(2) + (self.player.y - y).powi(2)).sqrt();
        if pd < radius {
            let dmg = ((1.0 - pd / radius) * max_dmg as f32) as i32;
            if dmg > 0 {
                self.damage_player(dmg);
            }
        }
    }

    fn damage_player(&mut self, dmg: i32) {
        if self.player.god_mode || self.player.invuln_tics > 0 || self.player.dead {
            return;
        }
        let absorbed = if self.player.armor > 0 {
            let frac = if self.player.armor_type >= 2 { 0.5 } else { 0.33 };
            let a = (dmg as f32 * frac).round() as i32;
            let taken = a.min(self.player.armor);
            self.player.armor -= taken;
            taken
        } else {
            0
        };
        let net = (dmg - absorbed).max(1);
        self.player.health = (self.player.health - net).max(0);
        self.player.damage_flash = (self.player.damage_flash + (net as f32 / 35.0)).clamp(0.15, 1.0);
        self.player.screen_shake = (self.player.screen_shake + 0.5).min(1.0);
        self.rumble_intensity = (self.rumble_intensity + 0.7).min(1.0);
        if self.player.health == 0 {
            self.player.dead = true;
            self.emit_sfx("DSPLDETH", self.player.x, self.player.y, 1.0, Some("[Player down]"));
            self.set_message("You died — Press [R] to restart");
        } else {
            self.emit_sfx("DSPLPAIN", self.player.x, self.player.y, 0.9, Some("[Damage taken]"));
        }
    }

    fn check_pickups(&mut self) {
        let px = self.player.x;
        let py = self.player.y;
        let mut msgs: Vec<String> = Vec::new();
        let mut sfxs: Vec<&'static str> = Vec::new();
        let player = &mut self.player;
        let give_ammo = |p: &mut PlayerState, kind: AmmoKind, amount: i32| -> bool {
            let i = kind as usize;
            if i == 0 || p.ammo[i] >= p.max_ammo[i] {
                return false;
            }
            p.ammo[i] = (p.ammo[i] + amount).min(p.max_ammo[i]);
            true
        };

        for m in &mut self.mobjs {
            if !m.active || m.class != ThingClass::Pickup {
                continue;
            }
            let d2 = (m.x - px).powi(2) + (m.y - py).powi(2);
            if d2 > (PLAYER_RADIUS + m.radius).powi(2) {
                continue;
            }
            let mut picked = false;
            let mut weapon_sfx = false;
            match m.ed_num {
                2011 if player.health < 100 => {
                    player.health = (player.health + 10).min(100);
                    msgs.push("Picked up a stimpack.".into());
                    picked = true;
                }
                2012 if player.health < 100 => {
                    player.health = (player.health + 25).min(100);
                    msgs.push("Picked up a medikit.".into());
                    picked = true;
                }
                2014 => {
                    player.health = (player.health + 1).min(200);
                    msgs.push("Picked up a health bonus.".into());
                    picked = true;
                }
                2015 => {
                    player.armor = (player.armor + 1).min(200);
                    msgs.push("Picked up an armor bonus.".into());
                    picked = true;
                }
                2018 if player.armor < 100 => {
                    player.armor = 100;
                    player.armor_type = 1;
                    msgs.push("Picked up the armor.".into());
                    picked = true;
                }
                2019 if player.armor < 200 => {
                    player.armor = 200;
                    player.armor_type = 2;
                    msgs.push("Picked up the MegaArmor!".into());
                    picked = true;
                }
                2013 => {
                    player.health = (player.health + 100).min(200);
                    msgs.push("Supercharge!".into());
                    picked = true;
                }
                2007 => {
                    if give_ammo(player, AmmoKind::Bullets, 10) {
                        msgs.push("Picked up a clip.".into());
                        picked = true;
                    }
                }
                2048 => {
                    if give_ammo(player, AmmoKind::Bullets, 50) {
                        msgs.push("Picked up a box of bullets.".into());
                        picked = true;
                    }
                }
                2008 => {
                    if give_ammo(player, AmmoKind::Shells, 4) {
                        msgs.push("Picked up 4 shotgun shells.".into());
                        picked = true;
                    }
                }
                2049 => {
                    if give_ammo(player, AmmoKind::Shells, 20) {
                        msgs.push("Picked up a box of shotgun shells.".into());
                        picked = true;
                    }
                }
                2010 => {
                    if give_ammo(player, AmmoKind::Rockets, 1) {
                        msgs.push("Picked up a rocket.".into());
                        picked = true;
                    }
                }
                2046 => {
                    if give_ammo(player, AmmoKind::Rockets, 5) {
                        msgs.push("Picked up a box of rockets.".into());
                        picked = true;
                    }
                }
                2047 => {
                    if give_ammo(player, AmmoKind::Cells, 20) {
                        msgs.push("Picked up an energy cell.".into());
                        picked = true;
                    }
                }
                17 => {
                    if give_ammo(player, AmmoKind::Cells, 100) {
                        msgs.push("Picked up an energy cell pack.".into());
                        picked = true;
                    }
                }
                2001 => {
                    player.owned_weapons[WeaponKind::Shotgun as usize] = true;
                    give_ammo(player, AmmoKind::Shells, 8);
                    player.pending_weapon = Some(WeaponKind::Shotgun);
                    msgs.push("You got the shotgun!".into());
                    weapon_sfx = true;
                    picked = true;
                }
                82 => {
                    player.owned_weapons[WeaponKind::SuperShotgun as usize] = true;
                    give_ammo(player, AmmoKind::Shells, 8);
                    player.pending_weapon = Some(WeaponKind::SuperShotgun);
                    msgs.push("You got the super shotgun!".into());
                    weapon_sfx = true;
                    picked = true;
                }
                2002 => {
                    player.owned_weapons[WeaponKind::Chaingun as usize] = true;
                    give_ammo(player, AmmoKind::Bullets, 20);
                    player.pending_weapon = Some(WeaponKind::Chaingun);
                    msgs.push("You got the chaingun!".into());
                    weapon_sfx = true;
                    picked = true;
                }
                2003 => {
                    player.owned_weapons[WeaponKind::RocketLauncher as usize] = true;
                    give_ammo(player, AmmoKind::Rockets, 2);
                    player.pending_weapon = Some(WeaponKind::RocketLauncher);
                    msgs.push("You got the rocket launcher!".into());
                    weapon_sfx = true;
                    picked = true;
                }
                2004 => {
                    player.owned_weapons[WeaponKind::PlasmaRifle as usize] = true;
                    give_ammo(player, AmmoKind::Cells, 40);
                    player.pending_weapon = Some(WeaponKind::PlasmaRifle);
                    msgs.push("You got the plasma rifle!".into());
                    weapon_sfx = true;
                    picked = true;
                }
                2005 => {
                    player.owned_weapons[WeaponKind::Chainsaw as usize] = true;
                    player.pending_weapon = Some(WeaponKind::Chainsaw);
                    msgs.push("A chainsaw! Find some meat!".into());
                    weapon_sfx = true;
                    picked = true;
                }
                2006 => {
                    player.owned_weapons[WeaponKind::Bfg9000 as usize] = true;
                    give_ammo(player, AmmoKind::Cells, 40);
                    player.pending_weapon = Some(WeaponKind::Bfg9000);
                    msgs.push("You got the BFG9000!".into());
                    weapon_sfx = true;
                    picked = true;
                }
                5 => { player.keys[0] = true; msgs.push("Picked up a blue keycard.".into()); picked = true; }
                6 => { player.keys[1] = true; msgs.push("Picked up a yellow keycard.".into()); picked = true; }
                13 => { player.keys[2] = true; msgs.push("Picked up a red keycard.".into()); picked = true; }
                40 => { player.keys[3] = true; msgs.push("Picked up a blue skull key.".into()); picked = true; }
                39 => { player.keys[4] = true; msgs.push("Picked up a yellow skull key.".into()); picked = true; }
                38 => { player.keys[5] = true; msgs.push("Picked up a red skull key.".into()); picked = true; }
                2025 => {
                    player.radsuit_tics = 60 * 35;
                    msgs.push("Radiation shielding suit.".into());
                    picked = true;
                }
                8 => {
                    for i in 1..5 {
                        player.max_ammo[i] *= 2;
                    }
                    give_ammo(player, AmmoKind::Bullets, 10);
                    give_ammo(player, AmmoKind::Shells, 4);
                    give_ammo(player, AmmoKind::Rockets, 1);
                    give_ammo(player, AmmoKind::Cells, 20);
                    msgs.push("Picked up a backpack full of ammo!".into());
                    picked = true;
                }
                _ => {}
            }
            if picked {
                m.active = false;
                self.items += 1;
                player.bonus_flash = 0.7;
                sfxs.push(if weapon_sfx { "DSWPNUP" } else { "DSITEMUP" });
            }
        }

        if let Some(last) = msgs.pop() {
            self.set_message(last);
        }
        for s in sfxs {
            self.emit_sfx(s, px, py, 0.75, None);
        }
    }

    fn update_mobjs(&mut self) {
        let sector_floors: Vec<f32> = self.sectors.iter().map(|s| s.floor).collect();
        let sector_ceilings: Vec<f32> = self.sectors.iter().map(|s| s.ceiling).collect();
        let px = self.player.x;
        let py = self.player.y;
        let pz = self.player.z;

        let mut monster_shots: Vec<(ProjectileKind, f32, f32, f32, Bam)> = Vec::new();
        let mut melee_dmg = 0i32;
        let mut explosions: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
        let mut sfx_queue: Vec<(String, f32, f32)> = Vec::new();
        let mut proj_hits: Vec<(usize, i32)> = Vec::new();

        for i in 0..self.mobjs.len() {
            if !self.mobjs[i].active {
                continue;
            }
            let class = self.mobjs[i].class;
            match class {
                ThingClass::Effect => {
                    self.mobjs[i].z += self.mobjs[i].vz;
                    self.mobjs[i].ttl -= 1;
                    if self.mobjs[i].ttl <= 0 {
                        self.mobjs[i].active = false;
                    } else if self.mobjs[i].ttl < 5 {
                        self.mobjs[i].frame = b'C';
                    } else if self.mobjs[i].ttl < 9 {
                        self.mobjs[i].frame = b'B';
                    }
                }
                ThingClass::Projectile => {
                    let nx = self.mobjs[i].x + self.mobjs[i].vx;
                    let ny = self.mobjs[i].y + self.mobjs[i].vy;
                    let from_player = self.mobjs[i].from_player;
                    let pk = self.mobjs[i].projectile.unwrap_or(ProjectileKind::ImpFireball);
                    self.mobjs[i].ttl -= 1;
                    let mut hit = self.mobjs[i].ttl <= 0
                        || !self.can_occupy(nx, ny, self.mobjs[i].z, self.mobjs[i].radius, 8.0);
                    if !hit {
                        if from_player {
                            for j in 0..self.mobjs.len() {
                                if !self.mobjs[j].alive
                                    || !self.mobjs[j].solid
                                    || !matches!(self.mobjs[j].class, ThingClass::Monster | ThingClass::Barrel)
                                {
                                    continue;
                                }
                                let d2 = (self.mobjs[j].x - nx).powi(2) + (self.mobjs[j].y - ny).powi(2);
                                let rr = (self.mobjs[j].radius + self.mobjs[i].radius).powi(2);
                                if d2 <= rr {
                                    let dmg = pk.damage() * ((self.rng.p_random() as i32 % 8) + 1);
                                    proj_hits.push((j, dmg));
                                    hit = true;
                                    break;
                                }
                            }
                        } else {
                            let d2 = (px - nx).powi(2) + (py - ny).powi(2);
                            if d2 <= (PLAYER_RADIUS + self.mobjs[i].radius).powi(2) {
                                melee_dmg += pk.damage() * ((self.rng.p_random() as i32 % 4) + 1);
                                hit = true;
                            }
                        }
                    }

                    if hit {
                        self.mobjs[i].active = false;
                        if pk.splash_damage() > 0 {
                            explosions.push((nx, ny, self.mobjs[i].z, 128.0, pk.splash_damage()));
                            sfx_queue.push(("DSBAREXP".into(), nx, ny));
                        } else {
                            sfx_queue.push(("DSFIRXPL".into(), nx, ny));
                        }
                    } else {
                        self.mobjs[i].x = nx;
                        self.mobjs[i].y = ny;
                        self.mobjs[i].frame = if (self.tic / 4) % 2 == 0 { b'A' } else { b'B' };
                    }
                }
                ThingClass::Monster => {
                    if !self.mobjs[i].alive {
                        if self.mobjs[i].death_tics > 0 {
                            self.mobjs[i].death_tics -= 1;
                            let step = (18 - self.mobjs[i].death_tics) / 4;
                            self.mobjs[i].frame = b'H' + step.min(4) as u8;
                        }
                        continue;
                    }
                    // Keep grounded on moving sectors.
                    if self.mobjs[i].ed_num != 3005 && self.mobjs[i].ed_num != 3006 {
                        self.mobjs[i].z = self.floor_height_at(self.mobjs[i].x, self.mobjs[i].y);
                    }
                    if self.mobjs[i].pain_tics > 0 {
                        self.mobjs[i].pain_tics -= 1;
                        self.mobjs[i].frame = b'G';
                        continue;
                    }
                    if self.mobjs[i].attack_cooldown > 0 {
                        self.mobjs[i].attack_cooldown -= 1;
                    }

                    let dx = px - self.mobjs[i].x;
                    let dy = py - self.mobjs[i].y;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let los = dist < 960.0
                        && has_line_of_sight(
                            &self.map,
                            &sector_floors,
                            &sector_ceilings,
                            self.mobjs[i].x,
                            self.mobjs[i].y,
                            self.mobjs[i].z + 32.0,
                            px,
                            py,
                            pz + 32.0,
                        );

                    if !self.mobjs[i].alert && los {
                        self.mobjs[i].alert = true;
                        sfx_queue.push((self.mobjs[i].sight_sfx.clone(), self.mobjs[i].x, self.mobjs[i].y));
                    }
                    if !self.mobjs[i].alert {
                        self.mobjs[i].frame = if (self.tic / 12 + self.mobjs[i].id as u64) % 2 == 0 {
                            b'A'
                        } else {
                            b'B'
                        };
                        continue;
                    }

                    let target_ang = Bam::from_radians((dy as f64).atan2(dx as f64));
                    self.mobjs[i].angle = target_ang;
                    self.mobjs[i].anim_tics += 1;
                    let walk_phase = ((self.mobjs[i].anim_tics / 6) % 4) as u8;
                    self.mobjs[i].frame = b'A' + walk_phase;

                    // Melee attack.
                    if dist < self.mobjs[i].radius + PLAYER_RADIUS + 20.0 && self.mobjs[i].attack_cooldown == 0 {
                        self.mobjs[i].frame = b'E';
                        self.mobjs[i].attack_cooldown = 32;
                        melee_dmg += 4 + (self.rng.p_random() as i32 % 8);
                    } else if !self.mobjs[i].melee_only && los && dist < 640.0 && self.mobjs[i].attack_cooldown == 0 {
                        self.mobjs[i].frame = b'F';
                        self.mobjs[i].attack_cooldown = 52 + (self.rng.p_random() as i32 % 28);
                        let pk = match self.mobjs[i].ed_num {
                            3005 => ProjectileKind::CacoBall,
                            3003 | 69 => ProjectileKind::BaronBall,
                            67 => ProjectileKind::MancubusBall,
                            3004 | 9 | 65 => {
                                // Hitscan trooper
                                if (self.rng.p_random() as f32 / 255.0) > (dist / 900.0) {
                                    melee_dmg += 3 + (self.rng.p_random() as i32 % 9);
                                }
                                sfx_queue.push(("DSPISTOL".into(), self.mobjs[i].x, self.mobjs[i].y));
                                continue;
                            }
                            _ => ProjectileKind::ImpFireball,
                        };
                        monster_shots.push((pk, self.mobjs[i].x, self.mobjs[i].y, self.mobjs[i].z + 32.0, target_ang));
                        sfx_queue.push(("DSFIRSHT".into(), self.mobjs[i].x, self.mobjs[i].y));
                    } else if dist > self.mobjs[i].radius + PLAYER_RADIUS + 8.0 {
                        let step = self.mobjs[i].speed * 0.22;
                        let nx = self.mobjs[i].x + target_ang.cos_f32() * step;
                        let ny = self.mobjs[i].y + target_ang.sin_f32() * step;
                        if self.can_occupy(nx, ny, self.mobjs[i].z, self.mobjs[i].radius, self.mobjs[i].height) {
                            self.mobjs[i].x = nx;
                            self.mobjs[i].y = ny;
                        }
                    }
                }
                ThingClass::Barrel => {
                    self.mobjs[i].frame = if (self.tic / 8 + self.mobjs[i].id as u64) % 2 == 0 {
                        b'A'
                    } else {
                        b'B'
                    };
                }
                _ => {}
            }
        }

        for (j, dmg) in proj_hits {
            self.damage_mobj(j, dmg);
        }
        for (pk, x, y, z, ang) in monster_shots {
            self.spawn_projectile(pk, x, y, z, ang, false);
        }
        for (x, y, z, rad, dmg) in explosions {
            self.spawn_effect(*b"MISL", x, y, z, 14);
            self.apply_splash_damage(x, y, rad, dmg);
        }
        for (s, x, y) in sfx_queue {
            self.emit_sfx(&s, x, y, 0.75, None);
        }
        if melee_dmg > 0 {
            self.damage_player(melee_dmg);
        }

        self.mobjs.retain(|m| m.active || m.class == ThingClass::Monster);
    }

    fn mark_visible_automap_lines(&mut self) {
        let px = self.player.x;
        let py = self.player.y;
        let r2 = 640.0 * 640.0;
        for (i, ld) in self.map.linedefs.iter().enumerate() {
            if self.seen_linedefs[i] {
                continue;
            }
            let v1 = &self.map.vertices[ld.v1 as usize];
            let v2 = &self.map.vertices[ld.v2 as usize];
            let d1 = (v1.x as f32 - px).powi(2) + (v1.y as f32 - py).powi(2);
            let d2 = (v2.x as f32 - px).powi(2) + (v2.y as f32 - py).powi(2);
            if d1 <= r2 || d2 <= r2 {
                self.seen_linedefs[i] = true;
            }
        }
    }

    fn current_face_lump(&self) -> String {
        if self.player.dead {
            return "STFDEAD0".into();
        }
        if self.player.god_mode {
            return "STFGOD0".into();
        }
        let pain = ((100 - self.player.health.clamp(0, 100)) / 20).clamp(0, 4);
        if self.player.damage_flash > 0.35 {
            return format!("STFOUCH{pain}");
        }
        let dir = ((self.tic / 35) % 3) as u8;
        format!("STFST{pain}{dir}")
    }

    /// Deterministic FNV-1a 64-bit hash of the authoritative simulation state.
    pub fn state_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        };
        mix(&self.tic.to_le_bytes());
        mix(&[self.rng.prnd_index, self.rng.rnd_index]);
        mix(&self.player.x.to_bits().to_le_bytes());
        mix(&self.player.y.to_bits().to_le_bytes());
        mix(&self.player.z.to_bits().to_le_bytes());
        mix(&self.player.angle.0.to_le_bytes());
        mix(&self.player.health.to_le_bytes());
        mix(&self.player.armor.to_le_bytes());
        for a in self.player.ammo {
            mix(&a.to_le_bytes());
        }
        mix(&self.kills.to_le_bytes());
        mix(&self.items.to_le_bytes());
        mix(&self.secrets.to_le_bytes());
        for s in &self.sectors {
            mix(&s.floor.to_bits().to_le_bytes());
            mix(&s.ceiling.to_bits().to_le_bytes());
        }
        for m in &self.mobjs {
            if m.active {
                mix(&m.id.to_le_bytes());
                mix(&m.x.to_bits().to_le_bytes());
                mix(&m.y.to_bits().to_le_bytes());
                mix(&m.hp.to_le_bytes());
                mix(&[m.alive as u8]);
            }
        }
        h
    }

    pub fn snapshot(&self) -> SimSnapshot {
        let weapon_spec = self.player.weapon.spec();
        let active_ammo = if weapon_spec.ammo == AmmoKind::None {
            -1
        } else {
            self.player.ammo[weapon_spec.ammo as usize]
        };
        let weapon_fire_frame = if self.player.flash_tics > 0 {
            b'B'
        } else if self.player.weapon_cooldown > weapon_spec.fire_tics / 2 {
            b'C'
        } else {
            b'A'
        };

        let sprites = self
            .mobjs
            .iter()
            .filter(|m| m.active)
            .map(|m| {
                let light = sector_at(&self.map, m.x, m.y)
                    .and_then(|s| self.sectors.get(s))
                    .map(|s| s.light)
                    .unwrap_or(160);
                SpriteSnapshot {
                    x: m.x,
                    y: m.y,
                    z: m.z,
                    angle: m.angle,
                    sprite: m.sprite,
                    frame: m.frame,
                    radius: m.radius,
                    height: m.height,
                    fullbright: m.fullbright,
                    light,
                    is_effect: m.class == ThingClass::Effect,
                }
            })
            .collect();

        SimSnapshot {
            map_name: self.map.name.clone(),
            tic: self.tic,
            player_x: self.player.x,
            player_y: self.player.y,
            player_z: self.player.z,
            prev_player_x: self.player.prev_x,
            prev_player_y: self.player.prev_y,
            prev_player_z: self.player.prev_z,
            player_angle: self.player.angle,
            prev_player_angle: self.player.prev_angle,
            player_pitch_deg: self.player.pitch_deg,
            prev_player_pitch_deg: self.player.prev_pitch_deg,
            view_height: self.player.view_height,
            bob_phase: self.player.bob_phase,
            bob_amount: self.player.bob_amount,
            health: self.player.health,
            armor: self.player.armor,
            keys: self.player.keys,
            owned_weapons: self.player.owned_weapons,
            weapon: self.player.weapon,
            weapon_flash: self.player.flash_tics > 0,
            weapon_fire_frame,
            weapon_offset_y: self.player.weapon_offset_y,
            ammo: self.player.ammo,
            max_ammo: self.player.max_ammo,
            active_ammo,
            damage_flash: self.player.damage_flash,
            bonus_flash: self.player.bonus_flash,
            radsuit_active: self.player.radsuit_tics > 0,
            screen_shake: self.player.screen_shake,
            face_lump: self.current_face_lump(),
            message: self.message.clone(),
            subtitles: self.subtitles.iter().map(|s| s.text.clone()).collect(),
            kills: self.kills,
            total_monsters: self.total_monsters,
            items: self.items,
            total_items: self.total_items,
            secrets: self.secrets,
            total_secrets: self.total_secrets,
            sector_floors: self.sectors.iter().map(|s| s.floor).collect(),
            sector_ceilings: self.sectors.iter().map(|s| s.ceiling).collect(),
            sector_lights: self.sectors.iter().map(|s| s.light).collect(),
            dirty_sectors: self.dirty_sectors.clone(),
            sprites,
            seen_linedefs: self.seen_linedefs.clone(),
            sky_patch: self.map.sky_patch_name().into(),
            state_hash: self.state_hash(),
            exit_requested: self.exit_requested,
        }
    }

    pub fn save_to_json(&self) -> Result<String, SaveError> {
        let env = SaveEnvelope {
            magic: SAVE_MAGIC.into(),
            version: SAVE_VERSION,
            map_name: self.map.name.clone(),
            state_hash: self.state_hash(),
            payload: SimSavePayload {
                tic: self.tic,
                skill: self.skill,
                rng: self.rng.clone(),
                player: self.player.clone(),
                sectors: self.sectors.clone(),
                thinkers: self.thinkers.clone(),
                mobjs: self.mobjs.clone(),
                next_mobj_id: self.next_mobj_id,
                kills: self.kills,
                items: self.items,
                secrets: self.secrets,
                seen_linedefs: self.seen_linedefs.clone(),
                secrets_found: self.secrets_found.clone(),
            },
        };
        env.to_json()
    }

    pub fn load_from_json(&mut self, json: &str) -> Result<(), SaveError> {
        let env = SaveEnvelope::from_json(json)?;
        if env.map_name != self.map.name {
            return Err(SaveError::MapMismatch {
                expected: self.map.name.clone(),
                found: env.map_name,
            });
        }
        let p = env.payload;
        self.tic = p.tic;
        self.skill = p.skill;
        self.rng = p.rng;
        self.player = p.player;
        self.sectors = p.sectors;
        self.thinkers = p.thinkers;
        self.mobjs = p.mobjs;
        self.next_mobj_id = p.next_mobj_id;
        self.kills = p.kills;
        self.items = p.items;
        self.secrets = p.secrets;
        self.seen_linedefs = p.seen_linedefs;
        self.secrets_found = p.secrets_found;
        self.dirty_sectors = (0..self.sectors.len()).collect();
        self.set_message("Game Loaded.");
        Ok(())
    }
}
