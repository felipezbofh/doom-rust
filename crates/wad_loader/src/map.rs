//! Doom map lump parser (`THINGS`, `LINEDEFS`, `SIDEDEFS`, `VERTEXES`, `SEGS`,
//! `SSECTORS`, `NODES`, `SECTORS`).

use serde::{Deserialize, Serialize};

use crate::wad::{name_from_str, name_to_string, normalize_name, WadArchive, WadError, WadResult};

pub mod linedef_flags {
    pub const BLOCKING: u16 = 0x0001;
    pub const BLOCK_MONSTERS: u16 = 0x0002;
    pub const TWO_SIDED: u16 = 0x0004;
    pub const DONT_PEG_TOP: u16 = 0x0008;
    pub const DONT_PEG_BOTTOM: u16 = 0x0010;
    pub const SECRET: u16 = 0x0020;
    pub const SOUND_BLOCK: u16 = 0x0040;
    pub const DONT_DRAW: u16 = 0x0080;
    pub const MAPPED: u16 = 0x0100;
}

pub const NO_SIDEDEF: u16 = 0xFFFF;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapVertex {
    pub x: i16,
    pub y: i16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapThing {
    pub x: i16,
    pub y: i16,
    pub angle_deg: i16,
    pub thing_type: u16,
    pub flags: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapLinedef {
    pub v1: u16,
    pub v2: u16,
    pub flags: u16,
    pub special: u16,
    pub tag: u16,
    pub front_sidedef: u16,
    pub back_sidedef: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapSidedef {
    pub x_offset: i16,
    pub y_offset: i16,
    pub upper_tex: String,
    pub lower_tex: String,
    pub middle_tex: String,
    pub sector: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapSector {
    pub floor_height: i16,
    pub ceiling_height: i16,
    pub floor_tex: String,
    pub ceiling_tex: String,
    pub light_level: i16,
    pub special: u16,
    pub tag: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapSeg {
    pub v1: u16,
    pub v2: u16,
    pub angle: i16,
    pub linedef: u16,
    pub direction: i16,
    pub offset: i16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapSubsector {
    pub num_segs: u16,
    pub first_seg: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapNode {
    pub x: i16,
    pub y: i16,
    pub dx: i16,
    pub dy: i16,
    /// [top, bottom, left, right] for right (0) and left (1) child bboxes.
    pub bbox: [[i16; 4]; 2],
    pub children: [u16; 2],
}

pub const NF_SUBSECTOR: u16 = 0x8000;

#[derive(Clone, Debug)]
pub struct MapData {
    pub name: String,
    pub things: Vec<MapThing>,
    pub linedefs: Vec<MapLinedef>,
    pub sidedefs: Vec<MapSidedef>,
    pub vertices: Vec<MapVertex>,
    pub segs: Vec<MapSeg>,
    pub subsectors: Vec<MapSubsector>,
    pub nodes: Vec<MapNode>,
    pub sectors: Vec<MapSector>,
}

fn read_i16(b: &[u8], off: usize) -> i16 {
    i16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}

fn read_tex_name(b: &[u8], off: usize) -> String {
    name_to_string(&normalize_name(&b[off..off + 8]))
}

impl MapData {
    pub fn load(wad: &WadArchive, map_name: &str) -> WadResult<Self> {
        let target = name_from_str(map_name);
        let lumps = wad.lumps();
        let marker_idx = lumps
            .iter()
            .position(|l| l.name == target)
            .ok_or_else(|| WadError::MissingLump(map_name.to_ascii_uppercase()))?;

        let lump_after = |offset: usize, expected: &str| -> WadResult<&[u8]> {
            let idx = marker_idx + offset;
            let entry = lumps.get(idx).ok_or_else(|| WadError::MalformedLump {
                name: map_name.into(),
                reason: format!("missing lump {expected}"),
            })?;
            if entry.name != name_from_str(expected) {
                return Err(WadError::MalformedLump {
                    name: map_name.into(),
                    reason: format!("expected {expected}, found {}", entry.name_str()),
                });
            }
            wad.lump_bytes_by_index(idx).ok_or_else(|| WadError::LumpOutOfBounds(expected.into()))
        };

        let things_raw = lump_after(1, "THINGS")?;
        let linedefs_raw = lump_after(2, "LINEDEFS")?;
        let sidedefs_raw = lump_after(3, "SIDEDEFS")?;
        let vertexes_raw = lump_after(4, "VERTEXES")?;
        let segs_raw = lump_after(5, "SEGS")?;
        let ssectors_raw = lump_after(6, "SSECTORS")?;
        let nodes_raw = lump_after(7, "NODES")?;
        let sectors_raw = lump_after(8, "SECTORS")?;

        let mut things = Vec::with_capacity(things_raw.len() / 10);
        for chunk in things_raw.chunks_exact(10) {
            things.push(MapThing {
                x: read_i16(chunk, 0),
                y: read_i16(chunk, 2),
                angle_deg: read_i16(chunk, 4),
                thing_type: read_u16(chunk, 6),
                flags: read_u16(chunk, 8),
            });
        }

        let mut linedefs = Vec::with_capacity(linedefs_raw.len() / 14);
        for chunk in linedefs_raw.chunks_exact(14) {
            linedefs.push(MapLinedef {
                v1: read_u16(chunk, 0),
                v2: read_u16(chunk, 2),
                flags: read_u16(chunk, 4),
                special: read_u16(chunk, 6),
                tag: read_u16(chunk, 8),
                front_sidedef: read_u16(chunk, 10),
                back_sidedef: read_u16(chunk, 12),
            });
        }

        let mut sidedefs = Vec::with_capacity(sidedefs_raw.len() / 30);
        for chunk in sidedefs_raw.chunks_exact(30) {
            sidedefs.push(MapSidedef {
                x_offset: read_i16(chunk, 0),
                y_offset: read_i16(chunk, 2),
                upper_tex: read_tex_name(chunk, 4),
                lower_tex: read_tex_name(chunk, 12),
                middle_tex: read_tex_name(chunk, 20),
                sector: read_u16(chunk, 28),
            });
        }

        let mut vertices = Vec::with_capacity(vertexes_raw.len() / 4);
        for chunk in vertexes_raw.chunks_exact(4) {
            vertices.push(MapVertex {
                x: read_i16(chunk, 0),
                y: read_i16(chunk, 2),
            });
        }

        let mut segs = Vec::with_capacity(segs_raw.len() / 12);
        for chunk in segs_raw.chunks_exact(12) {
            segs.push(MapSeg {
                v1: read_u16(chunk, 0),
                v2: read_u16(chunk, 2),
                angle: read_i16(chunk, 4),
                linedef: read_u16(chunk, 6),
                direction: read_i16(chunk, 8),
                offset: read_i16(chunk, 10),
            });
        }

        let mut subsectors = Vec::with_capacity(ssectors_raw.len() / 4);
        for chunk in ssectors_raw.chunks_exact(4) {
            subsectors.push(MapSubsector {
                num_segs: read_u16(chunk, 0),
                first_seg: read_u16(chunk, 2),
            });
        }

        let mut nodes = Vec::with_capacity(nodes_raw.len() / 28);
        for chunk in nodes_raw.chunks_exact(28) {
            nodes.push(MapNode {
                x: read_i16(chunk, 0),
                y: read_i16(chunk, 2),
                dx: read_i16(chunk, 4),
                dy: read_i16(chunk, 6),
                bbox: [
                    [
                        read_i16(chunk, 8),
                        read_i16(chunk, 10),
                        read_i16(chunk, 12),
                        read_i16(chunk, 14),
                    ],
                    [
                        read_i16(chunk, 16),
                        read_i16(chunk, 18),
                        read_i16(chunk, 20),
                        read_i16(chunk, 22),
                    ],
                ],
                children: [read_u16(chunk, 24), read_u16(chunk, 26)],
            });
        }

        let mut sectors = Vec::with_capacity(sectors_raw.len() / 26);
        for chunk in sectors_raw.chunks_exact(26) {
            sectors.push(MapSector {
                floor_height: read_i16(chunk, 0),
                ceiling_height: read_i16(chunk, 2),
                floor_tex: read_tex_name(chunk, 4),
                ceiling_tex: read_tex_name(chunk, 12),
                light_level: read_i16(chunk, 20),
                special: read_u16(chunk, 22),
                tag: read_u16(chunk, 24),
            });
        }

        Ok(Self {
            name: map_name.to_ascii_uppercase(),
            things,
            linedefs,
            sidedefs,
            vertices,
            segs,
            subsectors,
            nodes,
            sectors,
        })
    }

    pub fn sky_patch_name(&self) -> &'static str {
        if self.name.starts_with("MAP") {
            let num: u32 = self.name[3..].parse().unwrap_or(1);
            if num <= 11 {
                "RSKY1"
            } else if num <= 20 {
                "RSKY2"
            } else {
                "RSKY3"
            }
        } else {
            match self.name.as_bytes().get(1).copied().unwrap_or(b'1') {
                b'1' => "SKY1",
                b'2' => "SKY2",
                b'3' => "SKY3",
                _ => "SKY4",
            }
        }
    }

    pub fn music_lump_name(&self) -> String {
        if self.name.starts_with("MAP") {
            let num: u32 = self.name[3..].parse().unwrap_or(1);
            match num {
                1 => "D_RUNNIN",
                2 => "D_STALKS",
                3 => "D_COUNTD",
                4 => "D_BETWEE",
                5 => "D_DOOM",
                6 => "D_THE_DA",
                7 => "D_SHAWN",
                8 => "D_DDTBLU",
                9 => "D_IN_CIT",
                10 => "D_DEAD",
                11 => "D_STLKS2",
                _ => "D_RUNNIN",
            }
            .into()
        } else {
            format!("D_{}", self.name)
        }
    }
}
