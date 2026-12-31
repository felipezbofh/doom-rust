//! Deterministic per-tic player command (`TicCmd`), ready for replays and lockstep/rollback netcode.

use serde::{Deserialize, Serialize};

pub mod buttons {
    pub const BT_ATTACK: u8 = 1 << 0;
    pub const BT_USE: u8 = 1 << 1;
    pub const BT_RUN: u8 = 1 << 2;
    pub const BT_NEXT_WEAPON: u8 = 1 << 3;
    pub const BT_PREV_WEAPON: u8 = 1 << 4;
    pub const BT_NOCLIP: u8 = 1 << 5;
    pub const BT_GODMODE: u8 = 1 << 6;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicCmd {
    /// -50..=50 (walk ~25, run ~50).
    pub forward_move: i8,
    /// -50..=50 (positive = strafe right).
    pub side_move: i8,
    /// BAM angle delta shifted right by 16 (positive = turn left / CCW).
    pub angle_turn: i16,
    /// Optional freelook pitch delta in tenths of a degree (clamped in sim).
    pub pitch_delta: i16,
    /// Bitmask of `buttons::BT_*`.
    pub buttons: u8,
    /// `1..=9` to request weapon switch, `0` for none.
    pub weapon_impulse: u8,
}

impl TicCmd {
    #[inline]
    pub fn attack(&self) -> bool {
        (self.buttons & buttons::BT_ATTACK) != 0
    }
    #[inline]
    pub fn use_pressed(&self) -> bool {
        (self.buttons & buttons::BT_USE) != 0
    }
    #[inline]
    pub fn run(&self) -> bool {
        (self.buttons & buttons::BT_RUN) != 0
    }
}
