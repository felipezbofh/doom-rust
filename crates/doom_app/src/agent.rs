//! Autonomous AI gameplay & graphics verification agent (`--agent-play <OUT_DIR>`).
//! Exercises the real `DoomSim` + `GpuRenderer` (Mode B & Mode A) + Title Screen end-to-end,
//! verifies zero player-start ghosts, fights monsters, opens doors, verifies movement/shooting,
//! and saves keyframe PNGs for visual inspection.

use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};
use doom_sim::bsp::has_line_of_sight;
use doom_sim::{buttons, DoomSim, ThingClass, TicCmd};
use gpu_renderer::{GpuRenderer, OverlayOptions, PresentFilter, RendererMode, TitleMenuState};
use wad_loader::{linedef_flags, AssetBank, ColorMap, MapData, NO_SIDEDEF};

pub struct AgentReport {
    pub title_screen_ok: bool,
    pub ghost_spawns_found: usize,
    pub distance_traveled: f32,
    pub shots_fired_tics: u32,
    pub ammo_consumed: i32,
    pub enemies_damaged: u32,
    pub enemies_killed: u32,
    pub items_picked_up: u32,
    pub doors_moved: u32,
    pub mode_b_avg_ms: f64,
    pub mode_a_avg_ms: f64,
    pub final_hash: u64,
}

fn save_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    image::save_buffer(path, rgba, w, h, image::ColorType::Rgba8)
        .with_context(|| format!("save agent PNG {}", path.display()))
}

fn frame_is_varied(rgba: &[u8]) -> bool {
    let Some(first) = rgba.get(0..4) else {
        return false;
    };
    rgba.chunks_exact(4).any(|px| px != first)
}

fn wrap_angle_diff_deg(target_deg: f32, current_deg: f32) -> f32 {
    let mut d = (target_deg - current_deg) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d
}

pub fn run_agent_verification(
    out_dir: &Path,
    map: MapData,
    assets: AssetBank,
    colormap: ColorMap,
    width: u32,
    height: u32,
) -> Result<AgentReport> {
    fs::create_dir_all(out_dir)?;
    let mut sim = DoomSim::new(map.clone(), 3);
    let mut renderer = GpuRenderer::new_headless(
        width,
        height,
        map.clone(),
        assets,
        colormap,
        Some(RendererMode::ModeB),
        Some(PresentFilter::RetroCrt),
        Some((640, 400)),
    )?;

    // --- Phase 1: Title Screen rendering & menu flow check ---
    let mut title_state = TitleMenuState {
        active: true,
        in_skill_select: false,
        selected_index: 0,
        selected_skill: 3,
        anim_tic: 0,
        renderer_label: "MODE B (GPU 3D)".into(),
    };
    let title_overlay = OverlayOptions {
        fov_deg: 72.0,
        flash_intensity: 1.0,
        controller_summary: Some("PS5: [D-PAD] SELECT  [X] CONFIRM  [OPTIONS] START".into()),
        title_menu: Some(title_state.clone()),
        ..Default::default()
    };
    let title_rgba = renderer.render_to_rgba(&sim.snapshot(), 1.0, &title_overlay)?;
    let title_screen_ok = frame_is_varied(&title_rgba);
    save_png(&out_dir.join("01_title_screen.png"), width, height, &title_rgba)?;
    assert!(title_screen_ok, "Title screen rendered blank/uniform frame");

    // Simulate entering Skill Select -> confirming Hurt Me Plenty (skill 3).
    title_state.in_skill_select = true;
    title_state.selected_index = 2;
    title_state.anim_tic = 8;
    let skill_overlay = OverlayOptions {
        title_menu: Some(title_state.clone()),
        ..title_overlay.clone()
    };
    let skill_rgba = renderer.render_to_rgba(&sim.snapshot(), 1.0, &skill_overlay)?;
    save_png(&out_dir.join("01b_title_skill_select.png"), width, height, &skill_rgba)?;
    title_state.active = false;

    // --- Phase 2: Ghost-free spawn verification ---
    let ghost_spawns_found = sim
        .mobjs
        .iter()
        .filter(|m| matches!(m.ed_num, 1..=4 | 11) || (m.sprite == *b"PLAY" && m.frame == b'A'))
        .count();
    let start_x = sim.player.x;
    let start_y = sim.player.y;
    let init_ammo = sim.player.ammo[1];
    let init_sector_ceilings: Vec<f32> = sim.sectors.iter().map(|s| s.ceiling).collect();
    let init_monster_hps: Vec<(u32, i32)> = sim
        .mobjs
        .iter()
        .filter(|m| m.class == ThingClass::Monster)
        .map(|m| (m.id, m.hp))
        .collect();

    // Walk forward 28 tics (~130 units), then turn around 180 deg to inspect spawn point for ghosts.
    for _ in 0..28 {
        sim.tick(TicCmd {
            forward_move: 40,
            buttons: buttons::BT_RUN,
            ..Default::default()
        });
    }
    for _ in 0..18 {
        sim.tick(TicCmd {
            angle_turn: (10.0 / 360.0 * 65536.0) as i16,
            ..Default::default()
        });
    }
    let look_back_snap = sim.snapshot();
    let base_overlay = OverlayOptions {
        show_telemetry: true,
        show_subtitles: true,
        fps: 120.0,
        frame_ms: 8.3,
        sim_tps: 35.0,
        flash_intensity: 1.0,
        fov_deg: 72.0,
        ..Default::default()
    };
    let no_ghost_rgba = renderer.render_to_rgba(&look_back_snap, 1.0, &base_overlay)?;
    save_png(&out_dir.join("02_spawn_no_ghost.png"), width, height, &no_ghost_rgba)?;
    assert!(frame_is_varied(&no_ghost_rgba));

    // Turn back toward the room ahead to begin autonomous play.
    for _ in 0..18 {
        sim.tick(TicCmd {
            angle_turn: -(10.0 / 360.0 * 65536.0) as i16,
            ..Default::default()
        });
    }

    // --- Phase 3: Autonomous gameplay loop (combat, navigation, doors, pickups) ---
    let mut prev_x = sim.player.x;
    let mut prev_y = sim.player.y;
    let mut distance_traveled = ((prev_x - start_x).powi(2) + (prev_y - start_y).powi(2)).sqrt();
    let mut shots_fired_tics = 0u32;
    let mut combat_saved = false;
    let mut explore_saved = false;
    let mut stuck_counter = 0u32;
    let mut turn_dir = 1.0f32;
    let mut mode_b_times = Vec::new();

    for tic in 0..280u32 {
        let sector_floors: Vec<f32> = sim.sectors.iter().map(|s| s.floor).collect();
        let sector_ceilings: Vec<f32> = sim.sectors.iter().map(|s| s.ceiling).collect();
        let px = sim.player.x;
        let py = sim.player.y;
        let pz = sim.player.z;
        let cur_yaw = sim.player.angle.to_degrees() as f32;

        // Look for closest alive monster in LOS.
        let target_monster = sim
            .mobjs
            .iter()
            .filter(|m| m.class == ThingClass::Monster && m.alive)
            .filter_map(|m| {
                let dx = m.x - px;
                let dy = m.y - py;
                let d = (dx * dx + dy * dy).sqrt();
                if d > 680.0 {
                    return None;
                }
                let los = has_line_of_sight(
                    &sim.map,
                    &sector_floors,
                    &sector_ceilings,
                    px,
                    py,
                    pz + 32.0,
                    m.x,
                    m.y,
                    m.z + 32.0,
                );
                if los {
                    Some((d, m.x, m.y))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));

        // Check if an interactive door/switch linedef is close ahead.
        let door_ahead = sim.map.linedefs.iter().any(|ld| {
            if ld.special == 0 {
                return false;
            }
            let v1 = &sim.map.vertices[ld.v1 as usize];
            let v2 = &sim.map.vertices[ld.v2 as usize];
            let mx = (v1.x as f32 + v2.x as f32) * 0.5;
            let my = (v1.y as f32 + v2.y as f32) * 0.5;
            let d = ((mx - px).powi(2) + (my - py).powi(2)).sqrt();
            d < 72.0 && ((ld.flags & linedef_flags::TWO_SIDED) != 0 || ld.back_sidedef == NO_SIDEDEF)
        });

        let mut cmd = TicCmd::default();
        if let Some((dist, mx, my)) = target_monster {
            let target_deg = (my - py).atan2(mx - px).to_degrees();
            let err = wrap_angle_diff_deg(target_deg, cur_yaw);
            let turn_step = err.clamp(-14.0, 14.0);
            cmd.angle_turn = ((turn_step / 360.0) * 65536.0) as i16;
            cmd.forward_move = if dist > 180.0 { 26 } else { 0 };
            cmd.side_move = if (tic / 25) % 2 == 0 { 16 } else { -16 };
            if err.abs() < 12.0 {
                cmd.buttons |= buttons::BT_ATTACK;
                shots_fired_tics += 1;
            }
        } else {
            cmd.forward_move = 38;
            cmd.buttons |= buttons::BT_RUN;
            if stuck_counter > 8 {
                cmd.angle_turn = ((turn_dir * 12.0 / 360.0) * 65536.0) as i16;
            } else if tic % 45 == 0 {
                turn_dir = if (tic / 45) % 2 == 0 { 1.0 } else { -1.0 };
            }
        }
        if door_ahead && tic % 18 == 0 {
            cmd.buttons |= buttons::BT_USE;
        }

        sim.tick(cmd);

        let moved = ((sim.player.x - prev_x).powi(2) + (sim.player.y - prev_y).powi(2)).sqrt();
        distance_traveled += moved;
        if moved < 0.8 && target_monster.is_none() {
            stuck_counter += 1;
        } else {
            stuck_counter = 0;
        }
        prev_x = sim.player.x;
        prev_y = sim.player.y;

        // Capture combat screenshot right when firing at a visible monster.
        if !combat_saved && target_monster.is_some() && (cmd.buttons & buttons::BT_ATTACK) != 0 && shots_fired_tics >= 2 {
            let t0 = Instant::now();
            let rgba = renderer.render_to_rgba(&sim.snapshot(), 1.0, &base_overlay)?;
            mode_b_times.push(t0.elapsed().as_secs_f64() * 1000.0);
            save_png(&out_dir.join("03_agent_combat.png"), width, height, &rgba)?;
            combat_saved = true;
        }

        // Capture exploration screenshot mid-run.
        if !explore_saved && tic == 180 {
            let t0 = Instant::now();
            let rgba = renderer.render_to_rgba(&sim.snapshot(), 1.0, &base_overlay)?;
            mode_b_times.push(t0.elapsed().as_secs_f64() * 1000.0);
            save_png(&out_dir.join("04_agent_explore.png"), width, height, &rgba)?;
            explore_saved = true;
        }
    }

    if !combat_saved {
        let rgba = renderer.render_to_rgba(&sim.snapshot(), 1.0, &base_overlay)?;
        save_png(&out_dir.join("03_agent_combat.png"), width, height, &rgba)?;
    }

    // Measure final Mode B & Mode A frame times + save Mode A CRT and Automap screenshots.
    let final_snap = sim.snapshot();
    let t_b0 = Instant::now();
    let _ = renderer.render_to_rgba(&final_snap, 1.0, &base_overlay)?;
    mode_b_times.push(t_b0.elapsed().as_secs_f64() * 1000.0);
    let mode_b_avg_ms = mode_b_times.iter().sum::<f64>() / mode_b_times.len().max(1) as f64;

    let automap_overlay = OverlayOptions {
        show_automap: true,
        show_telemetry: true,
        controller_summary: Some("XBOX: [LS] MOVE  [RS] TURN  [RT] FIRE  [A] USE  [LB/RB] WEAPON  [VIEW/MENU] MAP/PAUSE".into()),
        fps: (1000.0 / mode_b_avg_ms.max(0.1)) as f32,
        frame_ms: mode_b_avg_ms as f32,
        sim_tps: 35.0,
        fov_deg: 72.0,
        flash_intensity: 1.0,
        ..Default::default()
    };
    let automap_rgba = renderer.render_to_rgba(&final_snap, 1.0, &automap_overlay)?;
    save_png(&out_dir.join("06_agent_automap.png"), width, height, &automap_rgba)?;

    renderer.mode = RendererMode::ModeA;
    renderer.filter = PresentFilter::RetroCrt;
    let t_a0 = Instant::now();
    let mode_a_rgba = renderer.render_to_rgba(&final_snap, 1.0, &OverlayOptions {
        fov_deg: 72.0,
        flash_intensity: 1.0,
        ..Default::default()
    })?;
    let mode_a_avg_ms = t_a0.elapsed().as_secs_f64() * 1000.0;
    save_png(&out_dir.join("05_agent_mode_a_crt.png"), width, height, &mode_a_rgba)?;
    assert!(frame_is_varied(&mode_a_rgba));

    let ammo_consumed = init_ammo - sim.player.ammo[1];
    let doors_moved = sim
        .sectors
        .iter()
        .zip(init_sector_ceilings.iter())
        .filter(|(s, &init_c)| (s.ceiling - init_c).abs() > 1.0)
        .count() as u32;
    let enemies_damaged = init_monster_hps
        .iter()
        .filter(|&&(id, init_hp)| {
            sim.mobjs
                .iter()
                .find(|m| m.id == id)
                .map_or(true, |m| m.hp < init_hp)
        })
        .count() as u32;

    Ok(AgentReport {
        title_screen_ok,
        ghost_spawns_found,
        distance_traveled,
        shots_fired_tics,
        ammo_consumed,
        enemies_damaged,
        enemies_killed: sim.kills,
        items_picked_up: sim.items,
        doors_moved,
        mode_b_avg_ms,
        mode_a_avg_ms,
        final_hash: sim.state_hash(),
    })
}
