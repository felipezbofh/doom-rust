//! `doom_sim` — headless, deterministic 35 Hz Doom simulation engine.
//!
//! Strictly zero GPU, windowing, audio, or gamepad dependencies.

pub mod bsp;
pub mod defs;
pub mod fixed;
pub mod input;
pub mod rng;
pub mod save;
pub mod soft_render;
pub mod world;

pub use defs::{lookup_thing, AmmoKind, ProjectileKind, ThingClass, ThingDef, WeaponKind, WeaponSpec};
pub use fixed::{Bam, Fixed32, FRAC_BITS, FRAC_UNIT};
pub use input::{buttons, TicCmd};
pub use rng::{DoomRng, RN_TABLE};
pub use save::{SaveEnvelope, SaveError, SAVE_MAGIC, SAVE_VERSION};
pub use soft_render::{SoftRenderer, STBAR_HEIGHT};
pub use world::{
    AudioEvent, DoomSim, Mobj, PlayerState, SectorActionKind, SectorState, SectorThinker,
    SimSavePayload, SimSnapshot, SpriteSnapshot, TIC_DT, TIC_RATE,
};
