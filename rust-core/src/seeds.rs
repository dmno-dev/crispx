/// Square detection module.
///
/// Instead of growing seeds, we:
/// 1. Find the optimal Opixel size via autocorrelation of edge spacing
/// 2. Slide a window across the image, scoring each position by edge strength on its 4 sides
/// 3. Accept squares with 2+ adjacent sides having strong edges
/// 4. Use greedy non-overlapping selection to pick the best squares

use crate::edges::EdgeMap;

/// A detected square (candidate Opixel).
#[derive(Clone, Debug)]
pub struct DetectedSquare {
    pub x: u32, // left edge (inclusive)
    pub y: u32, // top edge (inclusive)
    pub size: u32,
    pub side_scores: [f32; 4], // left, top, right, bottom
    pub total_score: f32,
    pub bounded_count: u32,
}

impl DetectedSquare {
    pub fn right(&self) -> u32 { self.x + self.size - 1 }
    pub fn bottom(&self) -> u32 { self.y + self.size - 1 }
}

pub struct DetectResult {
    pub optimal_size: u32,
    pub accepted_squares: Vec<DetectedSquare>,
    pub size_scores: Vec<(u32, f64)>, // (size, autocorrelation_score) for debug
}

/// Score a side of a square: returns (average_strength, coherence).
/// Coherence = fraction of pixels along the side that individually exceed a min threshold.
/// A real Opixel edge has high coherence (consistent line), noise has low coherence (scattered spikes).
struct SideScore {
    avg: f32,
    coherence: f32,
}

fn score_side(edge_map: &EdgeMap, pixels: impl Iterator<Item = (u32, u32)>, _size: u32, pixel_threshold: f32) -> SideScore {
    let mut sum = 0f32;
    let mut above_count = 0u32;
    let mut total = 0u32;
    for (px, py) in pixels {
        if px < edge_map.width && py < edge_map.height {
            let v = edge_map.get(px, py);
            sum += v;
            if v >= pixel_threshold { above_count += 1; }
            total += 1;
        }
    }
    if total == 0 {
        return SideScore { avg: 0.0, coherence: 0.0 };
    }
    SideScore {
        avg: sum / total as f32,
        coherence: above_count as f32 / total as f32,
    }
}

fn score_left(edge_map: &EdgeMap, x: u32, y: u32, size: u32, pixel_thresh: f32) -> SideScore {
    if x == 0 { return SideScore { avg: 0.0, coherence: 0.0 }; }
    score_side(edge_map, (0..size).map(move |dy| (x, y + dy)), size, pixel_thresh)
}

fn score_top(edge_map: &EdgeMap, x: u32, y: u32, size: u32, pixel_thresh: f32) -> SideScore {
    if y == 0 { return SideScore { avg: 0.0, coherence: 0.0 }; }
    score_side(edge_map, (0..size).map(move |dx| (x + dx, y)), size, pixel_thresh)
}

fn score_right(edge_map: &EdgeMap, x: u32, y: u32, size: u32, pixel_thresh: f32) -> SideScore {
    let rx = x + size;
    if rx >= edge_map.width { return SideScore { avg: 0.0, coherence: 0.0 }; }
    score_side(edge_map, (0..size).map(move |dy| (rx, y + dy)), size, pixel_thresh)
}

fn score_bottom(edge_map: &EdgeMap, x: u32, y: u32, size: u32, pixel_thresh: f32) -> SideScore {
    let by = y + size;
    if by >= edge_map.height { return SideScore { avg: 0.0, coherence: 0.0 }; }
    score_side(edge_map, (0..size).map(move |dx| (x + dx, by)), size, pixel_thresh)
}

/// Average edge strength of interior pixels (excluding 1px border from each side).
fn interior_edge_avg(edge_map: &EdgeMap, x: u32, y: u32, size: u32) -> f32 {
    if size <= 2 { return 0.0; }
    let margin = 1u32;
    let mut sum = 0f32;
    let mut count = 0u32;
    for dy in margin..size - margin {
        for dx in margin..size - margin {
            let px = x + dx;
            let py = y + dy;
            if px < edge_map.width && py < edge_map.height {
                sum += edge_map.get(px, py);
                count += 1;
            }
        }
    }
    if count == 0 { return 0.0; }
    sum / count as f32
}

/// Find optimal size using autocorrelation of edge projections.
/// Project edge strengths onto X axis (sum each column) and Y axis (sum each row),
/// then find the lag with highest autocorrelation = dominant grid spacing.
fn find_optimal_size(edge_map: &EdgeMap, min_size: u32, max_size: u32) -> (u32, Vec<(u32, f64)>) {
    let w = edge_map.width as usize;
    let h = edge_map.height as usize;

    // Project onto X axis: sum of edge values per column
    let mut col_sums = vec![0f64; w];
    for x in 0..w {
        for y in 0..h {
            col_sums[x] += edge_map.data[y * w + x] as f64;
        }
    }

    // Project onto Y axis: sum of edge values per row
    let mut row_sums = vec![0f64; h];
    for y in 0..h {
        for x in 0..w {
            row_sums[y] += edge_map.data[y * w + x] as f64;
        }
    }

    // Compute autocorrelation for each lag (potential size)
    let mut size_scores: Vec<(u32, f64)> = Vec::new();

    for lag in min_size..=max_size {
        let lag = lag as usize;

        // Autocorrelation of column sums at this lag
        let mut x_corr = 0f64;
        let mut x_count = 0usize;
        for i in 0..w.saturating_sub(lag) {
            x_corr += col_sums[i] * col_sums[i + lag];
            x_count += 1;
        }
        if x_count > 0 { x_corr /= x_count as f64; }

        // Autocorrelation of row sums at this lag
        let mut y_corr = 0f64;
        let mut y_count = 0usize;
        for i in 0..h.saturating_sub(lag) {
            y_corr += row_sums[i] * row_sums[i + lag];
            y_count += 1;
        }
        if y_count > 0 { y_corr /= y_count as f64; }

        // Combined score
        let score = x_corr + y_corr;
        size_scores.push((lag as u32, score));
    }

    // Find the fundamental peak using harmonic-aware detection.
    // The autocorrelation will have peaks at the fundamental AND its multiples.
    // We want the smallest peak that explains the others.

    // First, find all local maxima
    let mut peaks: Vec<(u32, f64)> = Vec::new();
    for i in 1..size_scores.len().saturating_sub(1) {
        let (size, score) = size_scores[i];
        let prev_score = size_scores[i - 1].1;
        let next_score = size_scores[i + 1].1;
        if score > prev_score && score > next_score {
            peaks.push((size, score));
        }
    }

    // Sort peaks by score descending
    peaks.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());

    // The best peak's score
    let best_score = peaks.first().map(|p| p.1).unwrap_or(0.0);
    let sig_threshold = best_score * 0.3;

    // Try each peak as a fundamental, see how many others it explains
    let mut best_fund = peaks.first().map(|p| p.0).unwrap_or(10);
    let mut best_fund_score = 0f64;

    for &(fund, fund_s) in &peaks {
        if fund_s < sig_threshold { continue; }

        let tolerance = (fund as f64 * 0.15).max(1.5);
        let mut total = 0f64;

        for &(peak, peak_s) in &peaks {
            let ratio = peak as f64 / fund as f64;
            let nearest = ratio.round();
            if nearest < 1.0 { continue; }
            let expected = fund as f64 * nearest;
            let diff = (peak as f64 - expected).abs();
            if diff <= tolerance {
                total += peak_s;
            }
        }

        if total > best_fund_score {
            best_fund_score = total;
            best_fund = fund;
        }
    }

    println!("Autocorrelation peaks:");
    for &(size, score) in peaks.iter().take(10) {
        let marker = if size == best_fund { " <-- FUNDAMENTAL" } else { "" };
        println!("  size {:3}: {:.2}{}", size, score, marker);
    }

    (best_fund, size_scores)
}

/// Detect all Opixel squares in the image.
pub fn detect_squares(edge_map: &EdgeMap, max_size: u32) -> DetectResult {
    let min_size = 5u32;
    let (optimal_size, size_scores) = find_optimal_size(edge_map, min_size, max_size);

    println!("\nOptimal Opixel size: {} px", optimal_size);

    let edge_threshold = 0.06; // minimum average edge strength to count a side as "bounded"
    let pixel_threshold = 0.03; // per-pixel threshold for coherence check
    let min_coherence = 0.5; // at least 50% of side pixels must individually be edges
    let mut all_candidates: Vec<DetectedSquare> = Vec::new();

    for try_size in [optimal_size] {
        let step = 1u32;
        let mut y = 0u32;
        while y + try_size <= edge_map.height {
            let mut x = 0u32;
            while x + try_size <= edge_map.width {
                let sl = score_left(edge_map, x, y, try_size, pixel_threshold);
                let st = score_top(edge_map, x, y, try_size, pixel_threshold);
                let sr = score_right(edge_map, x, y, try_size, pixel_threshold);
                let sb = score_bottom(edge_map, x, y, try_size, pixel_threshold);

                let sides = [&sl, &st, &sr, &sb];
                let side_avgs = [sl.avg, st.avg, sr.avg, sb.avg];

                // A side is bounded if it has sufficient average strength AND coherence
                let bounded: Vec<bool> = sides.iter().map(|s| {
                    s.avg >= edge_threshold && s.coherence >= min_coherence
                }).collect();
                let bounded_count = bounded.iter().filter(|&&b| b).count() as u32;

                let has_adjacent = (bounded[0] && bounded[1])
                    || (bounded[1] && bounded[2])
                    || (bounded[2] && bounded[3])
                    || (bounded[3] && bounded[0]);

                if bounded_count >= 2 && has_adjacent {
                    // Interior cleanliness check
                    let interior_avg = interior_edge_avg(edge_map, x, y, try_size);
                    let boundary_avg = side_avgs.iter().sum::<f32>() / 4.0;

                    if interior_avg > boundary_avg * 0.5 {
                        x += step;
                        continue;
                    }

                    let cleanliness_bonus = (1.0 - interior_avg / (boundary_avg + 0.01)).max(0.0);
                    let total_score = side_avgs.iter().sum::<f32>()
                        + bounded_count as f32 * 0.5
                        + cleanliness_bonus * 0.5;

                    all_candidates.push(DetectedSquare {
                        x,
                        y,
                        size: try_size,
                        side_scores: side_avgs,
                        total_score,
                        bounded_count,
                    });
                }

                x += step;
            }
            y += step;
        }
    }

    println!("Raw candidates (before NMS): {}", all_candidates.len());

    // Sort by score descending for greedy selection
    all_candidates.sort_by(|a, b| b.total_score.partial_cmp(&a.total_score).unwrap());

    // Greedy non-overlapping selection.
    // Use a coverage grid to track which pixels are already claimed.
    let w = edge_map.width as usize;
    let h = edge_map.height as usize;
    let mut claimed = vec![false; w * h];
    let mut accepted: Vec<DetectedSquare> = Vec::new();

    let overlap_threshold = 0.3; // max fraction of pixels that can overlap with existing

    for sq in &all_candidates {
        // Check overlap with already claimed pixels
        let mut overlap_count = 0u32;
        let total_pixels = sq.size * sq.size;
        for dy in 0..sq.size {
            for dx in 0..sq.size {
                let px = (sq.x + dx) as usize;
                let py = (sq.y + dy) as usize;
                if px < w && py < h && claimed[py * w + px] {
                    overlap_count += 1;
                }
            }
        }

        if overlap_count as f32 / total_pixels as f32 > overlap_threshold {
            continue; // too much overlap
        }

        // Claim pixels
        for dy in 0..sq.size {
            for dx in 0..sq.size {
                let px = (sq.x + dx) as usize;
                let py = (sq.y + dy) as usize;
                if px < w && py < h {
                    claimed[py * w + px] = true;
                }
            }
        }

        accepted.push(sq.clone());
    }

    println!("Accepted squares (after NMS): {}", accepted.len());

    // Stats
    let four_bounded = accepted.iter().filter(|s| s.bounded_count >= 4).count();
    let three_bounded = accepted.iter().filter(|s| s.bounded_count == 3).count();
    let two_bounded = accepted.iter().filter(|s| s.bounded_count == 2).count();
    println!("  4-bounded: {}, 3-bounded: {}, 2-bounded: {}", four_bounded, three_bounded, two_bounded);

    DetectResult {
        optimal_size,
        accepted_squares: accepted,
        size_scores,
    }
}
