//! BSP traversal, sector lookup, and line-of-sight / segment intersection helpers.

use wad_loader::{linedef_flags, MapData, NF_SUBSECTOR, NO_SIDEDEF};

/// Determine which side of a BSP node divider line `(x, y)` lies on (0 = front/right, 1 = back/left).
#[inline]
pub fn point_on_side(px: f32, py: f32, nx: f32, ny: f32, dx: f32, dy: f32) -> usize {
    let left = (px - nx) * dy;
    let right = (py - ny) * dx;
    if right < left {
        0
    } else {
        1
    }
}

/// Traverse the BSP tree to find the subsector index containing `(x, y)`.
pub fn point_in_subsector(map: &MapData, x: f32, y: f32) -> Option<usize> {
    if map.subsectors.is_empty() {
        return None;
    }
    if map.nodes.is_empty() {
        return Some(0);
    }
    let mut node_id = (map.nodes.len() - 1) as u16;
    let mut guard = 0usize;
    while (node_id & NF_SUBSECTOR) == 0 {
        guard += 1;
        if guard > map.nodes.len() + 8 {
            return Some(0);
        }
        let node = map.nodes.get(node_id as usize)?;
        let side = point_on_side(
            x,
            y,
            node.x as f32,
            node.y as f32,
            node.dx as f32,
            node.dy as f32,
        );
        node_id = node.children[side];
    }
    let ss_idx = (node_id & !NF_SUBSECTOR) as usize;
    if ss_idx < map.subsectors.len() {
        Some(ss_idx)
    } else {
        Some(0)
    }
}

/// Find the sector index containing `(x, y)` via BSP lookup.
pub fn sector_at(map: &MapData, x: f32, y: f32) -> Option<usize> {
    let ss_idx = point_in_subsector(map, x, y)?;
    let ss = map.subsectors.get(ss_idx)?;
    let seg = map.segs.get(ss.first_seg as usize)?;
    let ld = map.linedefs.get(seg.linedef as usize)?;
    let side_idx = if seg.direction == 0 {
        ld.front_sidedef
    } else {
        ld.back_sidedef
    };
    let sd = map.sidedefs.get(side_idx as usize)?;
    Some(sd.sector as usize)
}

/// Segment-segment intersection returning `(t_ray, t_seg)` if segments intersect in `(0..1, 0..1)`.
#[inline]
pub fn intersect_segments(
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    cx: f32,
    cy: f32,
    dx: f32,
    dy: f32,
) -> Option<(f32, f32)> {
    let r_x = bx - ax;
    let r_y = by - ay;
    let s_x = dx - cx;
    let s_y = dy - cy;
    let denom = r_x * s_y - r_y * s_x;
    if denom.abs() < 1e-6 {
        return None;
    }
    let qpx = cx - ax;
    let qpy = cy - ay;
    let t = (qpx * s_y - qpy * s_x) / denom;
    let u = (qpx * r_y - qpy * r_x) / denom;
    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        Some((t, u))
    } else {
        None
    }
}

/// Check if line-of-sight between two world positions is unobstructed by closed walls/sectors.
pub fn has_line_of_sight(
    map: &MapData,
    sector_floors: &[f32],
    sector_ceilings: &[f32],
    ax: f32,
    ay: f32,
    az: f32,
    bx: f32,
    by: f32,
    bz: f32,
) -> bool {
    for ld in &map.linedefs {
        let v1 = &map.vertices[ld.v1 as usize];
        let v2 = &map.vertices[ld.v2 as usize];
        if let Some((t, _)) = intersect_segments(
            ax, ay, bx, by, v1.x as f32, v1.y as f32, v2.x as f32, v2.y as f32,
        ) {
            if (ld.flags & linedef_flags::TWO_SIDED) == 0 || ld.back_sidedef == NO_SIDEDEF {
                return false;
            }
            let f_sec = map.sidedefs[ld.front_sidedef as usize].sector as usize;
            let b_sec = map.sidedefs[ld.back_sidedef as usize].sector as usize;
            let open_bot = sector_floors[f_sec].max(sector_floors[b_sec]);
            let open_top = sector_ceilings[f_sec].min(sector_ceilings[b_sec]);
            let hit_z = az + (bz - az) * t;
            if open_top <= open_bot || hit_z < open_bot || hit_z > open_top {
                return false;
            }
        }
    }
    true
}

/// Closest point distance squared from `(px, py)` to segment `(ax, ay)-(bx, by)`.
#[inline]
pub fn point_to_segment_dist_sq(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len_sq = abx * abx + aby * aby;
    if len_sq < 1e-6 {
        let dx = px - ax;
        let dy = py - ay;
        return dx * dx + dy * dy;
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len_sq).clamp(0.0, 1.0);
    let cx = ax + t * abx;
    let cy = ay + t * aby;
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy
}
