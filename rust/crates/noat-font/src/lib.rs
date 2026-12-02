//! NOAT font rasterization and SDF glyph atlas generation.
//!
//! Pure-Rust TrueType parser and SDF baker. No external font dependencies.
//! Parses 'head/maxp/glyf/loca/hmtx/hhea', rasterizes simple glyph outlines
//! (nonzero fill rule) at a supersampled resolution, computes a signed
//! distance field, and packs glyphs into an RGBA8 atlas (R = SDF, 128 =
//! surface, <128 outside, >128 inside).
//!
//! Deterministic: same font + glyph IDs + ppem => identical atlas.
//! Mirrors the C++ `noat::bake_sdf_atlas()` in `app/src/main/cpp/sdf_atlas.cpp`.

// Algorithmic warnings inherent to the TrueType parser / SDF baker.
// These mirror the C++ reference implementation and are not refactorable
// without changing the algorithm.
#![allow(clippy::too_many_arguments)]
#![allow(clippy::needless_range_loop)]
#![allow(clippy::manual_clamp)]
#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::cast_sign_loss)]
#![allow(clippy::cast_possible_wrap)]

use thiserror::Error;

// ===========================================================================
// Errors
// ===========================================================================

/// Errors from font parsing and SDF baking.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum FontError {
    #[error("font data too small: {0} bytes")]
    FontTooSmall(usize),
    #[error("missing TrueType table: {0}")]
    MissingTable(&'static str),
    #[error("invalid table offset/length")]
    InvalidTableBounds,
    #[error("unsupported glyph format (composite glyphs not yet supported)")]
    CompositeGlyphUnsupported,
    #[error("glyph ID {glyph_id} out of range (max {max_glyphs})")]
    GlyphOutOfRange { glyph_id: u32, max_glyphs: u32 },
    #[error("atlas full: cannot fit glyph {glyph_id} of {width}x{height}")]
    AtlasFull {
        glyph_id: u32,
        width: u32,
        height: u32,
    },
    #[error("atlas size cap exceeded: {width}x{height}")]
    AtlasTooLarge { width: u32, height: u32 },
}

// ===========================================================================
// Big-endian helpers (TrueType is big-endian)
// ===========================================================================

fn rd_u16(p: &[u8]) -> u16 {
    u16::from_be_bytes([p[0], p[1]])
}

fn rd_i16(p: &[u8]) -> i16 {
    i16::from_be_bytes([p[0], p[1]])
}

fn rd_u32(p: &[u8]) -> u32 {
    u32::from_be_bytes([p[0], p[1], p[2], p[3]])
}

const TAG_HEAD: u32 = 0x68656164; // "head"
const TAG_MAXP: u32 = 0x6d617870; // "maxp"
const TAG_GLYF: u32 = 0x676c7966; // "glyf"
const TAG_LOCA: u32 = 0x6c6f6361; // "loca"
const TAG_HMTX: u32 = 0x686d7478; // "hmtx"
const TAG_HHEA: u32 = 0x68686561; // "hhea"

// ===========================================================================
// SFNT table directory
// ===========================================================================

struct TableRef<'a> {
    data: &'a [u8],
}

fn find_table<'a>(font_data: &'a [u8], tag: u32) -> Result<TableRef<'a>, FontError> {
    if font_data.len() < 12 {
        return Err(FontError::FontTooSmall(font_data.len()));
    }
    let num_tables = rd_u16(&font_data[4..6]) as usize;
    let mut off = 12usize;
    for _ in 0..num_tables {
        if off + 16 > font_data.len() {
            return Err(FontError::InvalidTableBounds);
        }
        let ttag = rd_u32(&font_data[off..off + 4]);
        let toff = rd_u32(&font_data[off + 8..off + 12]) as usize;
        let tlen = rd_u32(&font_data[off + 12..off + 16]) as usize;
        if ttag == tag {
            if toff > font_data.len() || tlen > font_data.len() - toff {
                return Err(FontError::InvalidTableBounds);
            }
            return Ok(TableRef {
                data: &font_data[toff..toff + tlen],
            });
        }
        off += 16;
    }
    Err(FontError::MissingTable(match tag {
        TAG_HEAD => "head",
        TAG_MAXP => "maxp",
        TAG_GLYF => "glyf",
        TAG_LOCA => "loca",
        TAG_HMTX => "hmtx",
        TAG_HHEA => "hhea",
        _ => "unknown",
    }))
}

// ===========================================================================
// 1D squared Euclidean distance transform (Felzenszwalb)
// ===========================================================================

/// 1D squared Euclidean distance transform.
/// f: in/out. f[i] == 0 marks a site; non-sites start as INF.
/// Output: f[i] = squared distance to nearest site.
fn dt1d(f: &mut [f32]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    const INF: f32 = f32::INFINITY;
    let mut v: Vec<i32> = vec![0; n];
    let mut z: Vec<f32> = vec![0.0; n + 1];
    let mut k = 0;
    v[0] = 0;
    z[0] = -INF;
    z[1] = INF;
    for q in 1..n {
        loop {
            let vk = v[k];
            let s = ((f[q] + q as f32 * q as f32) - (f[vk as usize] + vk as f32 * vk as f32))
                / (2.0 * q as f32 - 2.0 * vk as f32);
            if s <= z[k] {
                if k > 0 {
                    k -= 1;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let vk = v[k];
        let s = ((f[q] + q as f32 * q as f32) - (f[vk as usize] + vk as f32 * vk as f32))
            / (2.0 * q as f32 - 2.0 * vk as f32);
        k += 1;
        v[k] = q as i32;
        z[k] = s;
        z[k + 1] = INF;
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let d = q as i32 - v[k];
        f[q] = f[v[k] as usize] + (d * d) as f32;
    }
}

/// 2D squared Euclidean distance transform over a row-major w x h grid.
/// Input: f[i] == 0 at sites, INF elsewhere. Output: squared distances.
fn dt2d(f: &mut [f32], w: usize, h: usize) {
    // rows
    for y in 0..h {
        let row = &mut f[y * w..(y + 1) * w];
        dt1d(row);
    }
    // columns
    let max_dim = w.max(h);
    let mut col: Vec<f32> = vec![0.0; max_dim];
    for x in 0..w {
        for y in 0..h {
            col[y] = f[y * w + x];
        }
        dt1d(&mut col[..h]);
        for y in 0..h {
            f[y * w + x] = col[y];
        }
    }
}

// ===========================================================================
// Outline point and contour
// ===========================================================================

#[derive(Debug, Clone, Copy)]
struct Pt {
    x: f64,
    y: f64,
    on_curve: bool,
}

#[derive(Debug, Clone)]
struct Contour {
    pts: Vec<Pt>,
}

// Per-glyph rasterized data, independent of the atlas.
struct GlyphData {
    id: u32,
    advance_width: i32,
    left_side_bearing: i32,
    x_min: i32,
    y_min: i32,
    x_max: i32,
    y_max: i32,
    w: i32,
    h: i32,
    mask: Vec<u8>, // supersample binary mask
}

// ===========================================================================
// Parse a simple glyph outline
// ==========================================================================

fn parse_simple_glyph(
    glyph_data: &[u8],
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    advance_width: i32,
    left_side_bearing: i32,
    contours: &mut Vec<Contour>,
    out: &mut GlyphData,
) -> bool {
    if glyph_data.len() < 10 {
        return false;
    }
    let mut p = glyph_data;
    let n_contours = rd_i16(&p[0..2]) as i32;
    if n_contours < 0 {
        return false; // composite handled elsewhere
    }
    p = &p[2..];
    let x_min = rd_i16(&p[0..2]);
    let y_min = rd_i16(&p[2..4]);
    let x_max = rd_i16(&p[4..6]);
    let y_max = rd_i16(&p[6..8]);
    p = &p[8..];

    out.x_min = x_min as i32;
    out.y_min = y_min as i32;
    out.x_max = x_max as i32;
    out.y_max = y_max as i32;
    out.advance_width = advance_width;
    out.left_side_bearing = left_side_bearing;

    let mut end_pts = vec![0i16; n_contours as usize];
    for i in 0..n_contours {
        if p.len() < 2 {
            return false;
        }
        end_pts[i as usize] = rd_i16(&p[0..2]);
        p = &p[2..];
    }
    if p.len() < 2 {
        return false;
    }
    let instr_len = rd_u16(&p[0..2]);
    p = &p[(2 + instr_len) as usize..];

    let total_points = if end_pts.is_empty() {
        0
    } else {
        end_pts[end_pts.len() - 1] as usize + 1
    };
    let mut flags = vec![0u8; total_points];
    let mut x_coords = vec![0i16; total_points];
    let mut y_coords = vec![0i16; total_points];

    // Read flags with repeat
    let mut fi = 0;
    while fi < total_points {
        if p.is_empty() {
            return false;
        }
        let f = p[0];
        p = &p[1..];
        flags[fi] = f;
        if f & 0x08 != 0 {
            // repeat
            if p.is_empty() {
                return false;
            }
            let rep = p[0];
            p = &p[1..];
            for r in 0..rep {
                if fi + 1 + (r as usize) < total_points {
                    flags[fi + 1 + r as usize] = f;
                }
            }
            fi += 1 + rep as usize;
        } else {
            fi += 1;
        }
    }
    // x coords
    let mut xi = 0;
    while xi < total_points {
        let f = flags[xi];
        if f & 0x10 != 0 {
            // x same as previous
            let v = if xi == 0 { 0 } else { x_coords[xi - 1] };
            x_coords[xi] = v;
        } else if f & 0x02 != 0 {
            // x short (1 byte, positive value 0-255 per TrueType spec)
            if p.is_empty() {
                return false;
            }
            x_coords[xi] = p[0] as i16;
            p = &p[1..];
        } else {
            // x int16
            if p.len() < 2 {
                return false;
            }
            x_coords[xi] = rd_i16(&p[0..2]);
            p = &p[2..];
        }
        xi += 1;
    }
    // y coords
    let mut yi = 0;
    while yi < total_points {
        let f = flags[yi];
        if f & 0x20 != 0 {
            let v = if yi == 0 { 0 } else { y_coords[yi - 1] };
            y_coords[yi] = v;
        } else if f & 0x04 != 0 {
            if p.is_empty() {
                return false;
            }
            y_coords[yi] = p[0] as i16;
            p = &p[1..];
        } else {
            if p.len() < 2 {
                return false;
            }
            y_coords[yi] = rd_i16(&p[0..2]);
            p = &p[2..];
        }
        yi += 1;
    }

    // Convert delta-encoded coordinates to absolute
    {
        let mut acc_x = 0i16;
        let mut acc_y = 0i16;
        for pi in 0..total_points {
            acc_x = acc_x.wrapping_add(x_coords[pi]);
            acc_y = acc_y.wrapping_add(y_coords[pi]);
            x_coords[pi] = acc_x;
            y_coords[pi] = acc_y;
        }
    }

    let to_img_x = |v: i16| (v as f64) * scale + offset_x;
    let to_img_y = |v: i16| offset_y - (v as f64) * scale;

    let mut prev_end = -1i32;
    for ci in 0..n_contours {
        let end = end_pts[ci as usize] as i32;
        let mut c = Contour {
            pts: Vec::with_capacity((end - prev_end) as usize),
        };
        for pi in (prev_end + 1)..=(end) {
            let x = to_img_x(x_coords[pi as usize]);
            let y = to_img_y(y_coords[pi as usize]);
            c.pts.push(Pt {
                x,
                y,
                on_curve: (flags[pi as usize] & 0x01) != 0,
            });
        }
        prev_end = end;
        contours.push(c);
    }
    true
}

// ===========================================================================
// Parse composite glyph (recursive)
// ==========================================================================

fn parse_glyph_outline(
    glyf_data: &[u8],
    loca_data: &[u8],
    loca_index_size: usize,
    num_glyphs: u32,
    gid: u32,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    contours: &mut Vec<Contour>,
    _out_metrics: &mut GlyphData,
    depth: i32,
) -> bool {
    if depth > 32 {
        return false;
    }
    if gid >= num_glyphs {
        return false;
    }
    let off0 = if loca_index_size == 2 {
        rd_u16(&loca_data[gid as usize * 2..]) as u32
    } else {
        rd_u32(&loca_data[gid as usize * 4..])
    };
    let off1 = if loca_index_size == 2 {
        rd_u16(&loca_data[(gid as usize + 1) * 2..]) as u32
    } else {
        rd_u32(&loca_data[(gid as usize + 1) * 4..])
    };
    if off1 <= off0 || off1 - off0 > (1u32 << 20) {
        return false;
    }
    let g = &glyf_data[off0 as usize..off1 as usize];
    if g.len() < 10 {
        return false;
    }

    let n_contours = rd_i16(&g[0..2]) as i32;
    let _p = &g[2..];
    // skip bbox (8 bytes)
    let p = &g[10..];

    if n_contours >= 0 {
        // simple glyph
        let mut child_contours = Vec::new();
        let mut dummy = GlyphData {
            id: gid,
            advance_width: 0,
            left_side_bearing: 0,
            x_min: 0,
            y_min: 0,
            x_max: 0,
            y_max: 0,
            w: 0,
            h: 0,
            mask: Vec::new(),
        };
        if !parse_simple_glyph(
            &g[..10 + _p.len()],
            scale,
            offset_x,
            offset_y,
            0,
            0,
            &mut child_contours,
            &mut dummy,
        ) {
            return false;
        }
        contours.append(&mut child_contours);
        return true;
    }

    // composite
    let mut p = p;
    loop {
        if p.len() < 2 {
            return false;
        }
        let flags16 = rd_u16(&p[0..2]);
        p = &p[2..];

        // Read glyph index.
        // Per TrueType spec: if ARG_1_AND_2_ARE_WORDS is set, glyphIndex is
        // int16 (2 bytes); otherwise it is uint8 (1 byte).
        let glyph_index = if flags16 & 0x0001 != 0 {
            if p.len() < 2 {
                return false;
            }
            rd_i16(&p[0..2]) as u32
        } else {
            if p.is_empty() {
                return false;
            }
            p[0] as u32
        };
        p = &p[(if flags16 & 0x0001 != 0 { 2 } else { 1 })..];

        // Read arguments.
        let (arg1, arg2) = if flags16 & 0x0001 != 0 {
            // ARG_1_AND_2_ARE_WORDS: args are int16 (2 bytes each).
            if p.len() < 4 {
                return false;
            }
            let a1 = rd_i16(&p[0..2]);
            let a2 = rd_i16(&p[2..4]);
            p = &p[4..];
            (a1 as i32, a2 as i32)
        } else {
            if p.len() < 2 {
                return false;
            }
            (p[0] as i8 as i32, p[1] as i8 as i32)
        };
        p = &p[2..];

        let mut xx = 1.0f64;
        let mut xy = 0.0f64;
        let mut yx = 0.0f64;
        let mut yy = 1.0f64;
        if flags16 & 0x0008 != 0 {
            // WE_HAVE_A_SCALE
            if p.len() < 2 {
                return false;
            }
            let sc = rd_i16(&p[0..2]);
            p = &p[2..];
            xx = sc as f64 / 16384.0;
            yy = xx;
        } else if flags16 & 0x0040 != 0 {
            // WE_HAVE_AN_X_AND_Y_SCALE
            if p.len() < 4 {
                return false;
            }
            let scx = rd_i16(&p[0..2]);
            let scy = rd_i16(&p[2..4]);
            p = &p[4..];
            xx = scx as f64 / 16384.0;
            yy = scy as f64 / 16384.0;
        } else if flags16 & 0x0080 != 0 {
            // WE_HAVE_A_TWO_BY_TWO
            if p.len() < 8 {
                return false;
            }
            let scx = rd_i16(&p[0..2]);
            let sc01 = rd_i16(&p[2..4]);
            let sc10 = rd_i16(&p[4..6]);
            let scy = rd_i16(&p[6..8]);
            p = &p[8..];
            xx = scx as f64 / 16384.0;
            xy = sc01 as f64 / 16384.0;
            yx = sc10 as f64 / 16384.0;
            yy = scy as f64 / 16384.0;
        }
        let args_are_xy = (flags16 & 0x0002) != 0;
        let dx = if args_are_xy {
            arg1 as f64 * scale
        } else {
            0.0
        };
        let dy = if args_are_xy {
            arg2 as f64 * scale
        } else {
            0.0
        };
        let cx = offset_x + dx;
        let cy = offset_y + dy;

        let child_ox = cx;
        let child_oy = cy;
        let base = contours.len();
        if !parse_glyph_outline(
            glyf_data,
            loca_data,
            loca_index_size,
            num_glyphs,
            glyph_index,
            scale,
            child_ox,
            child_oy,
            contours,
            _out_metrics,
            depth + 1,
        ) {
            return false;
        }
        // Apply linear transform + translation to newly added contours.
        if (xx - 1.0).abs() > 1e-9 || xy.abs() > 1e-9 || yx.abs() > 1e-9 || (yy - 1.0).abs() > 1e-9
        {
            for i in base..contours.len() {
                for pt in &mut contours[i].pts {
                    let u = pt.x - child_ox;
                    let v = pt.y - child_oy;
                    pt.x = child_ox + xx * u + yx * v;
                    pt.y = child_oy + xy * u + yy * v;
                }
            }
        }
        if (flags16 & 0x0020) == 0 {
            break; // MORE_COMPONENTS not set
        }
    }
    true
}

// ===========================================================================
// Rasterize contours to a supersampled binary mask
// ==========================================================================

#[derive(Debug, Clone, Copy)]
struct Edge {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

fn rasterize_contours(contours: &[Contour], width: i32, height: i32, mask: &mut Vec<u8>) {
    mask.resize((width * height) as usize, 0);
    if contours.is_empty() {
        return;
    }

    const TOL: f64 = 0.25; // flatten tolerance in pixels
    let mut edges: Vec<Edge> = Vec::new();

    for c in contours {
        let pts = &c.pts;
        let n = pts.len();
        if n < 2 {
            continue;
        }
        // Find first on-curve point to start.
        let mut start = 0;
        while start < n && !pts[start].on_curve {
            start += 1;
        }
        if start == n {
            continue; // all off-curve, skip contour
        }
        let mut i = start;
        let mut cur = pts[i];
        let mut guard = 0;
        loop {
            let next = (i + 1) % n;
            let nxt = pts[next];
            if nxt.on_curve {
                edges.push(Edge {
                    x1: cur.x,
                    y1: cur.y,
                    x2: nxt.x,
                    y2: nxt.y,
                });
                cur = nxt;
                i = next;
            } else {
                // nxt is off-curve: quadratic cur -> nxt(control) -> end
                let end = (next + 1) % n;
                let end_pt = pts[end];
                if end == start {
                    // closing back to start: flatten cur -> nxt -> cur
                    flatten_quad_to_edges(
                        cur.x, cur.y, nxt.x, nxt.y, cur.x, cur.y, TOL, &mut edges,
                    );
                    break;
                }
                flatten_quad_to_edges(
                    cur.x, cur.y, nxt.x, nxt.y, end_pt.x, end_pt.y, TOL, &mut edges,
                );
                cur = end_pt;
                i = end;
            }
            guard += 1;
            if i == start || guard >= n * 4 + 8 {
                break;
            }
        }
    }

    // Scanline fill (even-odd rule) at pixel centers.
    for ry in 0..height {
        let y = (ry as f64) + 0.5;
        let mut xs: Vec<f64> = Vec::with_capacity(edges.len());
        for e in &edges {
            if (e.y1 <= y) != (e.y2 <= y) {
                let t = (y - e.y1) / (e.y2 - e.y1);
                xs.push(e.x1 + t * (e.x2 - e.x1));
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut k = 0;
        while k + 1 < xs.len() {
            let mut x0 = xs[k].ceil() as i32;
            let mut x1 = xs[k + 1].floor() as i32;
            if x0 < 0 {
                x0 = 0;
            }
            if x1 >= width {
                x1 = width - 1;
            }
            let mut x = x0;
            while x <= x1 {
                mask[(ry as usize) * (width as usize) + (x as usize)] = 1;
                x += 1;
            }
            k += 2;
        }
    }
}

/// Flatten a quadratic bezier and push resulting line segments to `edges`.
fn flatten_quad_to_edges(
    x1: f64,
    y1: f64,
    cx: f64,
    cy: f64,
    x2: f64,
    y2: f64,
    tol: f64,
    edges: &mut Vec<Edge>,
) {
    let mut stack: Vec<(f64, f64, f64, f64, f64, f64, i32)> = Vec::new();
    stack.push((x1, y1, cx, cy, x2, y2, 0));
    while let Some((a, b, c, d, e, f, dep)) = stack.pop() {
        let dx = e - a;
        let dy = f - b;
        let dist = ((c - a) * dy - (d - b) * dx).abs();
        let len2 = dx * dx + dy * dy;
        if len2 == 0.0 || dep > 12 || dist * dist <= tol * tol * len2 * 0.25 {
            edges.push(Edge {
                x1: a,
                y1: b,
                x2: e,
                y2: f,
            });
        } else {
            let mx = (a + c) * 0.5;
            let my = (b + d) * 0.5;
            let m2x = (c + e) * 0.5;
            let m2y = (d + f) * 0.5;
            let mmx = (mx + m2x) * 0.5;
            let mmy = (my + m2y) * 0.5;
            stack.push((mmx, mmy, m2x, m2y, e, f, dep + 1));
            stack.push((a, b, mx, my, mmx, mmy, dep + 1));
        }
    }
}

// ===========================================================================
// SDF atlas result types
// ==========================================================================

/// A baked SDF atlas entry: where the glyph lives in the atlas and its metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtlasGlyph {
    pub glyph_id: u32,
    /// Atlas rect (pixels in the final RGBA8 atlas).
    pub atlas_x: i32,
    pub atlas_y: i32,
    pub atlas_w: i32,
    pub atlas_h: i32,
    /// Offset from glyph origin to atlas bitmap origin (pixels, final scale).
    pub offset_x: i32,
    pub offset_y: i32,
    /// Metrics at final scale (pixels).
    pub advance_x: f32,
    pub bearing_x: f32,
    pub x_min: f32,
    pub y_min: f32,
    pub x_max: f32,
    pub y_max: f32,
}

/// Result of baking an SDF atlas for a set of glyph IDs at `ppem` pixels per em.
#[derive(Debug, Clone)]
pub struct SdfAtlasResult {
    pub ppem: f32,
    pub scale: f32, // final-scale pixels per font unit
    pub atlas_width: i32,
    pub atlas_height: i32,
    /// RGBA8: R = signed distance (mapped 0..255), GBA unused/zero.
    pub atlas_rgba8: Vec<u8>,
    pub glyphs: Vec<AtlasGlyph>,
}

// ===========================================================================
// SDF atlas baking (mirrors C++ bake_sdf_atlas)
// ==========================================================================

/// Bake an SDF atlas for the given glyph IDs.
///
/// # Arguments
/// * `font_data` - raw TTF/OTF font bytes
/// * `glyph_ids` - glyph IDs to bake
/// * `ppem` - pixels per em
/// * `supersample` - supersampling factor (e.g. 4)
/// * `font_units_per_em_override` - overrides head table unitsPerEm if > 0
pub fn bake_sdf_atlas(
    font_data: &[u8],
    glyph_ids: &[u32],
    ppem: f32,
    supersample: i32,
    font_units_per_em_override: i32,
) -> Result<SdfAtlasResult, FontError> {
    let mut result = SdfAtlasResult {
        ppem,
        scale: 0.0,
        atlas_width: 0,
        atlas_height: 0,
        atlas_rgba8: Vec::new(),
        glyphs: Vec::new(),
    };

    if glyph_ids.is_empty() {
        return Ok(result);
    }

    let head = find_table(font_data, TAG_HEAD)?;
    let maxp = find_table(font_data, TAG_MAXP)?;
    let glyf = find_table(font_data, TAG_GLYF)?;
    let loca = find_table(font_data, TAG_LOCA)?;
    let hmtx = find_table(font_data, TAG_HMTX)?;
    let hhea = find_table(font_data, TAG_HHEA)?;

    let num_glyphs = rd_u16(&maxp.data[4..6]);
    let units_per_em = if font_units_per_em_override > 0 {
        font_units_per_em_override as i16
    } else {
        rd_i16(&head.data[18..20])
    };
    let index_to_loc_format = rd_i16(&head.data[50..52]);
    let loca_index_size = if index_to_loc_format == 0 { 2 } else { 4 };
    let num_hmetrics = rd_u16(&hhea.data[34..36]);

    let scale = (ppem as f64 * supersample as f64) / (units_per_em as f64);

    // Read advance + lsb for all glyphs.
    let mut advance = vec![0i32; num_glyphs as usize];
    let mut lsb = vec![0i32; num_glyphs as usize];
    {
        let p = hmtx.data;
        let hmtx_len = p.len();
        let full_entries = num_hmetrics.min(num_glyphs) as usize;
        // Bytes needed for full entries: full_entries * 4
        // Bytes needed for lsb-only entries: (num_glyphs - num_hmetrics) * 2
        let needed = full_entries * 4 + (num_glyphs as usize - full_entries) * 2;
        if needed > hmtx_len {
            // hmtx table is truncated; only read what we can.
            let readable_full = (hmtx_len / 4).min(full_entries);
            for i in 0..readable_full {
                advance[i] = rd_u16(&p[i * 4..i * 4 + 2]) as i32;
                lsb[i] = rd_i16(&p[i * 4 + 2..i * 4 + 4]) as i32;
            }
            let remaining = hmtx_len - readable_full * 4;
            let readable_lsb = (remaining / 2).min(num_glyphs as usize - readable_full);
            for i in 0..readable_lsb {
                lsb[readable_full + i] =
                    rd_i16(&p[readable_full * 4 + i * 2..readable_full * 4 + i * 2 + 2]) as i32;
            }
        } else {
            for i in 0..full_entries {
                advance[i] = rd_u16(&p[i * 4..i * 4 + 2]) as i32;
                lsb[i] = rd_i16(&p[i * 4 + 2..i * 4 + 4]) as i32;
            }
            for i in full_entries..num_glyphs as usize {
                lsb[i] = rd_i16(
                    &p[(num_hmetrics as usize * 4 + (i - full_entries) * 2)
                        ..(num_hmetrics as usize * 4 + (i - full_entries) * 2 + 2)],
                ) as i32;
            }
        }
    }

    // Rasterize each glyph at supersample resolution.
    let mut glyphs: Vec<GlyphData> = Vec::with_capacity(glyph_ids.len());
    let mut max_w = 0i32;
    let mut max_h = 0i32;

    for &gid in glyph_ids {
        // Glyph ID out of range -> empty entry (missing glyph).
        if gid >= num_glyphs as u32 {
            glyphs.push(GlyphData {
                id: gid,
                advance_width: 0,
                left_side_bearing: 0,
                x_min: 0,
                y_min: 0,
                x_max: 0,
                y_max: 0,
                w: 0,
                h: 0,
                mask: Vec::new(),
            });
            continue;
        }

        let mut gd = GlyphData {
            id: gid,
            advance_width: advance[gid as usize],
            left_side_bearing: lsb[gid as usize],
            x_min: 0,
            y_min: 0,
            x_max: 0,
            y_max: 0,
            w: 0,
            h: 0,
            mask: Vec::new(),
        };
        let off0 = if loca_index_size == 2 {
            rd_u16(&loca.data[(gid as usize) * 2..]) as u32
        } else {
            rd_u32(&loca.data[(gid as usize) * 4..])
        };
        let off1 = if loca_index_size == 2 {
            rd_u16(&loca.data[(gid as usize + 1) * 2..]) as u32
        } else {
            rd_u32(&loca.data[(gid as usize + 1) * 4..])
        };
        if off1 <= off0 || off1 - off0 > (1u32 << 20) {
            // empty glyph
            glyphs.push(gd);
            continue;
        }
        let g = &glyf.data[off0 as usize..off1 as usize];
        let n_contours = rd_i16(&g[0..2]) as i32;
        let mut contours: Vec<Contour> = Vec::new();
        let mut dummy = GlyphData {
            id: gid,
            advance_width: 0,
            left_side_bearing: 0,
            x_min: 0,
            y_min: 0,
            x_max: 0,
            y_max: 0,
            w: 0,
            h: 0,
            mask: Vec::new(),
        };
        let ok = if n_contours >= 0 {
            parse_simple_glyph(
                g,
                scale,
                0.0,
                0.0,
                gd.advance_width,
                gd.left_side_bearing,
                &mut contours,
                &mut dummy,
            )
        } else {
            parse_glyph_outline(
                glyf.data,
                loca.data,
                loca_index_size,
                num_glyphs as u32,
                gid,
                scale,
                0.0,
                0.0,
                &mut contours,
                &mut dummy,
                0,
            )
        };
        if !ok {
            glyphs.push(gd);
            continue;
        }
        // compute bounds
        let mut minx = f64::INFINITY;
        let mut miny = f64::INFINITY;
        let mut maxx = f64::NEG_INFINITY;
        let mut maxy = f64::NEG_INFINITY;
        for c in &contours {
            for pt in &c.pts {
                minx = minx.min(pt.x);
                miny = miny.min(pt.y);
                maxx = maxx.max(pt.x);
                maxy = maxy.max(pt.y);
            }
        }
        if contours.is_empty() {
            glyphs.push(gd);
            continue;
        }
        // shift contours so origin is at minx, maxy (y down)
        let ox = minx;
        let oy = maxy;
        for c in &mut contours {
            for pt in &mut c.pts {
                pt.x -= ox;
                pt.y = oy - pt.y;
            }
        }
        let w = (maxx - minx).ceil() as i32 + 1;
        let h = (maxy - miny).ceil() as i32 + 1;
        let w = w.max(1);
        let h = h.max(1);
        gd.w = w;
        gd.h = h;
        rasterize_contours(&contours, w, h, &mut gd.mask);
        max_w = max_w.max(w);
        max_h = max_h.max(h);
        glyphs.push(gd);
    }

    // ---------- pack atlas (shelf packing) ----------
    const PAD: i32 = 2; // padding between glyphs
    const MAX_ATLAS_WIDTH: i32 = 1024; // cap atlas width for practical use
    let mut row_h = 0i32;
    let mut atlas_w = 0i32;
    let mut atlas_h = 0i32;
    let mut cur_x = 0i32;
    let mut cur_y = 0i32;
    let mut glyph_atlas_x = vec![0i32; glyphs.len()];
    let mut glyph_atlas_y = vec![0i32; glyphs.len()];

    for (i, gd) in glyphs.iter().enumerate() {
        let w = gd.w;
        let h = gd.h;
        if w <= 0 || h <= 0 {
            continue;
        }
        // Wrap to next row if glyph doesn't fit in remaining width.
        if cur_x + w + PAD > MAX_ATLAS_WIDTH && cur_x != 0 {
            cur_x = 0;
            cur_y += row_h + PAD;
            row_h = 0;
        }
        // A single glyph wider than MAX_ATLAS_WIDTH still gets placed.
        if cur_x + w > MAX_ATLAS_WIDTH {
            atlas_w = MAX_ATLAS_WIDTH;
        } else if cur_x + w > atlas_w {
            atlas_w = cur_x + w;
        }
        row_h = row_h.max(h);
        glyph_atlas_x[i] = cur_x;
        glyph_atlas_y[i] = cur_y;
        cur_x += w + PAD;
        atlas_h = atlas_h.max(cur_y + h);
    }
    atlas_w = atlas_w.max(1);
    atlas_h = atlas_h.max(1);

    // Cap atlas size to prevent runaway memory.
    const MAX_ATLAS_DIM: i32 = 4096;
    if atlas_w > MAX_ATLAS_DIM || atlas_h > MAX_ATLAS_DIM {
        return Err(FontError::AtlasTooLarge {
            width: atlas_w as u32,
            height: atlas_h as u32,
        });
    }

    result.atlas_width = atlas_w;
    result.atlas_height = atlas_h;
    result.scale = (scale / supersample as f64) as f32;
    // Initialize all pixels with alpha=255; SDF R values will be written per-glyph.
    result.atlas_rgba8 = vec![255u8; (atlas_w * atlas_h * 4) as usize];

    // ---------- SDF per glyph ----------
    for (i, gd) in glyphs.iter().enumerate() {
        let ax = glyph_atlas_x[i];
        let ay = glyph_atlas_y[i];
        let w = gd.w;
        let h = gd.h;

        if w <= 0 || h <= 0 {
            // Empty glyph (missing or no contours): push a zero-size entry.
            result.glyphs.push(AtlasGlyph {
                glyph_id: gd.id,
                atlas_x: ax,
                atlas_y: ay,
                atlas_w: 0,
                atlas_h: 0,
                offset_x: 0,
                offset_y: 0,
                advance_x: gd.advance_width as f32 * result.scale,
                bearing_x: gd.left_side_bearing as f32 * result.scale,
                x_min: 0.0,
                y_min: 0.0,
                x_max: 0.0,
                y_max: 0.0,
            });
            continue;
        }

        // signed distance on supersample grid: inside +, outside -
        const INF: f32 = f32::MAX;
        let mut dist: Vec<f32> = vec![INF; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                if gd.mask[(y as usize) * (w as usize) + (x as usize)] != 0 {
                    dist[(y as usize) * (w as usize) + (x as usize)] = 0.0;
                }
            }
        }

        // f_out: 0 at outside (mask==0), INF at inside -> dist to nearest outside
        let mut f_out: Vec<f32> = vec![INF; (w * h) as usize];
        for k in 0..(w * h) as usize {
            f_out[k] = if gd.mask[k] != 0 { INF } else { 0.0 };
        }
        dt2d(&mut f_out, w as usize, h as usize);

        // f_in: 0 at inside (mask!=0), INF at outside -> dist to nearest inside
        let mut f_in: Vec<f32> = vec![INF; (w * h) as usize];
        for k in 0..(w * h) as usize {
            f_in[k] = if gd.mask[k] != 0 { 0.0 } else { INF };
        }
        dt2d(&mut f_in, w as usize, h as usize);

        let inv_ss = 1.0 / supersample as f64;
        let max_d = (w.max(h) as f64) * inv_ss;

        for y in 0..h {
            for x in 0..w {
                let k = (y as usize) * (w as usize) + (x as usize);
                let inside = gd.mask[k] != 0;
                let d = if inside {
                    let d = f_out[k].sqrt();
                    d.min(max_d as f32)
                } else {
                    let d = -f_in[k].sqrt();
                    d.max(-max_d as f32)
                };
                // map to 0..255: 128 = surface (0), scale so max_d ~ 127
                let sdf_norm = d / max_d as f32; // -1..1
                let mut v = (128.0 + sdf_norm * 127.0).round() as i32;
                if v < 0 {
                    v = 0;
                }
                if v > 255 {
                    v = 255;
                }
                let ai = ay + y;
                let aj = ax + x;
                if ai >= 0 && ai < atlas_h && aj >= 0 && aj < atlas_w {
                    let idx = ((ai as usize) * (atlas_w as usize) + (aj as usize)) * 4;
                    result.atlas_rgba8[idx] = v as u8; // R = SDF
                    result.atlas_rgba8[idx + 1] = 0;
                    result.atlas_rgba8[idx + 2] = 0;
                    result.atlas_rgba8[idx + 3] = 255;
                }
            }
        }

        let ag = AtlasGlyph {
            glyph_id: gd.id,
            atlas_x: ax,
            atlas_y: ay,
            atlas_w: w,
            atlas_h: h,
            offset_x: 0,
            offset_y: 0,
            advance_x: gd.advance_width as f32 * result.scale,
            bearing_x: gd.left_side_bearing as f32 * result.scale,
            x_min: 0.0,
            y_min: 0.0,
            x_max: (w as f32) * result.scale,
            y_max: (h as f32) * result.scale,
        };
        result.glyphs.push(ag);
    }

    Ok(result)
}

// ===========================================================================
// CPU-side glyph atlas tracking (mirrors noat-render GlyphAtlas but with
// SDF-specific metrics)
// ==========================================================================

/// A single entry in the SDF glyph atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlyphAtlasEntry {
    pub glyph_id: u32,
    pub atlas_x: u16,
    pub atlas_y: u16,
    pub atlas_w: u16,
    pub atlas_h: u16,
    /// Left side bearing in font units.
    pub bearing_x: i16,
    pub bearing_y: i16,
    /// Advance width in font units.
    pub advance: i16,
}

/// SDF glyph atlas: CPU-side tracking of which glyphs have been baked.
#[derive(Debug, Clone, Default)]
pub struct GlyphAtlas {
    pub width: u32,
    pub height: u32,
    pub entries: Vec<GlyphAtlasEntry>,
    pub next_x: u16,
    pub next_y: u16,
    pub row_height: u16,
}

impl GlyphAtlas {
    /// Create a new empty atlas.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            entries: Vec::new(),
            next_x: 0,
            next_y: 0,
            row_height: 0,
        }
    }

    /// Look up an atlas entry by glyph ID.
    pub fn find(&self, glyph_id: u32) -> Option<GlyphAtlasEntry> {
        self.entries
            .iter()
            .find(|e| e.glyph_id == glyph_id)
            .copied()
    }

    /// Add a new glyph entry using simple row packing.
    pub fn add(
        &mut self,
        glyph_id: u32,
        w: u16,
        h: u16,
        bearing_x: i16,
        bearing_y: i16,
        advance: i16,
    ) -> Option<GlyphAtlasEntry> {
        if self.entries.iter().any(|e| e.glyph_id == glyph_id) {
            return self
                .entries
                .iter()
                .find(|e| e.glyph_id == glyph_id)
                .copied();
        }

        if self.next_x as u32 + w as u32 > self.width {
            self.next_x = 0;
            self.next_y = self.next_y.saturating_add(self.row_height);
            self.row_height = 0;
        }

        if self.next_y as u32 + h as u32 > self.height {
            return None;
        }

        let entry = GlyphAtlasEntry {
            glyph_id,
            atlas_x: self.next_x,
            atlas_y: self.next_y,
            atlas_w: w,
            atlas_h: h,
            bearing_x,
            bearing_y,
            advance,
        };

        self.next_x = self.next_x.saturating_add(w);
        self.row_height = self.row_height.max(h);
        self.entries.push(entry);

        Some(entry)
    }

    /// Number of unique glyphs in the atlas.
    pub fn glyph_count(&self) -> usize {
        self.entries.len()
    }
}

// ===========================================================================
// GPU instance data for SDF rendering
// ==========================================================================

/// A positioned glyph instance for SDF rendering.
///
/// Layout matches the `SdfGlyphInstance` struct in `noat-render`.
/// All fields are f32 and the struct is `#[repr(C)]` for safe `bytemuck`
/// casting to GPU instance buffer.
///
/// Field order (12 fields, 48 bytes):
///   0: pos_x   - glyph X position in pixels
///   1: pos_y   - glyph Y position in pixels
///   2: scale_x - glyph X scale
///   3: scale_y - glyph Y scale
///   4: color_r - color R (0..1)
///   5: color_g - color G (0..1)
///   6: color_b - color B (0..1)
///   7: color_a - color A (0..1)
///   8: rotation - rotation angle (radians)
///   9: cluster_id - grapheme cluster ID
///   10: uv_x    - atlas UV rect left (0..1)
///   11: uv_y    - atlas UV rect top (0..1)
///   12: uv_w    - atlas UV rect width (0..1)
///   13: uv_h    - atlas UV rect height (0..1)
///   14: pad0    - padding
///   15: pad1    - padding
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SdfGlyphInstance {
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub color_r: f32,
    pub color_g: f32,
    pub color_b: f32,
    pub color_a: f32,
    pub rotation: f32,
    pub cluster_id: f32,
    pub uv_x: f32,
    pub uv_y: f32,
    pub uv_w: f32,
    pub uv_h: f32,
    pub pad0: f32,
    pub pad1: f32,
}

impl SdfGlyphInstance {
    /// Size in bytes (64).
    pub const SIZE: usize = std::mem::size_of::<Self>();

    /// Verify struct layout matches WGSL vertex attribute layout.
    const _LAYOUT_CHECK: () = {
        assert!(std::mem::size_of::<SdfGlyphInstance>() == 64);
        assert!(std::mem::offset_of!(SdfGlyphInstance, pos_x) == 0);
        assert!(std::mem::offset_of!(SdfGlyphInstance, pos_y) == 4);
        assert!(std::mem::offset_of!(SdfGlyphInstance, scale_x) == 8);
        assert!(std::mem::offset_of!(SdfGlyphInstance, scale_y) == 12);
        assert!(std::mem::offset_of!(SdfGlyphInstance, color_r) == 16);
        assert!(std::mem::offset_of!(SdfGlyphInstance, color_g) == 20);
        assert!(std::mem::offset_of!(SdfGlyphInstance, color_b) == 24);
        assert!(std::mem::offset_of!(SdfGlyphInstance, color_a) == 28);
        assert!(std::mem::offset_of!(SdfGlyphInstance, rotation) == 32);
        assert!(std::mem::offset_of!(SdfGlyphInstance, cluster_id) == 36);
        assert!(std::mem::offset_of!(SdfGlyphInstance, uv_x) == 40);
        assert!(std::mem::offset_of!(SdfGlyphInstance, uv_y) == 44);
        assert!(std::mem::offset_of!(SdfGlyphInstance, uv_w) == 48);
        assert!(std::mem::offset_of!(SdfGlyphInstance, uv_h) == 52);
        assert!(std::mem::offset_of!(SdfGlyphInstance, pad0) == 56);
        assert!(std::mem::offset_of!(SdfGlyphInstance, pad1) == 60);
    };

    /// Create a positioned glyph instance from layout output.
    pub fn new(
        pos_x: f32,
        pos_y: f32,
        scale_x: f32,
        scale_y: f32,
        color_r: f32,
        color_g: f32,
        color_b: f32,
        color_a: f32,
        rotation: f32,
        cluster_id: u32,
        uv_x: f32,
        uv_y: f32,
        uv_w: f32,
        uv_h: f32,
    ) -> Self {
        Self {
            pos_x,
            pos_y,
            scale_x,
            scale_y,
            color_r,
            color_g,
            color_b,
            color_a,
            rotation,
            cluster_id: cluster_id as f32,
            uv_x,
            uv_y,
            uv_w,
            uv_h,
            pad0: 0.0,
            pad1: 0.0,
        }
    }
}

// ===========================================================================
// Unit tests
// ==========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    // ---- Big-endian helpers ----

    #[test]
    fn rd_u16_be() {
        assert_eq!(rd_u16(&[0x00, 0x01]), 1);
        assert_eq!(rd_u16(&[0x12, 0x34]), 0x1234);
    }

    #[test]
    fn rd_i16_be() {
        assert_eq!(rd_i16(&[0x00, 0x01]), 1);
        assert_eq!(rd_i16(&[0xFF, 0xFF]), -1);
    }

    #[test]
    fn rd_u32_be() {
        assert_eq!(rd_u32(&[0x00, 0x00, 0x00, 0x01]), 1);
        assert_eq!(rd_u32(&[0x12, 0x34, 0x56, 0x78]), 0x12345678);
    }

    // ---- Distance transform ----

    #[test]
    fn dt1d_simple() {
        let mut f = vec![0.0, 100.0, 100.0, 0.0];
        dt1d(&mut f);
        // site at 0 and 3
        assert!((f[0] - 0.0).abs() < 0.001);
        assert!((f[3] - 0.0).abs() < 0.001);
        assert!((f[1] - 1.0).abs() < 0.001); // distance 1 to site 0
        assert!((f[2] - 1.0).abs() < 0.001); // distance 1 to site 3
    }

    #[test]
    fn dt2d_simple() {
        let mut f = vec![0.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 0.0];
        dt2d(&mut f, 3, 3);
        assert!((f[0] - 0.0).abs() < 0.001);
        assert!((f[8] - 0.0).abs() < 0.001);
    }

    // ---- GlyphAtlas ----

    #[test]
    fn atlas_add_and_find() {
        let mut atlas = GlyphAtlas::new(256, 256);
        let entry = atlas.add(65, 10, 20, 0, 0, 100).unwrap();
        assert_eq!(entry.glyph_id, 65);
        assert_eq!(entry.atlas_x, 0);
        assert_eq!(entry.atlas_y, 0);
        assert_eq!(entry.atlas_w, 10);
        assert_eq!(entry.atlas_h, 20);

        let found = atlas.find(65).unwrap();
        assert_eq!(found.glyph_id, 65);
        assert!(atlas.find(66).is_none());
    }

    #[test]
    fn atlas_duplicate_returns_existing() {
        let mut atlas = GlyphAtlas::new(256, 256);
        let e1 = atlas.add(65, 10, 20, 0, 0, 100).unwrap();
        let e2 = atlas.add(65, 10, 20, 0, 0, 100).unwrap();
        assert_eq!(e1, e2);
        assert_eq!(atlas.glyph_count(), 1);
    }

    #[test]
    fn atlas_row_wrapping() {
        let mut atlas = GlyphAtlas::new(20, 100);
        // Add two 15-wide glyphs - second wraps to new row
        let e1 = atlas.add(1, 15, 10, 0, 0, 100).unwrap();
        let e2 = atlas.add(2, 15, 10, 0, 0, 100).unwrap();
        assert_eq!(e1.atlas_x, 0);
        assert_eq!(e2.atlas_x, 0); // wrapped to new row
        assert_eq!(e2.atlas_y, 10);
    }

    #[test]
    fn atlas_full_returns_none() {
        let mut atlas = GlyphAtlas::new(10, 10);
        let e = atlas.add(1, 10, 10, 0, 0, 100).unwrap();
        assert_eq!(e.atlas_x, 0);
        assert!(atlas.add(2, 1, 1, 0, 0, 100).is_none());
    }

    // ---- SdfGlyphInstance ----

    #[test]
    fn sdf_instance_size() {
        assert_eq!(SdfGlyphInstance::SIZE, 64);
    }

    #[test]
    fn sdf_instance_new() {
        let inst = SdfGlyphInstance::new(
            10.0, 20.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 5, 0.0, 0.0, 1.0, 1.0,
        );
        assert_eq!(inst.pos_x, 10.0);
        assert_eq!(inst.pos_y, 20.0);
        assert_eq!(inst.cluster_id, 5.0);
        assert_eq!(inst.color_a, 1.0);
        assert_eq!(inst.uv_w, 1.0);
        assert_eq!(inst.uv_h, 1.0);
    }

    // ---- Bytestack: parse missing table ----

    #[test]
    fn empty_font_errors() {
        let result = bake_sdf_atlas(&[], &[65], 48.0, 4, 0);
        assert!(result.is_err());
    }

    // ---- Malformed font tests ----

    /// Build a minimal valid SFNT table directory header + directory entries.
    /// `entries` is a vec of (tag, offset, length) tuples; the directory
    /// itself contains the entries and `num_tables` is set accordingly.
    /// The actual table data is not included (offsets point past the end),
    /// so callers must add data separately if they want readable tables.
    fn minimal_sfnt_header(num_tables: u16) -> Vec<u8> {
        let mut buf = Vec::new();
        // version (0x00010000 = TrueType)
        buf.extend_from_slice(&0x00010000u32.to_be_bytes());
        buf.extend_from_slice(&num_tables.to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes()); // searchRange
        buf.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
        buf.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
        buf
    }

    fn table_dir_entry(tag: u32, offset: u32, length: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&tag.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes()); // checksum
        buf.extend_from_slice(&offset.to_be_bytes());
        buf.extend_from_slice(&length.to_be_bytes());
        buf
    }

    /// Build a font with a valid header + directory but no table data.
    /// Triggers MissingTable for any requested table.
    fn font_with_directory(tags: &[u32]) -> Vec<u8> {
        let mut buf = minimal_sfnt_header(tags.len() as u16);
        let dir_start = 12u32;
        for tag in tags.iter() {
            // Each entry's offset points just past the directory (no data).
            let offset = dir_start + (tags.len() as u32 * 16);
            buf.extend_from_slice(&table_dir_entry(*tag, offset, 0));
        }
        buf
    }

    #[test]
    fn missing_required_table_errors() {
        // Only 'head' present; requesting 'maxp' should fail.
        let font = font_with_directory(&[TAG_HEAD]);
        let result = bake_sdf_atlas(&font, &[65], 48.0, 4, 0);
        assert!(result.is_err());
        matches!(result.unwrap_err(), FontError::MissingTable(_));
    }

    #[test]
    fn truncated_font_data_errors() {
        // Less than 12 bytes (no header).
        let result = bake_sdf_atlas(&[0, 1, 2], &[65], 48.0, 4, 0);
        assert!(result.is_err());
        matches!(result.unwrap_err(), FontError::FontTooSmall(_));
    }

    #[test]
    fn invalid_table_offset_beyond_file_errors() {
        // num_tables=1, entry with offset beyond file length.
        let mut buf = minimal_sfnt_header(1);
        // offset = 0xFFFFFFFF (beyond file), length = 0
        buf.extend_from_slice(&table_dir_entry(TAG_HEAD, 0xFFFF_FFFF, 0));
        let result = bake_sdf_atlas(&buf, &[65], 48.0, 4, 0);
        assert!(result.is_err());
        matches!(result.unwrap_err(), FontError::InvalidTableBounds);
    }

    #[test]
    fn invalid_table_length_beyond_file_errors() {
        // num_tables=1, entry with length that would run past end of file.
        let mut buf = minimal_sfnt_header(1);
        // offset = 12 (start of directory data area), length = huge.
        buf.extend_from_slice(&table_dir_entry(TAG_HEAD, 12, 0xFFFF_FFFF));
        let result = bake_sdf_atlas(&buf, &[65], 48.0, 4, 0);
        assert!(result.is_err());
        matches!(result.unwrap_err(), FontError::InvalidTableBounds);
    }

    #[test]
    fn empty_glyph_ids_returns_empty_ok() {
        let font = font_with_directory(&[]);
        let result = bake_sdf_atlas(&font, &[], 48.0, 4, 0);
        assert!(result.is_ok());
        let r = result.unwrap();
        assert_eq!(r.glyphs.len(), 0);
        assert_eq!(r.atlas_width, 0);
        assert_eq!(r.atlas_height, 0);
    }

    #[test]
    fn head_table_present_but_too_short_errors() {
        // Directory entry for 'head' claims offset+length within file, but
        // head.data[18..20] (unitsPerEm) would be out of bounds if length < 20.
        // With length = 4 (< 20), offset=12, total end = 16 <= buf.len(), so
        // directory bounds check passes, but head.data[18..20] panics.
        // Instead, give length = 20 (enough for [18..20]) but the font file
        // has no more data; bake_sdf_atlas proceeds to read head fields then
        // fails on missing 'maxp'.
        let mut buf = minimal_sfnt_header(1);
        buf.extend_from_slice(&table_dir_entry(TAG_HEAD, 12, 20));
        // Pad head table area to 20 bytes so [18..20] is in-bounds.
        buf.resize(32, 0);
        let result = bake_sdf_atlas(&buf, &[65], 48.0, 4, 0);
        // Should fail on missing 'maxp', not panic.
        assert!(result.is_err());
        matches!(result.unwrap_err(), FontError::MissingTable(_));
    }

    #[test]
    fn font_too_small_for_header_errors() {
        let result = bake_sdf_atlas(&[0u8; 11], &[65], 48.0, 4, 0);
        assert!(result.is_err());
        matches!(result.unwrap_err(), FontError::FontTooSmall(11));
    }

    #[test]
    fn find_table_lifetime_tied_to_font_data() {
        // Verify that find_table returns a borrow (no 'static transmute).
        // A font with 'head' directory entry; find_table borrows font_data.
        // Directory entry length must fit within the file bounds.
        let mut buf = minimal_sfnt_header(1);
        // File has 12 (header) + 16 (directory) = 28 bytes.
        // Entry at offset 12 can have at most 16 bytes.
        buf.extend_from_slice(&table_dir_entry(TAG_HEAD, 12, 16));
        // Pad so head.data[18..20] and head.data[50..52] reads in callers
        // don't panic; find_table itself only checks directory bounds.
        buf.resize(64, 0);
        let font = buf;
        let result = find_table(&font, TAG_HEAD);
        assert!(result.is_ok());
        // The returned TableRef borrows `font`; dropping font would invalidate it.
        // This test just confirms compilation/behavior of the borrowed API.
        let _ = result.unwrap();
    }
}

// ===========================================================================
// End of file
// ===========================================================================
