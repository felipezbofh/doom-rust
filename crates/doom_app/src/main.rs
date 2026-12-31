//! `doom-rs` — GPU-offloaded cross-platform Doom source port entry point.

mod agent;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{CursorGrabMode, Window, WindowId};

use audio_engine::AudioEngine;
use doom_sim::{buttons, DoomSim, TicCmd, TIC_DT};
use gpu_renderer::{GpuRenderer, OverlayOptions, PresentFilter, RendererMode, TitleMenuState};
use input_layer::{GameConfig, InputManager, UiAction};
use wad_loader::{discover_iwad, AssetBank, ColorMap, GameMode, MapData, WadArchive};

#[derive(Parser, Debug)]
#[command(name = "doom-rs", about = "GPU-offloaded cross-platform Doom in Rust")]
struct Cli {
    /// Path to IWAD file (freedoom2.wad, freedoom1.wad, doom2.wad, etc.)
    #[arg(long = "iwad", short = 'i')]
    iwad: Option<PathBuf>,

    /// Optional PWAD override file(s)
    #[arg(long = "file", short = 'f')]
    pwads: Vec<PathBuf>,

    /// Warp directly to map (e.g. MAP01, 1, E1M1)
    #[arg(long = "warp", short = 'w')]
    warp: Option<String>,

    /// Skill level 1..=5
    #[arg(long = "skill", short = 's', default_value_t = 3)]
    skill: u8,

    /// Renderer mode: mode-a (GPU palette) or mode-b (GPU 3D)
    #[arg(long = "renderer")]
    renderer: Option<String>,

    /// Mode A present filter: nearest, bilinear, or crt
    #[arg(long = "filter")]
    filter: Option<String>,

    /// Mode A internal resolution: 320x200 or 640x400
    #[arg(long = "res")]
    res: Option<String>,

    /// Window / screenshot width
    #[arg(long = "width", default_value_t = 1280)]
    width: u32,

    /// Window / screenshot height
    #[arg(long = "height", default_value_t = 720)]
    height: u32,

    /// Enable freelook pitch
    #[arg(long = "freelook")]
    freelook: bool,

    /// Disable audio output
    #[arg(long = "no-audio")]
    no_audio: bool,

    /// Show automap on start
    #[arg(long = "automap")]
    automap: bool,

    /// Show telemetry overlay on start
    #[arg(long = "telemetry")]
    telemetry: bool,

    /// Show accessibility subtitles on start
    #[arg(long = "subtitles")]
    subtitles: bool,

    /// Run headless GPU benchmark for N deterministic 35 Hz tics and print metrics
    #[arg(long = "benchmark", alias = "timedemo")]
    benchmark: Option<u32>,

    /// Capture a single headless GPU screenshot to this PNG path and exit
    #[arg(long = "screenshot")]
    screenshot: Option<PathBuf>,

    /// Advance N scripted tics before capturing screenshot
    #[arg(long = "screenshot-tics", default_value_t = 10)]
    screenshot_tics: u32,

    /// Adjust player yaw (degrees) before screenshot
    #[arg(long = "screenshot-yaw-deg", default_value_t = 0.0)]
    screenshot_yaw_deg: f32,

    /// Walk forward during screenshot setup tics
    #[arg(long = "screenshot-forward")]
    screenshot_forward: bool,

    /// Fire weapon right before screenshot
    #[arg(long = "screenshot-fire")]
    screenshot_fire: bool,

    /// Show controller prompt bar in screenshot
    #[arg(long = "screenshot-pad-prompt")]
    screenshot_pad_prompt: Option<String>,

    /// Capture the Title Screen menu instead of the 3D level
    #[arg(long = "title-screen")]
    title_screen: bool,

    /// Run autonomous gameplay & graphics verification agent, saving keyframes to OUT_DIR
    #[arg(long = "agent-play")]
    agent_play: Option<PathBuf>,
}

fn parse_mode(s: Option<&str>) -> Option<RendererMode> {
    match s?.to_ascii_lowercase().as_str() {
        "mode-a" | "a" | "palette" | "software" => Some(RendererMode::ModeA),
        "mode-b" | "b" | "3d" | "gpu" | "modern" => Some(RendererMode::ModeB),
        _ => None,
    }
}

fn parse_filter(s: Option<&str>) -> Option<PresentFilter> {
    match s?.to_ascii_lowercase().as_str() {
        "nearest" => Some(PresentFilter::Nearest),
        "bilinear" | "sharp" => Some(PresentFilter::SharpBilinear),
        "crt" | "retro-crt" => Some(PresentFilter::RetroCrt),
        _ => None,
    }
}

fn parse_res(s: Option<&str>) -> Option<(u32, u32)> {
    let lower = s?.to_ascii_lowercase();
    let (w, h) = lower.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn resolve_map_name(wad: &WadArchive, warp: Option<&str>) -> String {
    if let Some(w) = warp {
        let up = w.to_ascii_uppercase();
        if wad.contains(&up) {
            return up;
        }
        if let Ok(num) = w.parse::<u32>() {
            let candidate = format!("MAP{num:02}");
            if wad.contains(&candidate) {
                return candidate;
            }
            let e_candidate = format!("E1M{num}");
            if wad.contains(&e_candidate) {
                return e_candidate;
            }
        }
    }
    match wad.game_mode {
        GameMode::Doom2 => "MAP01".into(),
        GameMode::Doom1 => "E1M1".into(),
    }
}

fn next_map_name(wad: &WadArchive, current: &str, secret: bool) -> String {
    if current.starts_with("MAP") {
        let num: u32 = current[3..].parse().unwrap_or(1);
        let next = if secret && num == 15 {
            31
        } else if secret && num == 31 {
            32
        } else if num >= 32 {
            1
        } else {
            num + 1
        };
        let cand = format!("MAP{next:02}");
        if wad.contains(&cand) {
            return cand;
        }
        "MAP01".into()
    } else if current.len() == 4 && current.starts_with('E') {
        let ep: u32 = current[1..2].parse().unwrap_or(1);
        let m: u32 = current[3..4].parse().unwrap_or(1);
        let next = if m >= 8 { format!("E{}M1", (ep % 4) + 1) } else { format!("E{ep}M{}", m + 1) };
        if wad.contains(&next) {
            return next;
        }
        "E1M1".into()
    } else {
        current.to_string()
    }
}

fn save_path(map_name: &str) -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("doom-rs")
        .join(format!("quicksave_{map_name}.sav"))
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = Cli::parse();
    let mut cfg = GameConfig::load_or_default();
    if cli.freelook {
        cfg.freelook = true;
    }
    if cli.subtitles {
        cfg.subtitles = true;
    }

    let iwad_path = discover_iwad(cli.iwad.as_deref())?;
    log::info!("Loading IWAD: {}", iwad_path.display());
    let wad = WadArchive::open_with_pwads(&iwad_path, &cli.pwads)?;
    let map_name = resolve_map_name(&wad, cli.warp.as_deref());
    log::info!("Loading map: {map_name} (skill {})", cli.skill);
    let map = MapData::load(&wad, &map_name)?;
    let assets = AssetBank::load(&wad)?;
    let colormap = ColorMap::load(&wad)?;

    let mode = parse_mode(cli.renderer.as_deref()).or_else(|| parse_mode(Some(&cfg.renderer_mode)));
    let filter = parse_filter(cli.filter.as_deref()).or_else(|| parse_filter(Some(&cfg.filter_mode)));
    let res = parse_res(cli.res.as_deref()).or_else(|| parse_res(Some(&cfg.internal_res)));

    // Autonomous gameplay & graphics verification agent mode.
    if let Some(out_dir) = cli.agent_play {
        let report = agent::run_agent_verification(&out_dir, map, assets, colormap, cli.width, cli.height)?;
        println!("=== doom-rs Agent Verification Report ===");
        println!("Title Screen OK:     {}", report.title_screen_ok);
        println!("Ghost Spawns Found:  {}", report.ghost_spawns_found);
        println!("Distance Traveled:   {:.1} units", report.distance_traveled);
        println!("Shots Fired Tics:    {}", report.shots_fired_tics);
        println!("Ammo Consumed:       {}", report.ammo_consumed);
        println!("Enemies Damaged:     {}", report.enemies_damaged);
        println!("Enemies Killed:      {}", report.enemies_killed);
        println!("Items Picked Up:     {}", report.items_picked_up);
        println!("Doors Moved:         {}", report.doors_moved);
        println!("Mode B Avg Render:   {:.2} ms ({:.1} FPS)", report.mode_b_avg_ms, 1000.0 / report.mode_b_avg_ms.max(0.01));
        println!("Mode A Avg Render:   {:.2} ms ({:.1} FPS)", report.mode_a_avg_ms, 1000.0 / report.mode_a_avg_ms.max(0.01));
        println!("Final State Hash:    {:016X}", report.final_hash);
        anyhow::ensure!(report.title_screen_ok, "Title screen check failed");
        anyhow::ensure!(report.ghost_spawns_found == 0, "Ghost player spawns detected!");
        anyhow::ensure!(report.distance_traveled > 100.0, "Agent did not move enough");
        return Ok(());
    }

    // Headless screenshot mode.
    if let Some(out_path) = cli.screenshot {
        let mut sim = DoomSim::new(map.clone(), cli.skill);
        sim.freelook_enabled = cfg.freelook;
        sim.head_bob_enabled = cfg.head_bob;
        sim.player.angle = sim
            .player
            .angle
            .add_signed(((cli.screenshot_yaw_deg / 360.0) * 4294967296.0).round() as i32);
        sim.player.prev_angle = sim.player.angle;

        let tics = cli.screenshot_tics.max(1);
        for t in 0..tics {
            let mut btn = 0u8;
            if cli.screenshot_fire && t + 1 == tics {
                btn |= buttons::BT_ATTACK;
            }
            sim.tick(TicCmd {
                forward_move: if cli.screenshot_forward { 38 } else { 0 },
                buttons: btn,
                ..Default::default()
            });
        }
        let snap = sim.snapshot();
        let mut renderer = GpuRenderer::new_headless(cli.width, cli.height, map, assets, colormap, mode, filter, res)?;
        let title_menu = if cli.title_screen {
            Some(TitleMenuState {
                active: true,
                in_skill_select: false,
                selected_index: 0,
                selected_skill: cli.skill,
                anim_tic: 0,
                renderer_label: renderer.mode.label().to_ascii_uppercase(),
            })
        } else {
            None
        };
        let overlay = OverlayOptions {
            show_automap: cli.automap,
            show_telemetry: cli.telemetry,
            show_subtitles: cli.subtitles,
            show_pause_menu: false,
            fps: if renderer.mode == RendererMode::ModeB { 120.0 } else { 95.0 },
            frame_ms: if renderer.mode == RendererMode::ModeB { 8.33 } else { 10.52 },
            sim_tps: 35.0,
            controller_summary: cli.screenshot_pad_prompt,
            flash_intensity: cfg.flash_intensity,
            fov_deg: cfg.fov_deg,
            title_menu,
        };
        let rgba = renderer.render_to_rgba(&snap, 1.0, &overlay)?;
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        image::save_buffer(
            &out_path,
            &rgba,
            cli.width,
            cli.height,
            image::ColorType::Rgba8,
        )
        .context("save screenshot PNG")?;
        println!(
            "Saved screenshot: {} ({}x{}, {}, hash={:016X})",
            out_path.display(),
            cli.width,
            cli.height,
            renderer.mode.label(),
            snap.state_hash
        );
        return Ok(());
    }

    // Headless GPU benchmark mode.
    if let Some(tics) = cli.benchmark {
        let mut sim = DoomSim::new(map.clone(), cli.skill);
        let mut renderer = GpuRenderer::new_headless(cli.width, cli.height, map, assets, colormap, mode, filter, res)?;
        let mut frame_times = Vec::with_capacity(tics as usize);
        let t_start = Instant::now();
        for t in 0..tics {
            let cmd = TicCmd {
                forward_move: if t % 90 < 50 { 35 } else { 0 },
                angle_turn: if t % 60 < 30 { 95 } else { -75 },
                buttons: if t % 45 == 10 { buttons::BT_ATTACK } else { 0 },
                ..Default::default()
            };
            sim.tick(cmd);
            let snap = sim.snapshot();
            let overlay = OverlayOptions {
                show_automap: cli.automap,
                show_telemetry: true,
                fov_deg: cfg.fov_deg,
                flash_intensity: cfg.flash_intensity,
                ..Default::default()
            };
            let ft0 = Instant::now();
            let _ = renderer.render_to_rgba(&snap, 1.0, &overlay)?;
            frame_times.push(ft0.elapsed().as_secs_f64() * 1000.0);
        }
        let total_s = t_start.elapsed().as_secs_f64();
        frame_times.sort_by(|a, b| a.total_cmp(b));
        let avg_ms = frame_times.iter().sum::<f64>() / frame_times.len().max(1) as f64;
        let p99_ms = frame_times
            .get((frame_times.len() * 99) / 100)
            .copied()
            .unwrap_or(avg_ms);
        let fps = 1000.0 / avg_ms.max(0.001);
        println!("=== doom-rs Benchmark Report ===");
        println!("Map:          {}", map_name);
        println!("GPU Adapter:  {} ({}, tier={})", renderer.profile.name, renderer.profile.backend, renderer.profile.tier.label());
        println!("Mode:         {} ({})", renderer.mode.label(), renderer.filter.label());
        println!("Resolution:   {}x{} (internal {}x{})", cli.width, cli.height, renderer.internal_res.0, renderer.internal_res.1);
        println!("Tics Run:     {} in {:.3}s ({:.1} effective TPS)", tics, total_s, tics as f64 / total_s.max(0.001));
        println!("Render Speed: {:.1} FPS (avg {:.2} ms, p99 {:.2} ms, readback incl.)", fps, avg_ms, p99_ms);
        println!("State Hash:   {:016X}", sim.state_hash());
        return Ok(());
    }

    // Interactive windowed mode (starts on Title Screen unless `--warp` is explicitly provided).
    let start_on_title = cli.warp.is_none();
    let audio = AudioEngine::start(&wad, !cli.no_audio);
    audio.set_volumes(cfg.sfx_volume, cfg.music_volume, cfg.muted);
    let init_music = if start_on_title {
        if wad.game_mode == GameMode::Doom2 && wad.contains("D_DM2TTL") {
            "D_DM2TTL".to_string()
        } else if wad.contains("D_INTRO") {
            "D_INTRO".to_string()
        } else {
            map.music_lump_name()
        }
    } else {
        map.music_lump_name()
    };
    audio.play_music_lump(&wad, &init_music);

    let event_loop = EventLoop::new()?;
    let mut app = DoomApp {
        wad,
        assets,
        colormap,
        sim: DoomSim::new(map.clone(), cli.skill),
        initial_map: map,
        skill: cli.skill,
        cfg,
        audio,
        input: InputManager::new(),
        window: None,
        renderer: None,
        preferred_mode: mode,
        preferred_filter: filter,
        preferred_res: res,
        init_width: cli.width,
        init_height: cli.height,
        show_automap: cli.automap,
        show_telemetry: cli.telemetry,
        paused: false,
        title_menu: TitleMenuState {
            active: start_on_title,
            in_skill_select: false,
            selected_index: 0,
            selected_skill: cli.skill,
            anim_tic: 0,
            renderer_label: String::new(),
        },
        cursor_grabbed: false,
        last_frame: Instant::now(),
        accumulator: 0.0,
        fps_smooth: 60.0,
        frame_ms_smooth: 16.6,
        tics_this_sec: 0,
        tps_timer: Instant::now(),
        tps_display: 35.0,
    };
    app.sim.freelook_enabled = app.cfg.freelook;
    app.sim.head_bob_enabled = app.cfg.head_bob;
    event_loop.run_app(&mut app)?;
    Ok(())
}

struct DoomApp {
    wad: WadArchive,
    assets: AssetBank,
    colormap: ColorMap,
    sim: DoomSim,
    initial_map: MapData,
    skill: u8,
    cfg: GameConfig,
    audio: AudioEngine,
    input: InputManager,
    window: Option<Arc<Window>>,
    renderer: Option<GpuRenderer>,
    preferred_mode: Option<RendererMode>,
    preferred_filter: Option<PresentFilter>,
    preferred_res: Option<(u32, u32)>,
    init_width: u32,
    init_height: u32,
    show_automap: bool,
    show_telemetry: bool,
    paused: bool,
    title_menu: TitleMenuState,
    cursor_grabbed: bool,
    last_frame: Instant,
    accumulator: f64,
    fps_smooth: f32,
    frame_ms_smooth: f32,
    tics_this_sec: u32,
    tps_timer: Instant,
    tps_display: f32,
}

impl DoomApp {
    fn set_grab(&mut self, grab: bool) {
        self.cursor_grabbed = grab;
        if let Some(w) = &self.window {
            if grab {
                let _ = w
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| w.set_cursor_grab(CursorGrabMode::Confined));
                w.set_cursor_visible(false);
            } else {
                let _ = w.set_cursor_grab(CursorGrabMode::None);
                w.set_cursor_visible(true);
            }
        }
    }

    fn handle_actions(&mut self, event_loop: &ActiveEventLoop) {
        for act in self.input.drain_actions() {
            if self.title_menu.active {
                let item_count = if self.title_menu.in_skill_select { 5 } else { 4 };
                match act {
                    UiAction::MenuUp => {
                        self.title_menu.selected_index =
                            (self.title_menu.selected_index + item_count - 1) % item_count;
                    }
                    UiAction::MenuDown => {
                        self.title_menu.selected_index =
                            (self.title_menu.selected_index + 1) % item_count;
                    }
                    UiAction::MenuBack | UiAction::PauseMenu => {
                        if self.title_menu.in_skill_select {
                            self.title_menu.in_skill_select = false;
                            self.title_menu.selected_index = 0;
                        }
                    }
                    UiAction::ToggleRenderer => {
                        if let Some(r) = self.renderer.as_mut() {
                            r.mode = r.mode.toggle();
                            self.cfg.renderer_mode = match r.mode {
                                RendererMode::ModeA => "mode-a".into(),
                                RendererMode::ModeB => "mode-b".into(),
                            };
                            self.cfg.save();
                        }
                    }
                    UiAction::MenuConfirm => {
                        if !self.title_menu.in_skill_select {
                            match self.title_menu.selected_index {
                                0 => {
                                    self.title_menu.in_skill_select = true;
                                    self.title_menu.selected_index = (self.skill.clamp(1, 5) - 1) as usize;
                                }
                                1 => {
                                    let path = save_path(&self.sim.map.name);
                                    if let Ok(j) = fs::read_to_string(&path) {
                                        if self.sim.load_from_json(&j).is_ok() {
                                            self.title_menu.active = false;
                                            let music = self.sim.map.music_lump_name();
                                            self.audio.play_music_lump(&self.wad, &music);
                                        }
                                    }
                                }
                                2 => {
                                    if let Some(r) = self.renderer.as_mut() {
                                        r.mode = r.mode.toggle();
                                        self.cfg.renderer_mode = match r.mode {
                                            RendererMode::ModeA => "mode-a".into(),
                                            RendererMode::ModeB => "mode-b".into(),
                                        };
                                        self.cfg.save();
                                    }
                                }
                                3 => {
                                    self.cfg.save();
                                    event_loop.exit();
                                }
                                _ => {}
                            }
                        } else {
                            let skill = (self.title_menu.selected_index as u8 + 1).clamp(1, 5);
                            self.skill = skill;
                            self.sim = DoomSim::new(self.initial_map.clone(), skill);
                            self.sim.freelook_enabled = self.cfg.freelook;
                            self.sim.head_bob_enabled = self.cfg.head_bob;
                            self.title_menu.active = false;
                            self.title_menu.in_skill_select = false;
                            let music = self.sim.map.music_lump_name();
                            self.audio.play_music_lump(&self.wad, &music);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            match act {
                UiAction::MenuUp | UiAction::MenuDown | UiAction::MenuConfirm | UiAction::MenuBack => {}
                UiAction::ToggleRenderer => {
                    if let Some(r) = self.renderer.as_mut() {
                        r.mode = r.mode.toggle();
                        self.cfg.renderer_mode = match r.mode {
                            RendererMode::ModeA => "mode-a".into(),
                            RendererMode::ModeB => "mode-b".into(),
                        };
                        self.sim.set_message(r.mode.label());
                        self.cfg.save();
                    }
                }
                UiAction::CycleFilter => {
                    if let Some(r) = self.renderer.as_mut() {
                        r.filter = r.filter.next();
                        self.cfg.filter_mode = match r.filter {
                            PresentFilter::Nearest => "nearest".into(),
                            PresentFilter::SharpBilinear => "bilinear".into(),
                            PresentFilter::RetroCrt => "crt".into(),
                        };
                        self.sim.set_message(format!("Filter: {}", r.filter.label()));
                        self.cfg.save();
                    }
                }
                UiAction::ToggleTelemetry => self.show_telemetry = !self.show_telemetry,
                UiAction::ToggleAutomap => self.show_automap = !self.show_automap,
                UiAction::ToggleSubtitles => {
                    self.cfg.subtitles = !self.cfg.subtitles;
                    self.sim.set_message(if self.cfg.subtitles {
                        "Subtitles ON"
                    } else {
                        "Subtitles OFF"
                    });
                    self.cfg.save();
                }
                UiAction::ToggleFreelook => {
                    self.cfg.freelook = !self.cfg.freelook;
                    self.sim.freelook_enabled = self.cfg.freelook;
                    self.sim.set_message(if self.cfg.freelook {
                        "Freelook ON"
                    } else {
                        "Freelook OFF"
                    });
                    self.cfg.save();
                }
                UiAction::QuickSave => {
                    let path = save_path(&self.sim.map.name);
                    if let Some(p) = path.parent() {
                        let _ = fs::create_dir_all(p);
                    }
                    match self.sim.save_to_json().and_then(|j| Ok(fs::write(&path, j)?)) {
                        Ok(()) => self.sim.set_message("Quick Saved!"),
                        Err(e) => self.sim.set_message(format!("Save failed: {e}")),
                    }
                }
                UiAction::QuickLoad => {
                    let path = save_path(&self.sim.map.name);
                    match fs::read_to_string(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|j| self.sim.load_from_json(&j).map_err(|e| e.to_string()))
                    {
                        Ok(()) => {}
                        Err(e) => self.sim.set_message(format!("Load failed: {e}")),
                    }
                }
                UiAction::PauseMenu => {
                    self.paused = !self.paused;
                    self.set_grab(!self.paused);
                }
                UiAction::RestartMap => {
                    if self.sim.player.dead {
                        self.sim = DoomSim::new(self.sim.map.clone(), self.skill);
                        self.sim.freelook_enabled = self.cfg.freelook;
                        self.sim.head_bob_enabled = self.cfg.head_bob;
                    }
                }
                UiAction::Quit => {}
            }
        }
    }
}

impl ApplicationHandler for DoomApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(format!("doom-rs — {} ({})", self.sim.map.name, "GPU Offloaded"))
            .with_inner_size(winit::dpi::LogicalSize::new(self.init_width, self.init_height));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let renderer = GpuRenderer::new_windowed(
            window.clone(),
            self.initial_map.clone(),
            self.assets.clone(),
            self.colormap.clone(),
            self.preferred_mode,
            self.preferred_filter,
            self.preferred_res,
            self.cfg.vsync,
        )
        .expect("init GpuRenderer");
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.last_frame = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.cfg.save();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.input.on_key(code, event.state == ElementState::Pressed);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left {
                    let pressed = state == ElementState::Pressed;
                    if pressed && !self.cursor_grabbed && !self.paused {
                        self.set_grab(true);
                    }
                    self.input.on_mouse_button(true, pressed);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / 24.0,
                };
                self.input.on_mouse_wheel(y);
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = now.duration_since(self.last_frame).as_secs_f64().min(0.1);
                self.last_frame = now;
                let frame_ms = (dt * 1000.0) as f32;
                if frame_ms > 0.01 {
                    self.frame_ms_smooth = self.frame_ms_smooth * 0.9 + frame_ms * 0.1;
                    self.fps_smooth = 1000.0 / self.frame_ms_smooth.max(0.1);
                }

                self.handle_actions(event_loop);

                if !self.paused && !self.title_menu.active {
                    self.accumulator += dt;
                    while self.accumulator >= TIC_DT {
                        self.accumulator -= TIC_DT;
                        let cmd = self.input.build_tic_cmd(&self.cfg);
                        self.sim.tick(cmd);
                        self.tics_this_sec += 1;
                        let yaw = self.sim.player.angle.to_radians_f32();
                        let px = self.sim.player.x;
                        let py = self.sim.player.y;
                        for ev in self.sim.drain_audio_events() {
                            if ev.is_music {
                                self.audio.play_music_lump(&self.wad, &ev.sfx_name);
                            } else {
                                self.audio.play_sfx_spatial(&ev.sfx_name, ev.world_x, ev.world_y, px, py, yaw, ev.volume);
                            }
                        }
                        // Handle level exit transition.
                        if let Some(secret) = self.sim.exit_requested.take() {
                            let next = next_map_name(&self.wad, &self.sim.map.name, secret);
                            if let Ok(next_map) = MapData::load(&self.wad, &next) {
                                self.sim = DoomSim::new(next_map.clone(), self.skill);
                                self.sim.freelook_enabled = self.cfg.freelook;
                                self.sim.head_bob_enabled = self.cfg.head_bob;
                                if let Some(r) = self.renderer.as_mut() {
                                    r.reload_map(next_map);
                                }
                            }
                        }
                    }
                }

                if self.tps_timer.elapsed() >= Duration::from_secs(1) {
                    self.tps_display = self.tics_this_sec as f32 / self.tps_timer.elapsed().as_secs_f32();
                    self.tics_this_sec = 0;
                    self.tps_timer = Instant::now();
                }

                if self.title_menu.active {
                    self.accumulator += dt;
                    while self.accumulator >= TIC_DT {
                        self.accumulator -= TIC_DT;
                        let _ = self.input.gamepad.poll(&self.cfg);
                        self.title_menu.anim_tic += 1;
                    }
                    self.title_menu.renderer_label = self
                        .renderer
                        .as_ref()
                        .map(|r| r.mode.label().to_ascii_uppercase())
                        .unwrap_or_default();
                }

                let alpha = (self.accumulator / TIC_DT) as f32;
                let snap = self.sim.snapshot();
                let overlay = OverlayOptions {
                    show_automap: self.show_automap,
                    show_telemetry: self.show_telemetry,
                    show_subtitles: self.cfg.subtitles,
                    show_pause_menu: self.paused && !self.title_menu.active,
                    fps: self.fps_smooth,
                    frame_ms: self.frame_ms_smooth,
                    sim_tps: self.tps_display,
                    controller_summary: self.input.gamepad.prompt_summary(),
                    flash_intensity: self.cfg.flash_intensity,
                    fov_deg: self.cfg.fov_deg,
                    title_menu: if self.title_menu.active {
                        Some(self.title_menu.clone())
                    } else {
                        None
                    },
                };
                if let Some(r) = self.renderer.as_mut() {
                    if let Err(e) = r.render_window(&snap, alpha, &overlay) {
                        log::warn!("Render error: {e}");
                    }
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            if self.cursor_grabbed && !self.paused {
                self.input.on_mouse_motion(dx, dy);
            }
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}
