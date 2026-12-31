//! Level mesh builder converting Doom sectors & linedefs into GPU-ready vertex buffers.
//! Tracks per-sector vertex ranges so moving doors/lifts update in-place via `queue.write_buffer`.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use wad_loader::{linedef_flags, MapData, NO_SIDEDEF};

use crate::atlas::{AtlasRegion, BuiltAtlases};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct WorldVertex {
    /// World position `(x, z_height, -y)` in right-handed Y-up coordinates.
    pub pos: [f32; 3],
    /// Local repeating UV in texture space (0..repeat).
    pub uv: [f32; 2],
    /// Atlas UV rectangle `[u0, v0, u1, v1]`.
    pub atlas_rect: [f32; 4],
    /// Normalized light level `0.0..=1.0`.
    pub light: f32,
    /// `0.0` = opaque, `1.0` = alpha-tested cutout/sprite, `2.0` = panoramic sky.
    pub flags: f32,
    /// Directional fake-contrast multiplier (`0.9..=1.1`).
    pub contrast: f32,
}

impl WorldVertex {
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<WorldVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 20,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 36,
                shader_location: 3,
                format: wgpu::VertexFormat::Float32,
            },
            wgpu::VertexAttribute {
                offset: 40,
                shader_location: 4,
                format: wgpu::VertexFormat::Float32,
            },
            wgpu::VertexAttribute {
                offset: 44,
                shader_location: 5,
                format: wgpu::VertexFormat::Float32,
            },
        ],
    };
}

/// Convert Doom `(x, y, z_up)` to right-handed GPU `(x, z_up, -y)`.
#[inline]
pub fn doom_to_gpu(x: f32, y: f32, z: f32) -> [f32; 3] {
    [x, z, -y]
}

#[derive(Clone, Debug)]
struct WallQuadSpec {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    front_sec: usize,
    back_sec: Option<usize>,
    role: WallRole,
    region: AtlasRegion,
    x_off: f32,
    y_off: f32,
    dont_peg_top: bool,
    dont_peg_bottom: bool,
    is_sky: bool,
    contrast: f32,
    vertex_start: usize,
}

#[derive(Clone, Copy, Debug)]
enum WallRole {
    Mid,
    Upper,
    Lower,
    MaskedMid,
}

#[derive(Clone, Debug)]
struct PlaneRange {
    sector: usize,
    is_ceiling: bool,
    start: usize,
    count: usize,
}

pub struct LevelGeometry {
    pub vertices: Vec<WorldVertex>,
    wall_specs: Vec<WallQuadSpec>,
    plane_ranges: Vec<PlaneRange>,
}

impl LevelGeometry {
    pub fn build(map: &MapData, atlases: &BuiltAtlases) -> Self {
        let mut vertices: Vec<WorldVertex> = Vec::with_capacity(map.linedefs.len() * 24);
        let mut wall_specs: Vec<WallQuadSpec> = Vec::new();
        let mut plane_ranges: Vec<PlaneRange> = Vec::new();

        let floors: Vec<f32> = map.sectors.iter().map(|s| s.floor_height as f32).collect();
        let ceils: Vec<f32> = map.sectors.iter().map(|s| s.ceiling_height as f32).collect();
        let lights: Vec<i16> = map.sectors.iter().map(|s| s.light_level).collect();

        // Build all wall quads.
        for ld in &map.linedefs {
            if ld.front_sidedef == NO_SIDEDEF {
                continue;
            }
            let v1 = &map.vertices[ld.v1 as usize];
            let v2 = &map.vertices[ld.v2 as usize];
            let (x1, y1) = (v1.x as f32, v1.y as f32);
            let (x2, y2) = (v2.x as f32, v2.y as f32);
            let dx = x2 - x1;
            let dy = y2 - y1;
            let contrast = if dy.abs() < 0.5 {
                1.08 // E/W slightly brighter
            } else if dx.abs() < 0.5 {
                0.88 // N/S slightly darker
            } else {
                1.0
            };

            let dont_peg_top = (ld.flags & linedef_flags::DONT_PEG_TOP) != 0;
            let dont_peg_bottom = (ld.flags & linedef_flags::DONT_PEG_BOTTOM) != 0;
            let two_sided = (ld.flags & linedef_flags::TWO_SIDED) != 0 && ld.back_sidedef != NO_SIDEDEF;
            let f_sd = &map.sidedefs[ld.front_sidedef as usize];
            let f_sec = f_sd.sector as usize;

            if !two_sided {
                let reg = atlases
                    .walls
                    .get(&f_sd.middle_tex)
                    .copied()
                    .unwrap_or(atlases.fallback_region);
                let start = vertices.len();
                vertices.resize(start + 6, zero_vert());
                let spec = WallQuadSpec {
                    x1, y1, x2, y2,
                    front_sec: f_sec,
                    back_sec: None,
                    role: WallRole::Mid,
                    region: reg,
                    x_off: f_sd.x_offset as f32,
                    y_off: f_sd.y_offset as f32,
                    dont_peg_top,
                    dont_peg_bottom,
                    is_sky: false,
                    contrast,
                    vertex_start: start,
                };
                write_wall_quad(&mut vertices, &spec, &floors, &ceils, &lights);
                wall_specs.push(spec);
            } else {
                let b_sd = &map.sidedefs[ld.back_sidedef as usize];
                let b_sec = b_sd.sector as usize;
                let both_sky = map.sectors[f_sec].ceiling_tex == "F_SKY1"
                    && map.sectors[b_sec].ceiling_tex == "F_SKY1";

                // Push front & back upper/lower quads (dynamic sectors can expose them at runtime).
                for (sd, a, b, sx1, sy1, sx2, sy2) in [
                    (f_sd, f_sec, b_sec, x1, y1, x2, y2),
                    (b_sd, b_sec, f_sec, x2, y2, x1, y1),
                ] {
                    let is_sky_upper = map.sectors[a].ceiling_tex == "F_SKY1" && !both_sky;
                    if !both_sky && (sd.upper_tex != "-" || is_sky_upper || ceils[a] > ceils[b] || map.sectors[b].tag != 0) {
                        let reg = atlases
                            .walls
                            .get(&sd.upper_tex)
                            .copied()
                            .unwrap_or(atlases.fallback_region);
                        let start = vertices.len();
                        vertices.resize(start + 6, zero_vert());
                        let spec = WallQuadSpec {
                            x1: sx1, y1: sy1, x2: sx2, y2: sy2,
                            front_sec: a,
                            back_sec: Some(b),
                            role: WallRole::Upper,
                            region: reg,
                            x_off: sd.x_offset as f32,
                            y_off: sd.y_offset as f32,
                            dont_peg_top,
                            dont_peg_bottom,
                            is_sky: false,
                            contrast,
                            vertex_start: start,
                        };
                        write_wall_quad(&mut vertices, &spec, &floors, &ceils, &lights);
                        wall_specs.push(spec);
                    }

                    if sd.lower_tex != "-" || floors[b] > floors[a] || map.sectors[b].tag != 0 {
                        let reg = atlases
                            .walls
                            .get(&sd.lower_tex)
                            .copied()
                            .unwrap_or(atlases.fallback_region);
                        let start = vertices.len();
                        vertices.resize(start + 6, zero_vert());
                        let spec = WallQuadSpec {
                            x1: sx1, y1: sy1, x2: sx2, y2: sy2,
                            front_sec: a,
                            back_sec: Some(b),
                            role: WallRole::Lower,
                            region: reg,
                            x_off: sd.x_offset as f32,
                            y_off: sd.y_offset as f32,
                            dont_peg_top,
                            dont_peg_bottom,
                            is_sky: false,
                            contrast,
                            vertex_start: start,
                        };
                        write_wall_quad(&mut vertices, &spec, &floors, &ceils, &lights);
                        wall_specs.push(spec);
                    }

                    if sd.middle_tex != "-" && !sd.middle_tex.is_empty() {
                        if let Some(&reg) = atlases.walls.get(&sd.middle_tex) {
                            let start = vertices.len();
                            vertices.resize(start + 6, zero_vert());
                            let spec = WallQuadSpec {
                                x1: sx1, y1: sy1, x2: sx2, y2: sy2,
                                front_sec: a,
                                back_sec: Some(b),
                                role: WallRole::MaskedMid,
                                region: reg,
                                x_off: sd.x_offset as f32,
                                y_off: sd.y_offset as f32,
                                dont_peg_top,
                                dont_peg_bottom,
                                is_sky: false,
                                contrast,
                                vertex_start: start,
                            };
                            write_wall_quad(&mut vertices, &spec, &floors, &ceils, &lights);
                            wall_specs.push(spec);
                        }
                    }
                }
            }
        }

        // Build sector floors & ceilings by reconstructing closed edge loops and triangulating with earcutr.
        let mut sector_edges: Vec<Vec<(u16, u16)>> = vec![Vec::new(); map.sectors.len()];
        for ld in &map.linedefs {
            if ld.front_sidedef == NO_SIDEDEF {
                continue;
            }
            let f_sec = map.sidedefs[ld.front_sidedef as usize].sector as usize;
            let b_sec_opt = if (ld.flags & linedef_flags::TWO_SIDED) != 0 && ld.back_sidedef != NO_SIDEDEF {
                Some(map.sidedefs[ld.back_sidedef as usize].sector as usize)
            } else {
                None
            };
            // Skip self-referencing linedefs.
            if b_sec_opt == Some(f_sec) {
                continue;
            }
            sector_edges[f_sec].push((ld.v1, ld.v2));
            if let Some(b_sec) = b_sec_opt {
                sector_edges[b_sec].push((ld.v2, ld.v1));
            }
        }

        for sec_idx in 0..map.sectors.len() {
            let tris = triangulate_sector(&sector_edges[sec_idx], &map.vertices);
            if tris.is_empty() {
                continue;
            }
            let sec = &map.sectors[sec_idx];
            let light = (sec.light_level.clamp(0, 255) as f32) / 255.0;

            // Floor triangles (facing +Y up).
            let f_reg = atlases
                .flats
                .get(&sec.floor_tex)
                .copied()
                .unwrap_or(atlases.fallback_region);
            let f_start = vertices.len();
            for tri in &tris {
                let p = [
                    [map.vertices[tri[0]].x as f32, map.vertices[tri[0]].y as f32],
                    [map.vertices[tri[1]].x as f32, map.vertices[tri[1]].y as f32],
                    [map.vertices[tri[2]].x as f32, map.vertices[tri[2]].y as f32],
                ];
                // Ensure CCW in Doom XY (which gives +Y normal in (x, z, -y)).
                let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
                let order = if area >= 0.0 { [0, 1, 2] } else { [0, 2, 1] };
                for &k in &order {
                    let [wx, wy] = p[k];
                    vertices.push(WorldVertex {
                        pos: doom_to_gpu(wx, wy, sec.floor_height as f32),
                        uv: [wx / 64.0, -wy / 64.0],
                        atlas_rect: [f_reg.u0, f_reg.v0, f_reg.u1, f_reg.v1],
                        light,
                        flags: 0.0,
                        contrast: 1.0,
                    });
                }
            }
            plane_ranges.push(PlaneRange {
                sector: sec_idx,
                is_ceiling: false,
                start: f_start,
                count: vertices.len() - f_start,
            });

            // Ceiling triangles (facing -Y down).
            let is_sky = sec.ceiling_tex == "F_SKY1";
            let c_reg = atlases
                .flats
                .get(&sec.ceiling_tex)
                .copied()
                .unwrap_or(atlases.fallback_region);
            let c_start = vertices.len();
            for tri in &tris {
                let p = [
                    [map.vertices[tri[0]].x as f32, map.vertices[tri[0]].y as f32],
                    [map.vertices[tri[1]].x as f32, map.vertices[tri[1]].y as f32],
                    [map.vertices[tri[2]].x as f32, map.vertices[tri[2]].y as f32],
                ];
                let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
                let order = if area >= 0.0 { [0, 2, 1] } else { [0, 1, 2] };
                for &k in &order {
                    let [wx, wy] = p[k];
                    vertices.push(WorldVertex {
                        pos: doom_to_gpu(wx, wy, sec.ceiling_height as f32),
                        uv: [wx / 64.0, -wy / 64.0],
                        atlas_rect: [c_reg.u0, c_reg.v0, c_reg.u1, c_reg.v1],
                        light: if is_sky { 1.0 } else { light },
                        flags: if is_sky { 2.0 } else { 0.0 },
                        contrast: 1.0,
                    });
                }
            }
            plane_ranges.push(PlaneRange {
                sector: sec_idx,
                is_ceiling: true,
                start: c_start,
                count: vertices.len() - c_start,
            });
        }

        Self {
            vertices,
            wall_specs,
            plane_ranges,
        }
    }

    /// Update dynamic sector heights & lighting in-place; returns `true` if any vertex changed.
    pub fn sync_dynamic_sectors(
        &mut self,
        floors: &[f32],
        ceils: &[f32],
        lights: &[i16],
        dirty_sectors: &[usize],
    ) -> bool {
        if dirty_sectors.is_empty() {
            return false;
        }
        let dirty_set: std::collections::HashSet<usize> = dirty_sectors.iter().copied().collect();
        for spec in &self.wall_specs {
            if dirty_set.contains(&spec.front_sec)
                || spec.back_sec.map_or(false, |b| dirty_set.contains(&b))
            {
                write_wall_quad(&mut self.vertices, spec, floors, ceils, lights);
            }
        }
        for pr in &self.plane_ranges {
            if !dirty_set.contains(&pr.sector) {
                continue;
            }
            let z = if pr.is_ceiling {
                ceils[pr.sector]
            } else {
                floors[pr.sector]
            };
            let light = (lights[pr.sector].clamp(0, 255) as f32) / 255.0;
            for v in &mut self.vertices[pr.start..pr.start + pr.count] {
                v.pos[1] = z;
                if v.flags < 1.5 {
                    v.light = light;
                }
            }
        }
        true
    }
}

fn zero_vert() -> WorldVertex {
    WorldVertex {
        pos: [0.0; 3],
        uv: [0.0; 2],
        atlas_rect: [0.0; 4],
        light: 1.0,
        flags: 0.0,
        contrast: 1.0,
    }
}

fn write_wall_quad(
    vertices: &mut [WorldVertex],
    spec: &WallQuadSpec,
    floors: &[f32],
    ceils: &[f32],
    lights: &[i16],
) {
    let f_floor = floors[spec.front_sec];
    let f_ceil = ceils[spec.front_sec];
    let light = (lights[spec.front_sec].clamp(0, 255) as f32) / 255.0;

    let (z_bot, z_top, flags) = match spec.role {
        WallRole::Mid => (f_floor, f_ceil, 0.0),
        WallRole::Upper => {
            let b_ceil = ceils[spec.back_sec.unwrap()];
            if f_ceil <= b_ceil {
                // Degenerate hidden quad.
                for v in &mut vertices[spec.vertex_start..spec.vertex_start + 6] {
                    *v = zero_vert();
                }
                return;
            }
            (b_ceil, f_ceil, if spec.is_sky { 2.0 } else { 0.0 })
        }
        WallRole::Lower => {
            let b_floor = floors[spec.back_sec.unwrap()];
            if b_floor <= f_floor {
                for v in &mut vertices[spec.vertex_start..spec.vertex_start + 6] {
                    *v = zero_vert();
                }
                return;
            }
            (f_floor, b_floor, 0.0)
        }
        WallRole::MaskedMid => {
            let b = spec.back_sec.unwrap();
            let lo = f_floor.max(floors[b]);
            let hi = f_ceil.min(ceils[b]);
            if hi <= lo {
                for v in &mut vertices[spec.vertex_start..spec.vertex_start + 6] {
                    *v = zero_vert();
                }
                return;
            }
            (lo, hi, if spec.region.has_alpha { 1.0 } else { 0.0 })
        }
    };

    let tw = spec.region.width.max(1) as f32;
    let th = spec.region.height.max(1) as f32;
    let len = ((spec.x2 - spec.x1).powi(2) + (spec.y2 - spec.y1).powi(2)).sqrt();
    let u0 = spec.x_off / tw;
    let u1 = (spec.x_off + len) / tw;
    let h = z_top - z_bot;
    let (v0, v1) = match spec.role {
        WallRole::Upper if !spec.dont_peg_top => ((spec.y_off - h) / th, spec.y_off / th),
        WallRole::Lower if spec.dont_peg_bottom => ((f_ceil - z_top + spec.y_off) / th, (f_ceil - z_bot + spec.y_off) / th),
        WallRole::Mid if spec.dont_peg_bottom => ((spec.y_off - h) / th, spec.y_off / th),
        _ => (spec.y_off / th, (spec.y_off + h) / th),
    };

    let rect = [spec.region.u0, spec.region.v0, spec.region.u1, spec.region.v1];
    let p_bl = doom_to_gpu(spec.x1, spec.y1, z_bot);
    let p_br = doom_to_gpu(spec.x2, spec.y2, z_bot);
    let p_tr = doom_to_gpu(spec.x2, spec.y2, z_top);
    let p_tl = doom_to_gpu(spec.x1, spec.y1, z_top);

    let out = &mut vertices[spec.vertex_start..spec.vertex_start + 6];
    out[0] = WorldVertex { pos: p_bl, uv: [u0, v1], atlas_rect: rect, light, flags, contrast: spec.contrast };
    out[1] = WorldVertex { pos: p_br, uv: [u1, v1], atlas_rect: rect, light, flags, contrast: spec.contrast };
    out[2] = WorldVertex { pos: p_tr, uv: [u1, v0], atlas_rect: rect, light, flags, contrast: spec.contrast };
    out[3] = WorldVertex { pos: p_bl, uv: [u0, v1], atlas_rect: rect, light, flags, contrast: spec.contrast };
    out[4] = WorldVertex { pos: p_tr, uv: [u1, v0], atlas_rect: rect, light, flags, contrast: spec.contrast };
    out[5] = WorldVertex { pos: p_tl, uv: [u0, v0], atlas_rect: rect, light, flags, contrast: spec.contrast };
}

fn triangulate_sector(edges: &[(u16, u16)], vertices: &[wad_loader::MapVertex]) -> Vec<[usize; 3]> {
    if edges.len() < 3 {
        return Vec::new();
    }

    // Group edges into closed vertex loops using adjacency map.
    let mut adj: HashMap<u16, Vec<u16>> = HashMap::new();
    let mut unused = vec![true; edges.len()];
    let mut edge_by_start: HashMap<u16, Vec<usize>> = HashMap::new();
    for (idx, &(a, b)) in edges.iter().enumerate() {
        if a == b {
            unused[idx] = false;
            continue;
        }
        adj.entry(a).or_default().push(b);
        edge_by_start.entry(a).or_default().push(idx);
    }

    let mut loops: Vec<Vec<u16>> = Vec::new();
    for start_idx in 0..edges.len() {
        if !unused[start_idx] {
            continue;
        }
        unused[start_idx] = false;
        let (s, mut cur) = edges[start_idx];
        let mut ring = vec![s, cur];
        let mut guard = 0;
        while cur != s && guard < edges.len() + 2 {
            guard += 1;
            let mut next_edge = None;
            if let Some(cands) = edge_by_start.get(&cur) {
                for &ei in cands {
                    if unused[ei] {
                        next_edge = Some(ei);
                        break;
                    }
                }
            }
            let Some(ei) = next_edge else {
                break;
            };
            unused[ei] = false;
            cur = edges[ei].1;
            if cur != s {
                ring.push(cur);
            }
        }
        if ring.len() >= 3 {
            loops.push(ring);
        }
    }

    if loops.is_empty() {
        return Vec::new();
    }

    // Compute signed area and sort descending by absolute area.
    let signed_area = |ring: &[u16]| -> f64 {
        let mut a = 0.0f64;
        for i in 0..ring.len() {
            let p1 = &vertices[ring[i] as usize];
            let p2 = &vertices[ring[(i + 1) % ring.len()] as usize];
            a += p1.x as f64 * p2.y as f64 - p2.x as f64 * p1.y as f64;
        }
        a * 0.5
    };

    let point_in_poly = |px: f64, py: f64, ring: &[u16]| -> bool {
        let mut inside = false;
        let n = ring.len();
        let mut j = n - 1;
        for i in 0..n {
            let vi = &vertices[ring[i] as usize];
            let vj = &vertices[ring[j] as usize];
            let (xi, yi) = (vi.x as f64, vi.y as f64);
            let (xj, yj) = (vj.x as f64, vj.y as f64);
            let intersect = ((yi > py) != (yj > py))
                && (px < (xj - xi) * (py - yi) / ((yj - yi) + 1e-12) + xi);
            if intersect {
                inside = !inside;
            }
            j = i;
        }
        inside
    };

    let mut infos: Vec<(usize, f64)> = loops
        .iter()
        .enumerate()
        .map(|(i, r)| (i, signed_area(r).abs()))
        .collect();
    infos.sort_by(|a, b| b.1.total_cmp(&a.1));

    // Determine nesting depth to pair outer polygons with direct inner holes.
    let mut parents: Vec<Option<usize>> = vec![None; loops.len()];
    let mut depth: Vec<usize> = vec![0; loops.len()];
    for &(child_idx, _) in &infos {
        let v = &vertices[loops[child_idx][0] as usize];
        let (px, py) = (v.x as f64, v.y as f64);
        let mut d = 0;
        let mut immediate_parent = None;
        for &(cand_idx, cand_area) in &infos {
            if cand_idx == child_idx || cand_area <= infos.iter().find(|x| x.0 == child_idx).unwrap().1 {
                continue;
            }
            if point_in_poly(px, py, &loops[cand_idx]) {
                d += 1;
                immediate_parent = Some(cand_idx);
            }
        }
        depth[child_idx] = d;
        parents[child_idx] = immediate_parent;
    }

    let mut out_tris = Vec::new();
    for &(outer_idx, _) in &infos {
        if depth[outer_idx] % 2 != 0 {
            continue;
        }
        let mut coords: Vec<f64> = Vec::new();
        let mut v_indices: Vec<usize> = Vec::new();
        let mut hole_indices: Vec<usize> = Vec::new();

        for &vi in &loops[outer_idx] {
            let v = &vertices[vi as usize];
            coords.push(v.x as f64);
            coords.push(v.y as f64);
            v_indices.push(vi as usize);
        }

        for &(h_idx, _) in &infos {
            if depth[h_idx] == depth[outer_idx] + 1 && parents[h_idx] == Some(outer_idx) {
                hole_indices.push(v_indices.len());
                for &vi in &loops[h_idx] {
                    let v = &vertices[vi as usize];
                    coords.push(v.x as f64);
                    coords.push(v.y as f64);
                    v_indices.push(vi as usize);
                }
            }
        }

        if let Ok(tris) = earcutr::earcut(&coords, &hole_indices, 2) {
            for t in tris.chunks_exact(3) {
                out_tris.push([v_indices[t[0]], v_indices[t[1]], v_indices[t[2]]]);
            }
        }
    }

    out_tris
}
