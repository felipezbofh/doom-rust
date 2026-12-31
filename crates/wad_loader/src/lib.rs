//! `wad_loader` — pure-Rust Doom IWAD/PWAD archive reader and asset decoders.

pub mod audio_lumps;
pub mod graphics;
pub mod map;
pub mod palette;
pub mod wad;

pub use audio_lumps::{load_all_sfx, load_genmidi, load_mus, GenMidiInstrument, MusicFormat, MusTrack, SfxSample};
pub use graphics::{AssetBank, FlatImage, Patch, SpriteStore, TextureImage};
pub use map::{
    linedef_flags, MapData, MapLinedef, MapNode, MapSector, MapSeg, MapSidedef, MapSubsector,
    MapThing, MapVertex, NF_SUBSECTOR, NO_SIDEDEF,
};
pub use palette::{ColorMap, PlayPal, COLORMAP_LEVELS, NUM_PALETTES, PALETTE_LEN};
pub use wad::{discover_iwad, GameMode, LumpEntry, WadArchive, WadError, WadKind, WadResult};
