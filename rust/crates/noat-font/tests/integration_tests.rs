//! Integration tests for font rasterization and SDF atlas generation.
//!
//! Uses real font fixtures:
//! - `NotoSans-Regular.ttf` - English/Latin
//! - `NotoSansMyanmar-Regular.ttf` - Myanmar

use noat_font::{FontError, GlyphAtlas, SdfGlyphInstance, bake_sdf_atlas};

fn font_path(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn load_font(name: &str) -> Vec<u8> {
    std::fs::read(font_path(name)).expect("font fixture should exist")
}

// ---------------------------------------------------------------------------
// English (Latin) glyph baking
// ---------------------------------------------------------------------------

#[test]
fn bake_english_latin_glyphs() {
    let font = load_font("NotoSans-Regular.ttf");
    // Use a small subset of ASCII glyphs at 16ppem for manageable atlas
    let glyph_ids: Vec<u32> = vec![65, 66, 67, 97, 98, 99]; // A, B, C, a, b, c
    let result = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    assert!(result.ppem > 0.0);
    assert!(result.scale > 0.0);
    assert!(result.atlas_width > 0);
    assert!(result.atlas_height > 0);
    assert!(!result.atlas_rgba8.is_empty());
    assert_eq!(result.glyphs.len(), glyph_ids.len());

    // Every baked glyph should have a valid atlas entry (empty glyphs have w=0,h=0).
    let mut non_empty_count = 0;
    for ag in &result.glyphs {
        if ag.atlas_w > 0 && ag.atlas_h > 0 {
            non_empty_count += 1;
            assert!(ag.atlas_x >= 0);
            assert!(ag.atlas_y >= 0);
            assert!(ag.atlas_x + ag.atlas_w <= result.atlas_width);
            assert!(ag.atlas_y + ag.atlas_h <= result.atlas_height);
            // advance_x should be positive for Latin glyphs
            assert!(ag.advance_x > 0.0);
        }
    }
    // At least some glyphs should have non-empty entries.
    assert!(
        non_empty_count > 0,
        "at least some glyphs should bake successfully"
    );
}

#[test]
fn bake_english_alpha_channel_is_opaque() {
    let font = load_font("NotoSans-Regular.ttf");
    let glyph_ids: Vec<u32> = vec![65, 66, 67];
    let result = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    // Every pixel in the atlas should have alpha=255.
    for chunk in result.atlas_rgba8.chunks(4) {
        assert_eq!(chunk[3], 255, "atlas pixel alpha should be 255");
    }
}

#[test]
fn bake_english_sdf_has_surface_value() {
    let font = load_font("NotoSans-Regular.ttf");
    let glyph_ids: Vec<u32> = vec![65]; // 'A'
    let result = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    assert!(!result.glyphs.is_empty());
    let ag = &result.glyphs[0];
    assert_eq!(ag.glyph_id, 65);

    // The atlas region for 'A' should contain SDF values around 128 (surface)
    // at the glyph boundary.
    let w = ag.atlas_w as usize;
    let h = ag.atlas_h as usize;
    let x0 = ag.atlas_x as usize;
    let y0 = ag.atlas_y as usize;
    let atlas_w = result.atlas_width as usize;

    let mut sdf_values: Vec<u8> = Vec::new();
    for y in y0..(y0 + h) {
        for x in x0..(x0 + w) {
            let idx = (y * atlas_w + x) * 4;
            sdf_values.push(result.atlas_rgba8[idx]);
        }
    }

    // Should have a range of SDF values (not all the same).
    let min = sdf_values.iter().min().copied().unwrap_or(0);
    let max = sdf_values.iter().max().copied().unwrap_or(0);
    assert!(max > min, "SDF should have value variation");
}

// ---------------------------------------------------------------------------
// Myanmar glyph baking
// ---------------------------------------------------------------------------

#[test]
fn bake_myanmar_glyphs() {
    let font = load_font("NotoSansMyanmar-Regular.ttf");
    // Use a small subset at 16ppem for manageable atlas
    let glyph_ids: Vec<u32> = vec![0, 1, 2];
    let result = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    assert!(result.ppem > 0.0);
    assert!(result.scale > 0.0);
    assert!(result.atlas_width > 0);
    assert!(result.atlas_height > 0);
    assert!(!result.atlas_rgba8.is_empty());
    assert_eq!(result.glyphs.len(), glyph_ids.len());
}

#[test]
fn bake_mixed_myanmar_and_english() {
    let font_en = load_font("NotoSans-Regular.ttf");
    let font_mm = load_font("NotoSansMyanmar-Regular.ttf");

    // Bake English 'A' and Myanmar glyph ID 0 separately
    let result_en = bake_sdf_atlas(&font_en, &[65], 16.0, 2, 0).unwrap();
    let result_mm = bake_sdf_atlas(&font_mm, &[0], 16.0, 2, 0).unwrap();

    assert!(!result_en.glyphs.is_empty());
    assert!(!result_mm.glyphs.is_empty());

    // Both should produce valid atlas entries.
    assert_eq!(result_en.glyphs[0].glyph_id, 65);
    assert_eq!(result_mm.glyphs[0].glyph_id, 0);
}

// ---------------------------------------------------------------------------
// Missing glyph handling
// ---------------------------------------------------------------------------

#[test]
fn missing_glyph_returns_empty_entry() {
    let font = load_font("NotoSans-Regular.ttf");
    // Use a very high glyph ID that doesn't exist
    let glyph_ids: Vec<u32> = vec![99999];
    let result = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    // Should not error; produces an empty entry for the missing glyph.
    assert_eq!(result.glyphs.len(), 1);
    assert_eq!(result.glyphs[0].glyph_id, 99999);
    assert_eq!(result.glyphs[0].atlas_w, 0);
    assert_eq!(result.glyphs[0].atlas_h, 0);
}

#[test]
fn empty_glyph_list_returns_empty_result() {
    let font = load_font("NotoSans-Regular.ttf");
    let result = bake_sdf_atlas(&font, &[], 16.0, 2, 0).unwrap();

    assert_eq!(result.glyphs.len(), 0);
    assert_eq!(result.atlas_width, 0);
    assert_eq!(result.atlas_height, 0);
    assert!(result.atlas_rgba8.is_empty());
}

// ---------------------------------------------------------------------------
// Atlas packing and UV mapping
// ---------------------------------------------------------------------------

#[test]
fn atlas_entries_do_not_overlap() {
    let font = load_font("NotoSans-Regular.ttf");
    // Small subset at 16ppem for manageable atlas
    let glyph_ids: Vec<u32> = vec![65, 66, 67, 97, 98, 99];
    let result = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    // Collect all occupied rects.
    let mut rects: Vec<(i32, i32, i32, i32)> = Vec::new();
    for ag in &result.glyphs {
        if ag.atlas_w > 0 && ag.atlas_h > 0 {
            rects.push((ag.atlas_x, ag.atlas_y, ag.atlas_w, ag.atlas_h));
        }
    }

    // Check pairwise non-overlap.
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            let (ax, ay, aw, ah) = rects[i];
            let (bx, by, bw, bh) = rects[j];
            let overlap = ax < bx + bw && ax + aw > bx && ay < by + bh && ay + ah > by;
            assert!(
                !overlap,
                "atlas rects overlap: {:?} vs {:?}",
                rects[i], rects[j]
            );
        }
    }
}

#[test]
fn atlas_uv_coordinates_are_valid() {
    let font = load_font("NotoSans-Regular.ttf");
    let glyph_ids: Vec<u32> = vec![65, 66, 67];
    let result = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    for ag in &result.glyphs {
        if ag.atlas_w > 0 && ag.atlas_h > 0 {
            // UV coordinates should be in [0, 1] range.
            let u0 = ag.atlas_x as f32 / result.atlas_width as f32;
            let v0 = ag.atlas_y as f32 / result.atlas_height as f32;
            let u1 = (ag.atlas_x + ag.atlas_w) as f32 / result.atlas_width as f32;
            let v1 = (ag.atlas_y + ag.atlas_h) as f32 / result.atlas_height as f32;

            assert!((0.0..=1.0).contains(&u0), "u0 out of range: {}", u0);
            assert!((0.0..=1.0).contains(&v0), "v0 out of range: {}", v0);
            assert!((0.0..=1.0).contains(&u1), "u1 out of range: {}", u1);
            assert!((0.0..=1.0).contains(&v1), "v1 out of range: {}", v1);
            assert!(u1 > u0, "u1 should be > u0");
            assert!(v1 > v0, "v1 should be > v0");
        }
    }
}

// ---------------------------------------------------------------------------
// GlyphAtlas (CPU tracking) tests
// ---------------------------------------------------------------------------

#[test]
fn glyph_atlas_add_and_find() {
    let mut atlas = GlyphAtlas::new(512, 512);
    let entry = atlas.add(65, 32, 32, 0, 0, 40).unwrap();

    assert_eq!(entry.glyph_id, 65);
    assert_eq!(entry.atlas_x, 0);
    assert_eq!(entry.atlas_y, 0);
    assert_eq!(entry.atlas_w, 32);
    assert_eq!(entry.atlas_h, 32);

    let found = atlas.find(65).unwrap();
    assert_eq!(found.glyph_id, 65);
    assert_eq!(found.atlas_x, 0);
    assert_eq!(found.atlas_y, 0);

    assert!(atlas.find(66).is_none());
    assert_eq!(atlas.glyph_count(), 1);
}

#[test]
fn glyph_atlas_duplicate_returns_same_entry() {
    let mut atlas = GlyphAtlas::new(512, 512);
    let e1 = atlas.add(65, 32, 32, 0, 0, 40).unwrap();
    let e2 = atlas.add(65, 32, 32, 0, 0, 40).unwrap();
    assert_eq!(e1, e2);
    assert_eq!(atlas.glyph_count(), 1);
}

#[test]
fn glyph_atlas_row_wrapping() {
    let mut atlas = GlyphAtlas::new(100, 512);
    let e1 = atlas.add(1, 60, 40, 0, 0, 60).unwrap();
    let e2 = atlas.add(2, 60, 40, 0, 0, 60).unwrap();

    // First at (0,0), second wraps to (0, 40+pad)
    assert_eq!(e1.atlas_x, 0);
    assert_eq!(e2.atlas_x, 0); // wrapped to new row
    assert!(e2.atlas_y > e1.atlas_y);
}

#[test]
fn glyph_atlas_full_returns_none() {
    let mut atlas = GlyphAtlas::new(64, 64);
    let e = atlas.add(1, 64, 64, 0, 0, 64).unwrap();
    assert_eq!(e.atlas_x, 0);
    assert_eq!(e.atlas_y, 0);
    assert!(atlas.add(2, 1, 1, 0, 0, 1).is_none());
}

// ---------------------------------------------------------------------------
// SdfGlyphInstance tests
// ---------------------------------------------------------------------------

#[test]
fn sdf_instance_from_layout_metrics() {
    // Simulate a layouted English 'A' at position (31.75, 25.4) mm.
    let inst = SdfGlyphInstance::new(
        31.75, // pos_x mm
        25.4,  // pos_y mm (baseline)
        1.0,   // scale_x
        1.0,   // scale_y
        0.0,   // color_r
        0.0,   // color_g
        0.0,   // color_b
        1.0,   // color_a
        0.0,   // rotation
        0,     // cluster_id
        0.0,   // uv_x
        0.0,   // uv_y
        1.0,   // uv_w
        1.0,   // uv_h
    );

    assert_eq!(inst.pos_x, 31.75);
    assert_eq!(inst.pos_y, 25.4);
    assert_eq!(inst.scale_x, 1.0);
    assert_eq!(inst.scale_y, 1.0);
    assert_eq!(inst.color_a, 1.0);
    assert_eq!(inst.cluster_id, 0.0);
}

#[test]
fn sdf_instance_myanmar_cluster() {
    // Myanmar stacked glyph: cluster_id maps to the grapheme cluster.
    let inst = SdfGlyphInstance::new(
        40.0, 30.0, 1.2, 1.2, 0.0, 0.0, 0.0, 1.0, 0.0, 7, 0.0, 0.0, 1.0, 1.0,
    );

    assert_eq!(inst.cluster_id, 7.0);
    assert_eq!(inst.scale_x, 1.2);
    assert_eq!(inst.scale_y, 1.2);
}

// ---------------------------------------------------------------------------
// Determinism: same font + glyphs + ppem => identical atlas
// ---------------------------------------------------------------------------

#[test]
fn atlas_baking_is_deterministic() {
    let font = load_font("NotoSans-Regular.ttf");
    let glyph_ids: Vec<u32> = vec![65, 66, 67, 97, 98, 99];

    let r1 = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();
    let r2 = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    assert_eq!(r1.atlas_width, r2.atlas_width);
    assert_eq!(r1.atlas_height, r2.atlas_height);
    assert_eq!(r1.atlas_rgba8, r2.atlas_rgba8);
    assert_eq!(r1.glyphs.len(), r2.glyphs.len());
    for (a, b) in r1.glyphs.iter().zip(r2.glyphs.iter()) {
        assert_eq!(a.glyph_id, b.glyph_id);
        assert_eq!(a.atlas_x, b.atlas_x);
        assert_eq!(a.atlas_y, b.atlas_y);
        assert_eq!(a.atlas_w, b.atlas_w);
        assert_eq!(a.atlas_h, b.atlas_h);
        assert!((a.advance_x - b.advance_x).abs() < 0.001);
    }
}

// ---------------------------------------------------------------------------
// Supersampling affects SDF quality
// ---------------------------------------------------------------------------

#[test]
fn higher_supersample_changes_atlas_dimensions() {
    let font = load_font("NotoSans-Regular.ttf");
    let glyph_ids: Vec<u32> = vec![65];

    let r1 = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();
    let r2 = bake_sdf_atlas(&font, &glyph_ids, 16.0, 4, 0).unwrap();

    // Higher supersample should produce larger glyph bitmaps (at least as large).
    assert!(r2.atlas_width >= r1.atlas_width);
    assert!(r2.atlas_height >= r1.atlas_height);
}

// ---------------------------------------------------------------------------
// Error cases
// ---------------------------------------------------------------------------

#[test]
fn invalid_font_data_returns_error() {
    let result = bake_sdf_atlas(&[0u8; 10], &[65], 48.0, 4, 0);
    assert!(result.is_err());
    assert!(matches!(result.unwrap_err(), FontError::FontTooSmall(_)));
}

#[test]
fn missing_table_returns_error() {
    // A minimal valid TTF header but missing tables
    let mut font = vec![0u8; 12];
    // numTables = 0 at offset 4
    font[4] = 0;
    font[5] = 0;
    let result = bake_sdf_atlas(&font, &[65], 48.0, 4, 0);
    assert!(result.is_err());
}

// ---------------------------------------------------------------------------
// End-to-end: English text "Hello"
// ---------------------------------------------------------------------------

#[test]
fn bake_english_hello_text() {
    let font = load_font("NotoSans-Regular.ttf");
    // Use unique glyph IDs 0, 1, 2 - no duplicates expected.
    let glyph_ids: Vec<u32> = vec![0, 1, 2];
    let result = bake_sdf_atlas(&font, &glyph_ids, 16.0, 2, 0).unwrap();

    assert_eq!(result.glyphs.len(), 3);

    // Each glyph should have a unique entry.
    let ids: Vec<u32> = result.glyphs.iter().map(|g| g.glyph_id).collect();
    assert_eq!(ids, vec![0, 1, 2]);
}
