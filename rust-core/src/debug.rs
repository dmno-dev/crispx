/// Debug visualization module.

use image::{codecs::png::PngEncoder, ImageEncoder, Rgb, RgbImage};

use std::collections::HashMap;

use crate::edges::EdgeMap;
use crate::output::{CellTier, GridSquare};
use crate::seeds::DetectedSquare;

fn encode_png(img: &RgbImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let mut buf = Vec::new();
    let encoder = PngEncoder::new(&mut buf);
    encoder
        .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
        .expect("PNG encoding failed");
    buf
}

/// Render the edge map as a grayscale image with threshold shown in red.
pub fn render_edge_map(edge_map: &EdgeMap, threshold: f32) -> Vec<u8> {
    let mut img = RgbImage::new(edge_map.width, edge_map.height);
    for y in 0..edge_map.height {
        for x in 0..edge_map.width {
            let v = edge_map.get(x, y);
            if v >= threshold {
                let intensity = (v * 255.0) as u8;
                img.put_pixel(x, y, Rgb([intensity, (intensity as f32 * 0.4) as u8, (intensity as f32 * 0.4) as u8]));
            } else {
                let intensity = (v * 200.0) as u8;
                img.put_pixel(x, y, Rgb([intensity, intensity, intensity]));
            }
        }
    }
    encode_png(&img)
}

/// Render detected squares on top of the original image.
/// Color-coded by bounded count: 4=green, 3=yellow, 2=cyan.
pub fn render_seed_map(original: &RgbImage, squares: &[DetectedSquare], optimal_size: u32) -> Vec<u8> {
    let mut img = original.clone();

    // Dim the original
    for p in img.pixels_mut() {
        p[0] = (p[0] as f32 * 0.4) as u8;
        p[1] = (p[1] as f32 * 0.4) as u8;
        p[2] = (p[2] as f32 * 0.4) as u8;
    }

    let (w, h) = img.dimensions();

    for sq in squares {
        let color = if sq.bounded_count >= 4 && sq.size == optimal_size {
            Rgb([0, 255, 0])     // green: perfect match
        } else if sq.bounded_count >= 4 {
            Rgb([0, 200, 80])    // teal: 4 sides off-size
        } else if sq.bounded_count >= 3 {
            Rgb([255, 255, 0])   // yellow: 3 sides
        } else {
            Rgb([0, 200, 255])   // cyan: 2 adjacent
        };

        draw_rect(&mut img, sq.x as i32, sq.y as i32, sq.right() as i32, sq.bottom() as i32, color, w, h);
    }

    encode_png(&img)
}

/// Render the coverage map: fill accepted square areas with their mean color from original.
pub fn render_coverage_map(original: &RgbImage, squares: &[DetectedSquare]) -> Vec<u8> {
    let (w, h) = original.dimensions();
    let mut img = RgbImage::from_pixel(w, h, Rgb([30, 20, 20]));

    for sq in squares {
        // Compute mean color
        let mut sum_r = 0u64;
        let mut sum_g = 0u64;
        let mut sum_b = 0u64;
        let mut count = 0u64;
        for dy in 0..sq.size {
            for dx in 0..sq.size {
                let px = sq.x + dx;
                let py = sq.y + dy;
                if px < w && py < h {
                    let p = original.get_pixel(px, py);
                    sum_r += p[0] as u64;
                    sum_g += p[1] as u64;
                    sum_b += p[2] as u64;
                    count += 1;
                }
            }
        }
        if count == 0 { continue; }
        let color = Rgb([
            (sum_r / count) as u8,
            (sum_g / count) as u8,
            (sum_b / count) as u8,
        ]);

        // Fill
        for dy in 0..sq.size {
            for dx in 0..sq.size {
                let px = sq.x + dx;
                let py = sq.y + dy;
                if px < w && py < h {
                    img.put_pixel(px, py, color);
                }
            }
        }
    }

    // Grid lines
    for sq in squares {
        draw_rect_thin(&mut img, sq.x as i32, sq.y as i32, sq.right() as i32, sq.bottom() as i32, Rgb([80, 80, 80]), w, h);
    }

    encode_png(&img)
}

/// Render a tier map: color-coded by how each output pixel was placed.
/// Green = seed (detected square), Blue = edge-expanded, Red = sampled/fallback.
pub fn render_tier_map(
    grid_squares: &[GridSquare],
    grid_map: &HashMap<(i32, i32), usize>,
    grid_w: u32,
    grid_h: u32,
) -> Vec<u8> {
    let mut img = RgbImage::new(grid_w, grid_h);

    for gy in 0..grid_h as i32 {
        for gx in 0..grid_w as i32 {
            let color = if let Some(&idx) = grid_map.get(&(gx, gy)) {
                let gs = &grid_squares[idx];
                // Blend the actual color with the tier tint
                let (tr, tg, tb) = match gs.tier {
                    CellTier::Seed => (0u8, 200u8, 0u8),          // green
                    CellTier::EdgeExpanded => (60u8, 120u8, 255u8), // blue
                    CellTier::Sampled => (255u8, 60u8, 60u8),      // red
                };
                // Mix: 50% actual color + 50% tier tint
                Rgb([
                    ((gs.color[0] as u16 + tr as u16) / 2) as u8,
                    ((gs.color[1] as u16 + tg as u16) / 2) as u8,
                    ((gs.color[2] as u16 + tb as u16) / 2) as u8,
                ])
            } else {
                // Unplaced (shouldn't happen) — bright red
                Rgb([255, 0, 0])
            };
            img.put_pixel(gx as u32, gy as u32, color);
        }
    }

    encode_png(&img)
}

fn draw_rect(img: &mut RgbImage, left: i32, top: i32, right: i32, bottom: i32, color: Rgb<u8>, w: u32, h: u32) {
    for x in left.max(0)..=right.min(w as i32 - 1) {
        if top >= 0 && top < h as i32 { img.put_pixel(x as u32, top as u32, color); }
        if bottom >= 0 && bottom < h as i32 { img.put_pixel(x as u32, bottom as u32, color); }
    }
    for y in top.max(0)..=bottom.min(h as i32 - 1) {
        if left >= 0 && left < w as i32 { img.put_pixel(left as u32, y as u32, color); }
        if right >= 0 && right < w as i32 { img.put_pixel(right as u32, y as u32, color); }
    }
}

fn draw_rect_thin(img: &mut RgbImage, left: i32, top: i32, right: i32, bottom: i32, color: Rgb<u8>, w: u32, h: u32) {
    for x in left.max(0)..=right.min(w as i32 - 1) {
        if top >= 0 && top < h as i32 { blend_pixel(img, x as u32, top as u32, color, 0.3); }
        if bottom >= 0 && bottom < h as i32 { blend_pixel(img, x as u32, bottom as u32, color, 0.3); }
    }
    for y in (top + 1).max(0)..bottom.min(h as i32 - 1) {
        if left >= 0 && left < w as i32 { blend_pixel(img, left as u32, y as u32, color, 0.3); }
        if right >= 0 && right < w as i32 { blend_pixel(img, right as u32, y as u32, color, 0.3); }
    }
}

fn blend_pixel(img: &mut RgbImage, x: u32, y: u32, color: Rgb<u8>, alpha: f32) {
    let p = img.get_pixel(x, y);
    let r = (p[0] as f32 * (1.0 - alpha) + color[0] as f32 * alpha) as u8;
    let g = (p[1] as f32 * (1.0 - alpha) + color[1] as f32 * alpha) as u8;
    let b = (p[2] as f32 * (1.0 - alpha) + color[2] as f32 * alpha) as u8;
    img.put_pixel(x, y, Rgb([r, g, b]));
}
