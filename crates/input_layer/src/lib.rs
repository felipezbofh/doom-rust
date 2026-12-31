//! `input_layer` — unified keyboard, mouse, and USB/Bluetooth gamepad input layer.

pub mod config;
pub mod gamepad;

use std::collections::HashSet;

use doom_sim::{buttons, TicCmd};
use winit::keyboard::KeyCode;

pub use config::GameConfig;
pub use gamepad::{filter_stick, ControllerKind, GamepadBackend, GamepadState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAction {
    ToggleRenderer,
    CycleFilter,
    ToggleTelemetry,
    ToggleAutomap,
    ToggleSubtitles,
    ToggleFreelook,
    QuickSave,
    QuickLoad,
    PauseMenu,
    MenuUp,
    MenuDown,
    MenuConfirm,
    MenuBack,
    RestartMap,
    Quit,
}

pub struct InputManager {
    keys: HashSet<KeyCode>,
    mouse_dx: f32,
    mouse_dy: f32,
    mouse_fire: bool,
    pending_weapon: u8,
    wheel_next: bool,
    wheel_prev: bool,
    pending_actions: Vec<UiAction>,
    pub gamepad: GamepadBackend,
    pub last_pad_state: GamepadState,
}

impl InputManager {
    pub fn new() -> Self {
        Self {
            keys: HashSet::new(),
            mouse_dx: 0.0,
            mouse_dy: 0.0,
            mouse_fire: false,
            pending_weapon: 0,
            wheel_next: false,
            wheel_prev: false,
            pending_actions: Vec::new(),
            gamepad: GamepadBackend::new(),
            last_pad_state: GamepadState::default(),
        }
    }

    pub fn on_key(&mut self, code: KeyCode, pressed: bool) {
        if pressed {
            let was_down = !self.keys.insert(code);
            if !was_down {
                match code {
                    KeyCode::F2 => self.pending_actions.push(UiAction::ToggleRenderer),
                    KeyCode::F3 => self.pending_actions.push(UiAction::CycleFilter),
                    KeyCode::F4 => self.pending_actions.push(UiAction::ToggleTelemetry),
                    KeyCode::Tab => self.pending_actions.push(UiAction::ToggleAutomap),
                    KeyCode::F5 => self.pending_actions.push(UiAction::QuickSave),
                    KeyCode::F6 => self.pending_actions.push(UiAction::ToggleSubtitles),
                    KeyCode::F7 => self.pending_actions.push(UiAction::ToggleFreelook),
                    KeyCode::F9 => self.pending_actions.push(UiAction::QuickLoad),
                    KeyCode::Escape => self.pending_actions.push(UiAction::PauseMenu),
                    KeyCode::ArrowUp | KeyCode::KeyW => self.pending_actions.push(UiAction::MenuUp),
                    KeyCode::ArrowDown | KeyCode::KeyS => self.pending_actions.push(UiAction::MenuDown),
                    KeyCode::Enter | KeyCode::Space => self.pending_actions.push(UiAction::MenuConfirm),
                    KeyCode::Backspace => self.pending_actions.push(UiAction::MenuBack),
                    KeyCode::KeyR => self.pending_actions.push(UiAction::RestartMap),
                    KeyCode::Digit1 => self.pending_weapon = 1,
                    KeyCode::Digit2 => self.pending_weapon = 2,
                    KeyCode::Digit3 => self.pending_weapon = 3,
                    KeyCode::Digit4 => self.pending_weapon = 4,
                    KeyCode::Digit5 => self.pending_weapon = 5,
                    KeyCode::Digit6 => self.pending_weapon = 6,
                    KeyCode::Digit7 => self.pending_weapon = 7,
                    _ => {}
                }
            }
        } else {
            self.keys.remove(&code);
        }
    }

    pub fn on_mouse_motion(&mut self, dx: f64, dy: f64) {
        self.mouse_dx += dx as f32;
        self.mouse_dy += dy as f32;
    }

    pub fn on_mouse_button(&mut self, left: bool, pressed: bool) {
        if left {
            self.mouse_fire = pressed;
        }
    }

    pub fn on_mouse_wheel(&mut self, delta_y: f32) {
        if delta_y > 0.1 {
            self.wheel_prev = true;
        } else if delta_y < -0.1 {
            self.wheel_next = true;
        }
    }

    pub fn drain_actions(&mut self) -> Vec<UiAction> {
        std::mem::take(&mut self.pending_actions)
    }

    pub fn build_tic_cmd(&mut self, cfg: &GameConfig) -> TicCmd {
        let pad = self.gamepad.poll(cfg);
        if pad.toggle_map_edge {
            self.pending_actions.push(UiAction::ToggleAutomap);
        }
        if pad.pause_edge {
            self.pending_actions.push(UiAction::PauseMenu);
        }
        if pad.menu_up_edge {
            self.pending_actions.push(UiAction::MenuUp);
        }
        if pad.menu_down_edge {
            self.pending_actions.push(UiAction::MenuDown);
        }
        if pad.menu_confirm_edge {
            self.pending_actions.push(UiAction::MenuConfirm);
        }
        if pad.menu_back_edge {
            self.pending_actions.push(UiAction::MenuBack);
        }
        self.last_pad_state = pad.clone();

        let mut fwd = 0.0f32;
        let mut side = 0.0f32;
        if self.keys.contains(&KeyCode::KeyW) || self.keys.contains(&KeyCode::ArrowUp) {
            fwd += 1.0;
        }
        if self.keys.contains(&KeyCode::KeyS) || self.keys.contains(&KeyCode::ArrowDown) {
            fwd -= 1.0;
        }
        if self.keys.contains(&KeyCode::KeyD) {
            side += 1.0;
        }
        if self.keys.contains(&KeyCode::KeyA) {
            side -= 1.0;
        }
        fwd = (fwd + pad.move_y).clamp(-1.0, 1.0);
        side = (side + pad.move_x).clamp(-1.0, 1.0);

        let mut turn = 0.0f32;
        if self.keys.contains(&KeyCode::ArrowLeft) {
            turn += 900.0;
        }
        if self.keys.contains(&KeyCode::ArrowRight) {
            turn -= 900.0;
        }
        turn -= self.mouse_dx * 3.8 * cfg.mouse_sensitivity;
        turn -= pad.look_x * 920.0;

        let mut pitch_delta = 0.0f32;
        if cfg.freelook {
            let inv = if cfg.invert_y { 1.0 } else { -1.0 };
            pitch_delta += self.mouse_dy * 1.4 * cfg.mouse_sensitivity * inv;
            pitch_delta += pad.look_y * 28.0;
        }

        self.mouse_dx = 0.0;
        self.mouse_dy = 0.0;

        let mut btn = 0u8;
        if self.mouse_fire
            || self.keys.contains(&KeyCode::Space)
            || self.keys.contains(&KeyCode::ControlLeft)
            || pad.fire
        {
            btn |= buttons::BT_ATTACK;
        }
        if self.keys.contains(&KeyCode::KeyE) || pad.use_pressed {
            btn |= buttons::BT_USE;
        }
        if cfg.always_run || self.keys.contains(&KeyCode::ShiftLeft) || pad.run_trigger {
            btn |= buttons::BT_RUN;
        }
        if self.wheel_next || pad.next_weapon_edge {
            btn |= buttons::BT_NEXT_WEAPON;
        }
        if self.wheel_prev || pad.prev_weapon_edge {
            btn |= buttons::BT_PREV_WEAPON;
        }
        if self.keys.contains(&KeyCode::KeyN) {
            btn |= buttons::BT_NOCLIP;
        }
        if self.keys.contains(&KeyCode::KeyG) {
            btn |= buttons::BT_GODMODE;
        }
        self.wheel_next = false;
        self.wheel_prev = false;

        let weapon_impulse = self.pending_weapon;
        self.pending_weapon = 0;

        TicCmd {
            forward_move: (fwd * 50.0).round().clamp(-50.0, 50.0) as i8,
            side_move: (side * 50.0).round().clamp(-50.0, 50.0) as i8,
            angle_turn: turn.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16,
            pitch_delta: pitch_delta.round().clamp(-200.0, 200.0) as i16,
            buttons: btn,
            weapon_impulse,
        }
    }
}

impl Default for InputManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_xbox_ps5_generic_by_vid_and_name() {
        assert_eq!(ControllerKind::detect("DualSense Wireless Controller", Some(0x054C)), ControllerKind::Ps5DualSense);
        assert_eq!(ControllerKind::detect("Xbox Wireless Controller", Some(0x045E)), ControllerKind::Xbox);
        assert_eq!(ControllerKind::detect("8BitDo Pro 2", Some(0x2DC8)), ControllerKind::Generic);
    }

    #[test]
    fn stick_deadzone_and_curve() {
        assert_eq!(filter_stick(0.05, 0.05, 0.16, 1.5), (0.0, 0.0));
        let (x, y) = filter_stick(1.0, 0.0, 0.16, 1.5);
        assert!((x - 1.0).abs() < 1e-4 && y.abs() < 1e-4);
    }

    #[test]
    fn config_toml_roundtrip() {
        let cfg = GameConfig::default();
        let s = toml::to_string(&cfg).expect("serialize");
        let parsed: GameConfig = toml::from_str(&s).expect("deserialize");
        assert_eq!(parsed.fov_deg, cfg.fov_deg);
        assert_eq!(parsed.renderer_mode, cfg.renderer_mode);
    }
}
