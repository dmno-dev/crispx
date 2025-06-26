/// Edge detection module.
///
/// Sobel gradient with local contrast normalization.
/// This ensures subtle edges in dark/uniform areas are boosted
/// relative to their neighborhood, not drowned by high-contrast edges elsewhere.

use image::RgbImage;

/// Per-pixel edge strength, values in [0, 1].
pub struct EdgeMap {
    pub width: u32,
    pub height: u32,
    pub data: Vec<f32>,   // row-major
}

impl EdgeMap {
    #[inline]
    pub fn get(&self, x: u32, y: u32) -> f32 {
        self.data[(y * self.width + x) as usize]
    }
}

/// Convert RGB to perceptual luminance.
#[inline]
fn luma(r: u8, g: u8, b: u8) -> f32 {
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0
}

/// Compute edge map with local contrast normalization.
/// The raw Sobel magnitude is divided by the local average magnitude
/// in a window, so subtle edges in uniform areas get boosted.
pub fn compute_edge_map(img: &RgbImage) -> EdgeMap {
    let (w, h) = img.dimensions();
    let n = (w * h) as usize;
    let mut luma_map = vec![0f32; n];

    for y in 0..h {
        for x in 0..w {
            let p = img.get_pixel(x, y);
            luma_map[(y * w + x) as usize] = luma(p[0], p[1], p[2]);
        }
    }

    let luma_at = |x: i32, y: i32| -> f32 {
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            return luma_map[0];
        }
        luma_map[(y as u32 * w + x as u32) as usize]
    };

    // Step 1: Raw Sobel magnitudes
    let mut raw_sobel = vec![0f32; n];

    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let tl = luma_at(x-1, y-1); let tc = luma_at(x, y-1); let tr = luma_at(x+1, y-1);
            let ml = luma_at(x-1, y  );                             let mr = luma_at(x+1, y  );
            let bl = luma_at(x-1, y+1); let bc = luma_at(x, y+1); let br = luma_at(x+1, y+1);

            let gx = -tl - 2.0*ml - bl + tr + 2.0*mr + br;
            let gy = -tl - 2.0*tc - tr + bl + 2.0*bc + br;
            raw_sobel[(y as u32 * w + x as u32) as usize] = (gx*gx + gy*gy).sqrt();
        }
    }

    // Step 2: Local contrast normalization.
    // For each pixel, compute the average Sobel magnitude in a local window,
    // then output = raw / (local_avg + epsilon).
    // This boosts subtle edges in uniform areas.
    let radius = 16i32; // normalization window radius
    let epsilon = 0.005f32; // prevents division by zero in perfectly flat areas

    // Use a summed area table for fast window averages
    let mut sat = vec![0f64; n]; // summed area table
    for y in 0..h {
        let mut row_sum = 0f64;
        for x in 0..w {
            row_sum += raw_sobel[(y * w + x) as usize] as f64;
            let above = if y > 0 { sat[((y - 1) * w + x) as usize] } else { 0.0 };
            sat[(y * w + x) as usize] = row_sum + above;
        }
    }

    let sat_sum = |x0: i32, y0: i32, x1: i32, y1: i32| -> f64 {
        let x0 = x0.max(0) as u32;
        let y0 = y0.max(0) as u32;
        let x1 = (x1 as u32).min(w - 1);
        let y1 = (y1 as u32).min(h - 1);
        let br = sat[(y1 * w + x1) as usize];
        let tl = if x0 > 0 && y0 > 0 { sat[((y0 - 1) * w + x0 - 1) as usize] } else { 0.0 };
        let tr = if y0 > 0 { sat[((y0 - 1) * w + x1) as usize] } else { 0.0 };
        let bl = if x0 > 0 { sat[(y1 * w + x0 - 1) as usize] } else { 0.0 };
        br + tl - tr - bl
    };

    // Compute two maps: raw normalized and locally normalized, then take max.
    let mut raw_max = 0f32;
    for &v in &raw_sobel { if v > raw_max { raw_max = v; } }

    let mut data = vec![0f32; n];
    let mut max_val = 0f32;

    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let idx = (y as u32 * w + x as u32) as usize;
            let raw = raw_sobel[idx];

            // Raw normalized to [0, 1]
            let raw_norm = if raw_max > 0.0 { raw / raw_max } else { 0.0 };

            // Local average in window
            let x0 = x - radius;
            let y0 = y - radius;
            let x1 = x + radius;
            let y1 = y + radius;
            let area = ((x1.min(w as i32 - 1) - x0.max(0) + 1) *
                        (y1.min(h as i32 - 1) - y0.max(0) + 1)) as f64;
            let local_avg = (sat_sum(x0, y0, x1, y1) / area) as f32;

            // Locally normalized: edge strength relative to neighborhood
            let local_norm = raw / (local_avg + epsilon);

            // Take the max of both - this means an edge is strong if it's either
            // absolutely strong OR strong relative to its local context
            let blended = raw_norm.max(local_norm);

            data[idx] = blended;
            if blended > max_val { max_val = blended; }
        }
    }

    // Final normalization to [0, 1]
    if max_val > 0.0 {
        for v in data.iter_mut() { *v /= max_val; }
    }

    EdgeMap { width: w, height: h, data }
}

/// Automatically pick an edge threshold.
/// Strategy: find the value where the top ~15% of pixels live.
pub fn auto_threshold(map: &EdgeMap) -> f32 {
    let n = 256usize;
    let mut hist = vec![0u32; n];
    for &v in &map.data {
        let bin = ((v * (n as f32 - 1.0)) as usize).min(n - 1);
        hist[bin] += 1;
    }
    let total = map.data.len() as f32;
    let target_frac = 0.15;
    let target_count = (total * target_frac) as u32;
    let mut running = 0u32;
    for i in (0..n).rev() {
        running += hist[i];
        if running >= target_count {
            return i as f32 / (n as f32 - 1.0);
        }
    }
    0.2
}
