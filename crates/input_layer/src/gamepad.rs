//! Cross-platform USB & Bluetooth gamepad support for Xbox, PS5 DualSense, and Generic pads
//! using `gilrs 0.11` (`evdev` on Linux/Raspberry Pi, `wgi`+`xinput` on Windows, `IOKit` on macOS).

use gilrs::{Axis, Button, Event, EventType, GamepadId, Gilrs};

use crate::config::GameConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControllerKind {
    Ps5DualSense,
    Xbox,
    SwitchPro,
    Generic,
}

impl ControllerKind {
    pub fn detect(name: &str, vendor_id: Option<u16>) -> Self {
        let lower = name.to_ascii_lowercase();
        if vendor_id == Some(0x054C)
            || lower.contains("dualsense")
            || lower.contains("dualshock")
            || lower.contains("ps5")
            || lower.contains("ps4")
            || lower.contains("playstation")
        {
            Self::Ps5DualSense
        } else if vendor_id == Some(0x045E)
            || lower.contains("xbox")
            || lower.contains("xinput")
            || lower.contains("microsoft")
        {
            Self::Xbox
        } else if vendor_id == Some(0x057E) || lower.contains("switch") || lower.contains("pro controller") {
            Self::SwitchPro
        } else {
            Self::Generic
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ps5DualSense => "PS5 DualSense",
            Self::Xbox => "Xbox",
            Self::SwitchPro => "Switch Pro",
            Self::Generic => "Generic HID",
        }
    }

    /// Dynamic button prompt bar text for HUD overlay.
    pub fn prompt_glyphs(self) -> &'static str {
        match self {
            Self::Ps5DualSense => "PS5: [L-STK] MOVE  [R-STK] TURN  [R2] FIRE  [X] USE  [L1/R1] WEAPON  [TOUCH/OPTIONS] MAP/PAUSE",
            Self::Xbox => "XBOX: [LS] MOVE  [RS] TURN  [RT] FIRE  [A] USE  [LB/RB] WEAPON  [VIEW/MENU] MAP/PAUSE",
            Self::SwitchPro => "SWITCH: [LS] MOVE  [RS] TURN  [ZR] FIRE  [B] USE  [L/R] WEAPON  [-/+] MAP/PAUSE",
            Self::Generic => "PAD: [L-STK] MOVE  [R-STK] TURN  [R2] FIRE  [SOUTH] USE  [L1/R1] WEAPON  [SEL/START] MAP/PAUSE",
        }
    }
}

/// Apply radial deadzone and power sensitivity curve to a 2D analog stick.
pub fn filter_stick(raw_x: f32, raw_y: f32, deadzone: f32, curve: f32) -> (f32, f32) {
    let mag = (raw_x * raw_x + raw_y * raw_y).sqrt();
    if mag <= deadzone {
        return (0.0, 0.0);
    }
    let norm = ((mag - deadzone) / (1.0 - deadzone).max(0.01)).clamp(0.0, 1.0);
    let shaped = norm.powf(curve.max(0.5));
    let scale = shaped / mag;
    (raw_x * scale, raw_y * scale)
}

#[derive(Clone, Debug, Default)]
pub struct GamepadState {
    pub connected: bool,
    pub name: String,
    pub kind: Option<ControllerKind>,
    pub move_x: f32,
    pub move_y: f32,
    pub look_x: f32,
    pub look_y: f32,
    pub fire: bool,
    pub run_trigger: bool,
    pub use_pressed: bool,
    pub next_weapon_edge: bool,
    pub prev_weapon_edge: bool,
    pub toggle_map_edge: bool,
    pub pause_edge: bool,
    pub menu_up_edge: bool,
    pub menu_down_edge: bool,
    pub menu_confirm_edge: bool,
    pub menu_back_edge: bool,
}

pub struct GamepadBackend {
    gilrs: Option<Gilrs>,
    active_id: Option<GamepadId>,
    prev_r1: bool,
    prev_l1: bool,
    prev_select: bool,
    prev_start: bool,
    prev_up: bool,
    prev_down: bool,
    prev_south: bool,
    prev_east: bool,
}

impl GamepadBackend {
    pub fn new() -> Self {
        let gilrs = match Gilrs::new() {
            Ok(g) => {
                for (id, gp) in g.gamepads() {
                    let kind = ControllerKind::detect(gp.name(), gp.vendor_id());
                    log::info!("Gamepad connected: {} ({}) [id={id}]", gp.name(), kind.label());
                }
                Some(g)
            }
            Err(e) => {
                log::warn!("Gamepad backend unavailable (non-fatal): {e}");
                None
            }
        };
        let active_id = gilrs
            .as_ref()
            .and_then(|g| g.gamepads().next().map(|(id, _)| id));
        Self {
            gilrs,
            active_id,
            prev_r1: false,
            prev_l1: false,
            prev_select: false,
            prev_start: false,
            prev_up: false,
            prev_down: false,
            prev_south: false,
            prev_east: false,
        }
    }

    pub fn poll(&mut self, cfg: &GameConfig) -> GamepadState {
        let mut out = GamepadState::default();
        let Some(gilrs) = self.gilrs.as_mut() else {
            return out;
        };

        // Drain all queued Bluetooth/USB events cleanly without stalling sim loop.
        while let Some(Event { id, event, .. }) = gilrs.next_event() {
            match event {
                EventType::Connected => {
                    let gp = gilrs.gamepad(id);
                    let kind = ControllerKind::detect(gp.name(), gp.vendor_id());
                    log::info!("Gamepad hot-plugged: {} ({})", gp.name(), kind.label());
                    self.active_id = Some(id);
                }
                EventType::Disconnected => {
                    log::info!("Gamepad disconnected: {id}");
                    if self.active_id == Some(id) {
                        self.active_id = gilrs.gamepads().next().map(|(gid, _)| gid);
                    }
                }
                _ => {
                    if self.active_id.is_none() {
                        self.active_id = Some(id);
                    }
                }
            }
        }

        let Some(id) = self.active_id else {
            return out;
        };
        let gp = gilrs.gamepad(id);
        if !gp.is_connected() {
            return out;
        }

        let kind = ControllerKind::detect(gp.name(), gp.vendor_id());
        out.connected = true;
        out.name = gp.name().to_string();
        out.kind = Some(kind);

        let ls_x = gp.value(Axis::LeftStickX);
        let ls_y = gp.value(Axis::LeftStickY);
        let (mx, my) = filter_stick(ls_x, ls_y, cfg.left_deadzone, 1.15);

        let dpad_x = (gp.is_pressed(Button::DPadRight) as i8 - gp.is_pressed(Button::DPadLeft) as i8) as f32;
        let dpad_y = (gp.is_pressed(Button::DPadUp) as i8 - gp.is_pressed(Button::DPadDown) as i8) as f32;
        out.move_x = (mx + dpad_x).clamp(-1.0, 1.0);
        out.move_y = (my + dpad_y).clamp(-1.0, 1.0);

        let rs_x = gp.value(Axis::RightStickX);
        let rs_y = gp.value(Axis::RightStickY);
        let (lx, ly) = filter_stick(rs_x, rs_y, cfg.right_deadzone, cfg.look_curve);
        out.look_x = lx * cfg.look_sensitivity;
        out.look_y = ly * cfg.look_sensitivity * if cfg.invert_y { -1.0 } else { 1.0 };

        let rt = gp.button_data(Button::RightTrigger2).map(|d| d.value()).unwrap_or(0.0);
        let lt = gp.button_data(Button::LeftTrigger2).map(|d| d.value()).unwrap_or(0.0);
        out.fire = rt >= cfg.trigger_threshold || gp.is_pressed(Button::RightTrigger2) || gp.is_pressed(Button::West);
        out.run_trigger = lt >= cfg.trigger_threshold || gp.is_pressed(Button::LeftTrigger2) || gp.is_pressed(Button::LeftThumb);
        out.use_pressed = gp.is_pressed(Button::South);

        let r1 = gp.is_pressed(Button::RightTrigger);
        let l1 = gp.is_pressed(Button::LeftTrigger);
        let sel = gp.is_pressed(Button::Select);
        let start = gp.is_pressed(Button::Start);
        let d_up = gp.is_pressed(Button::DPadUp);
        let d_down = gp.is_pressed(Button::DPadDown);
        let south = gp.is_pressed(Button::South);
        let east = gp.is_pressed(Button::East);

        out.next_weapon_edge = r1 && !self.prev_r1;
        out.prev_weapon_edge = l1 && !self.prev_l1;
        out.toggle_map_edge = sel && !self.prev_select;
        out.pause_edge = start && !self.prev_start;
        out.menu_up_edge = d_up && !self.prev_up;
        out.menu_down_edge = d_down && !self.prev_down;
        out.menu_confirm_edge = (south && !self.prev_south) || (start && !self.prev_start);
        out.menu_back_edge = east && !self.prev_east;

        self.prev_r1 = r1;
        self.prev_l1 = l1;
        self.prev_select = sel;
        self.prev_start = start;
        self.prev_up = d_up;
        self.prev_down = d_down;
        self.prev_south = south;
        self.prev_east = east;

        out
    }

    pub fn prompt_summary(&self) -> Option<String> {
        let g = self.gilrs.as_ref()?;
        let id = self.active_id?;
        let gp = g.gamepad(id);
        if !gp.is_connected() {
            return None;
        }
        let kind = ControllerKind::detect(gp.name(), gp.vendor_id());
        Some(kind.prompt_glyphs().to_string())
    }
}

impl Default for GamepadBackend {
    fn default() -> Self {
        Self::new()
    }
}
