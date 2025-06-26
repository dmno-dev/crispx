/// Output module: graph-based grid assignment and final image generation.
///
/// 1. Filter out corner/border-hugging squares
/// 2. Build adjacency graph (neighbors ~size px apart)
/// 3. BFS from center to assign integer grid coordinates
/// 4. Render output: detected squares → mean color, gaps → sampled from input

use image::{Rgb, RgbImage};
use std::collections::{HashMap, VecDeque};

use crate::edges::EdgeMap;
use crate::seeds::DetectedSquare;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CellTier {
    Seed,
    EdgeExpanded,
    Sampled,
}

/// A square with its assigned grid position.
#[derive(Clone, Debug)]
pub struct GridSquare {
    pub gx: i32,
    pub gy: i32,
    pub input_x: u32,
    pub input_y: u32,
    pub size: u32,
    pub color: [u8; 3],
    pub tier: CellTier,
}

pub struct OutputResult {
    pub grid_squares: Vec<GridSquare>,
    pub output_image: RgbImage,
    pub grid_width: u32,
    pub grid_height: u32,
    /// Maps grid (gx, gy) to index in grid_squares
    pub grid_map: HashMap<(i32, i32), usize>,
}

/// Compute mean color of a region in the image.
fn mean_color(img: &RgbImage, x: u32, y: u32, size: u32) -> [u8; 3] {
    let (w, h) = img.dimensions();
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut count = 0u64;
    for dy in 0..size {
        for dx in 0..size {
            let px = x + dx;
            let py = y + dy;
            if px < w && py < h {
                let p = img.get_pixel(px, py);
                sum_r += p[0] as u64;
                sum_g += p[1] as u64;
                sum_b += p[2] as u64;
                count += 1;
            }
        }
    }
    if count == 0 { return [0, 0, 0]; }
    [
        (sum_r / count) as u8,
        (sum_g / count) as u8,
        (sum_b / count) as u8,
    ]
}

/// Search for a strong vertical edge line near expected_x, scanning the y range.
/// Returns the x position of the strongest edge column, or None if no clear edge.
/// Requires both sufficient average strength AND coherence (fraction of pixels
/// individually above threshold) to avoid matching noise.
fn find_vertical_edge(
    edge_map: &EdgeMap,
    expected_x: i32,
    y_start: i32,
    y_end: i32,
    search_radius: i32,
) -> Option<i32> {
    let mut best_x = None;
    let mut best_strength = 0.0f32;
    let min_avg_strength = 0.12f32;
    let pixel_threshold = 0.08f32;
    let min_coherence = 0.50f32;

    for dx in -search_radius..=search_radius {
        let x = expected_x + dx;
        if x < 0 || x >= edge_map.width as i32 { continue; }

        let mut sum = 0.0f32;
        let mut count = 0u32;
        let mut above_count = 0u32;
        for y in y_start.max(0)..y_end.min(edge_map.height as i32) {
            let v = edge_map.get(x as u32, y as u32);
            sum += v;
            if v >= pixel_threshold { above_count += 1; }
            count += 1;
        }
        if count == 0 { continue; }
        let avg = sum / count as f32;
        let coherence = above_count as f32 / count as f32;
        if avg > best_strength && avg >= min_avg_strength && coherence >= min_coherence {
            best_strength = avg;
            best_x = Some(x);
        }
    }

    best_x
}

/// Search for a strong horizontal edge line near expected_y, scanning the x range.
fn find_horizontal_edge(
    edge_map: &EdgeMap,
    expected_y: i32,
    x_start: i32,
    x_end: i32,
    search_radius: i32,
) -> Option<i32> {
    let mut best_y = None;
    let mut best_strength = 0.0f32;
    let min_avg_strength = 0.12f32;
    let pixel_threshold = 0.08f32;
    let min_coherence = 0.50f32;

    for dy in -search_radius..=search_radius {
        let y = expected_y + dy;
        if y < 0 || y >= edge_map.height as i32 { continue; }

        let mut sum = 0.0f32;
        let mut count = 0u32;
        let mut above_count = 0u32;
        for x in x_start.max(0)..x_end.min(edge_map.width as i32) {
            let v = edge_map.get(x as u32, y as u32);
            sum += v;
            if v >= pixel_threshold { above_count += 1; }
            count += 1;
        }
        if count == 0 { continue; }
        let avg = sum / count as f32;
        let coherence = above_count as f32 / count as f32;
        if avg > best_strength && avg >= min_avg_strength && coherence >= min_coherence {
            best_strength = avg;
            best_y = Some(y);
        }
    }

    best_y
}

/// BFS outward from placed seeds, placing new cells only where the candidate
/// has at least 1 edge on any of its 4 sides. Cells with zero edges are left
/// for the fallback sampling path.
fn edge_guided_expand(
    img: &RgbImage,
    edge_map: &EdgeMap,
    grid_map: &mut HashMap<(i32, i32), usize>,
    grid_squares: &mut Vec<GridSquare>,
    size: u32,
    grid_w: u32,
    grid_h: u32,
) {
    let search_radius = 3i32;
    let directions: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let (img_w, img_h) = img.dimensions();

    let mut queue: VecDeque<(i32, i32)> = VecDeque::new();
    for gs in grid_squares.iter() {
        queue.push_back((gs.gx, gs.gy));
    }

    let mut expanded = 0u32;

    while let Some((gx, gy)) = queue.pop_front() {
        let anchor_idx = match grid_map.get(&(gx, gy)) {
            Some(&idx) => idx,
            None => continue,
        };
        let anchor = grid_squares[anchor_idx].clone();

        for &(dx, dy) in &directions {
            let ngx = gx + dx;
            let ngy = gy + dy;

            if ngx < 0 || ngy < 0 || ngx >= grid_w as i32 || ngy >= grid_h as i32 { continue; }
            if grid_map.contains_key(&(ngx, ngy)) { continue; }

            // Expected input position for the candidate cell
            let expected_x = anchor.input_x as i32 + dx * size as i32;
            let expected_y = anchor.input_y as i32 + dy * size as i32;

            // Check all 4 sides of the candidate cell for edges.
            // Use expected position as the baseline for searching.
            let left_edge = find_vertical_edge(edge_map, expected_x, expected_y, expected_y + size as i32, search_radius);
            let right_edge = find_vertical_edge(edge_map, expected_x + size as i32, expected_y, expected_y + size as i32, search_radius);
            let top_edge = find_horizontal_edge(edge_map, expected_y, expected_x, expected_x + size as i32, search_radius);
            let bottom_edge = find_horizontal_edge(edge_map, expected_y + size as i32, expected_x, expected_x + size as i32, search_radius);

            let edge_count = left_edge.is_some() as u32 + right_edge.is_some() as u32
                + top_edge.is_some() as u32 + bottom_edge.is_some() as u32;

            // Must have at least 1 edge to be placed via expansion
            if edge_count == 0 {
                continue;
            }

            // Refine x position from vertical edges, fall back to anchor
            let refined_x = if let Some(lx) = left_edge {
                lx
            } else if let Some(rx) = right_edge {
                rx - size as i32
            } else {
                expected_x
            };

            // Refine y position from horizontal edges, fall back to anchor
            let refined_y = if let Some(ty) = top_edge {
                ty
            } else if let Some(by) = bottom_edge {
                by - size as i32
            } else {
                expected_y
            };

            // Clamp to image bounds
            let final_x = refined_x.max(0).min(img_w as i32 - size as i32) as u32;
            let final_y = refined_y.max(0).min(img_h as i32 - size as i32) as u32;

            let color = mean_color(img, final_x, final_y, size);

            let idx = grid_squares.len();
            grid_map.insert((ngx, ngy), idx);
            grid_squares.push(GridSquare {
                gx: ngx,
                gy: ngy,
                input_x: final_x,
                input_y: final_y,
                size,
                color,
                tier: CellTier::EdgeExpanded,
            });

            expanded += 1;
            queue.push_back((ngx, ngy));
        }
    }

    println!("Edge-guided expansion placed: {} cells", expanded);
}

pub fn build_output(
    img: &RgbImage,
    edge_map: &EdgeMap,
    squares: &[DetectedSquare],
    optimal_size: u32,
) -> OutputResult {
    let (img_w, img_h) = img.dimensions();
    let size = optimal_size;

    // 1. Filter out squares that touch 2+ image borders (corners)
    let border_margin = 2u32;
    let filtered: Vec<&DetectedSquare> = squares.iter().filter(|sq| {
        let mut border_count = 0u32;
        if sq.x <= border_margin { border_count += 1; }
        if sq.y <= border_margin { border_count += 1; }
        if sq.x + sq.size + border_margin >= img_w { border_count += 1; }
        if sq.y + sq.size + border_margin >= img_h { border_count += 1; }
        border_count < 2
    }).collect();

    println!("Squares after corner filtering: {} (removed {})", filtered.len(), squares.len() - filtered.len());

    // 2. Build spatial lookup: map from approximate grid cell to square index.
    // We bucket squares by (x / size, y / size) for fast neighbor lookup.
    let mut spatial: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, sq) in filtered.iter().enumerate() {
        let bx = sq.x as i32 / size as i32;
        let by = sq.y as i32 / size as i32;
        // Insert into this bucket and neighbors for robustness
        for dy in -1..=1 {
            for dx in -1..=1 {
                spatial.entry((bx + dx, by + dy)).or_default().push(i);
            }
        }
    }

    // 3. Build adjacency: for each square, find neighbors in 4 directions.
    // A neighbor to the right should have x within [sq.x + size - 2, sq.x + size + 2]
    // and y within [sq.y - 2, sq.y + 2].
    let tolerance = 3i32; // ±3px tolerance for neighbor matching
    let mut adj: Vec<[Option<usize>; 4]> = vec![[None; 4]; filtered.len()]; // [right, down, left, up]

    for (i, sq) in filtered.iter().enumerate() {
        let bx = sq.x as i32 / size as i32;
        let by = sq.y as i32 / size as i32;

        // Check potential neighbors from spatial buckets
        let check_bucket = |bx: i32, by: i32| -> Vec<usize> {
            spatial.get(&(bx, by)).cloned().unwrap_or_default()
        };

        let candidates: Vec<usize> = {
            let mut c = Vec::new();
            for dy in -1..=2 {
                for dx in -1..=2 {
                    c.extend(check_bucket(bx + dx, by + dy));
                }
            }
            c.sort_unstable();
            c.dedup();
            c
        };

        for &j in &candidates {
            if j == i { continue; }
            let other = filtered[j];
            let dx = other.x as i32 - sq.x as i32;
            let dy = other.y as i32 - sq.y as i32;

            // Right neighbor: dx ≈ size, dy ≈ 0
            if (dx - size as i32).abs() <= tolerance && dy.abs() <= tolerance {
                // Pick the best (closest to exact offset)
                let dist = (dx - size as i32).abs() + dy.abs();
                if adj[i][0].is_none() || {
                    let prev = filtered[adj[i][0].unwrap()];
                    let prev_dist = (prev.x as i32 - sq.x as i32 - size as i32).abs()
                        + (prev.y as i32 - sq.y as i32).abs();
                    dist < prev_dist
                } {
                    adj[i][0] = Some(j);
                }
            }
            // Down neighbor: dx ≈ 0, dy ≈ size
            if dx.abs() <= tolerance && (dy - size as i32).abs() <= tolerance {
                let dist = dx.abs() + (dy - size as i32).abs();
                if adj[i][1].is_none() || {
                    let prev = filtered[adj[i][1].unwrap()];
                    let prev_dist = (prev.x as i32 - sq.x as i32).abs()
                        + (prev.y as i32 - sq.y as i32 - size as i32).abs();
                    dist < prev_dist
                } {
                    adj[i][1] = Some(j);
                }
            }
            // Left neighbor: dx ≈ -size, dy ≈ 0
            if (dx + size as i32).abs() <= tolerance && dy.abs() <= tolerance {
                let dist = (dx + size as i32).abs() + dy.abs();
                if adj[i][2].is_none() || {
                    let prev = filtered[adj[i][2].unwrap()];
                    let prev_dist = (prev.x as i32 - sq.x as i32 + size as i32).abs()
                        + (prev.y as i32 - sq.y as i32).abs();
                    dist < prev_dist
                } {
                    adj[i][2] = Some(j);
                }
            }
            // Up neighbor: dx ≈ 0, dy ≈ -size
            if dx.abs() <= tolerance && (dy + size as i32).abs() <= tolerance {
                let dist = dx.abs() + (dy + size as i32).abs();
                if adj[i][3].is_none() || {
                    let prev = filtered[adj[i][3].unwrap()];
                    let prev_dist = (prev.x as i32 - sq.x as i32).abs()
                        + (prev.y as i32 - sq.y as i32 + size as i32).abs();
                    dist < prev_dist
                } {
                    adj[i][3] = Some(j);
                }
            }
        }
    }

    // Count adjacency stats
    let neighbor_counts: Vec<usize> = adj.iter()
        .map(|a| a.iter().filter(|n| n.is_some()).count())
        .collect();
    let avg_neighbors = neighbor_counts.iter().sum::<usize>() as f32 / filtered.len().max(1) as f32;
    println!("Average neighbors per square: {:.2}", avg_neighbors);

    // 4. BFS from center square to assign grid coordinates.
    // Find the square closest to image center with the most neighbors.
    let center_x = img_w as f32 / 2.0;
    let center_y = img_h as f32 / 2.0;

    let seed_idx = (0..filtered.len())
        .filter(|&i| neighbor_counts[i] >= 3) // prefer well-connected squares
        .min_by(|&a, &b| {
            let da = (filtered[a].x as f32 + size as f32 / 2.0 - center_x).powi(2)
                + (filtered[a].y as f32 + size as f32 / 2.0 - center_y).powi(2);
            let db = (filtered[b].x as f32 + size as f32 / 2.0 - center_x).powi(2)
                + (filtered[b].y as f32 + size as f32 / 2.0 - center_y).powi(2);
            da.partial_cmp(&db).unwrap()
        })
        .unwrap_or(0);

    println!("BFS seed: square #{} at ({}, {})", seed_idx, filtered[seed_idx].x, filtered[seed_idx].y);

    let mut grid_coords: Vec<Option<(i32, i32)>> = vec![None; filtered.len()];
    let mut queue: VecDeque<usize> = VecDeque::new();

    grid_coords[seed_idx] = Some((0, 0));
    queue.push_back(seed_idx);

    let dir_offsets: [(i32, i32); 4] = [
        (1, 0),   // right
        (0, 1),   // down
        (-1, 0),  // left
        (0, -1),  // up
    ];

    let mut assigned_count = 1u32;

    while let Some(idx) = queue.pop_front() {
        let (gx, gy) = grid_coords[idx].unwrap();

        for dir in 0..4 {
            if let Some(neighbor_idx) = adj[idx][dir] {
                if grid_coords[neighbor_idx].is_none() {
                    let (dx, dy) = dir_offsets[dir];
                    let new_gx = gx + dx;
                    let new_gy = gy + dy;

                    // Check for conflicts: is this grid position already taken?
                    // (shouldn't happen often, but handle gracefully)
                    grid_coords[neighbor_idx] = Some((new_gx, new_gy));
                    queue.push_back(neighbor_idx);
                    assigned_count += 1;
                }
            }
        }
    }

    println!("Assigned via BFS: {}/{}", assigned_count, filtered.len());

    // 4b. For unassigned squares, compute grid coords directly from input position
    // relative to the BFS seed. This catches disconnected components.
    let seed_sq = filtered[seed_idx];
    let seed_input_x = seed_sq.x as f32;
    let seed_input_y = seed_sq.y as f32;

    // Build a set of taken grid positions to avoid conflicts
    let mut taken: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    for gc in grid_coords.iter() {
        if let Some((gx, gy)) = gc {
            taken.insert((*gx, *gy));
        }
    }

    let mut placed_count = 0u32;
    for i in 0..filtered.len() {
        if grid_coords[i].is_some() { continue; }

        // Estimate grid position from input position relative to seed
        let dx = filtered[i].x as f32 - seed_input_x;
        let dy = filtered[i].y as f32 - seed_input_y;
        let gx = (dx / size as f32).round() as i32;
        let gy = (dy / size as f32).round() as i32;

        if !taken.contains(&(gx, gy)) {
            grid_coords[i] = Some((gx, gy));
            taken.insert((gx, gy));
            placed_count += 1;
        }
    }
    assigned_count += placed_count;
    println!("Placed disconnected: {} (total: {}/{})", placed_count, assigned_count, filtered.len());

    // 5. Compute full output grid covering the entire input image.
    // Use the BFS seed to anchor: seed's input position maps to grid (0,0).
    // Then extend the grid to cover input (0,0) through (img_w-1, img_h-1).
    let seed_input_x_i = seed_sq.x as i32;
    let seed_input_y_i = seed_sq.y as i32;

    // Grid cell 0,0 is at the BFS seed. Grid cell (gx, gy) maps to input
    // position approximately (seed_input_x + gx * size, seed_input_y + gy * size).
    // To cover the full image, we need:
    //   min_gx such that seed_input_x + min_gx * size <= 0
    //   max_gx such that seed_input_x + max_gx * size + size >= img_w
    let full_min_gx = -(seed_input_x_i as f32 / size as f32).ceil() as i32;
    let full_min_gy = -(seed_input_y_i as f32 / size as f32).ceil() as i32;
    let full_max_gx = ((img_w as i32 - seed_input_x_i - 1) as f32 / size as f32).floor() as i32;
    let full_max_gy = ((img_h as i32 - seed_input_y_i - 1) as f32 / size as f32).floor() as i32;

    let grid_w = (full_max_gx - full_min_gx + 1) as u32;
    let grid_h = (full_max_gy - full_min_gy + 1) as u32;

    println!("Output grid: {}x{} (full image coverage)", grid_w, grid_h);

    // Collect assigned squares into the full grid coordinate system
    let assigned: Vec<(usize, i32, i32)> = grid_coords.iter().enumerate()
        .filter_map(|(i, gc)| gc.map(|(gx, gy)| (i, gx, gy)))
        .collect();

    // Build lookup from grid position to square (using full-image coords, offset by full_min)
    let mut grid_map: HashMap<(i32, i32), usize> = HashMap::new();
    let mut grid_squares: Vec<GridSquare> = Vec::new();

    for &(i, gx, gy) in &assigned {
        let sq = filtered[i];
        let norm_gx = gx - full_min_gx;
        let norm_gy = gy - full_min_gy;
        let color = mean_color(img, sq.x, sq.y, sq.size);

        grid_map.insert((norm_gx, norm_gy), grid_squares.len());
        grid_squares.push(GridSquare {
            gx: norm_gx,
            gy: norm_gy,
            input_x: sq.x,
            input_y: sq.y,
            size: sq.size,
            color,
            tier: CellTier::Seed,
        });
    }

    // 6. Edge-guided expansion: BFS from seeds, using edges to refine positions.
    let seed_count = grid_squares.len();
    edge_guided_expand(img, edge_map, &mut grid_map, &mut grid_squares, size, grid_w, grid_h);

    // 7. Render output image.
    let mut output = RgbImage::new(grid_w, grid_h);

    for gs in &grid_squares {
        if gs.gx >= 0 && gs.gy >= 0 && (gs.gx as u32) < grid_w && (gs.gy as u32) < grid_h {
            output.put_pixel(gs.gx as u32, gs.gy as u32, Rgb(gs.color));
        }
    }

    // Fill remaining gaps: find nearest placed cell and extrapolate from it.
    let pre_fallback_count = grid_squares.len();
    for gy in 0..grid_h as i32 {
        for gx in 0..grid_w as i32 {
            if grid_map.contains_key(&(gx, gy)) { continue; }

            // Search expanding rings for nearest placed cell
            let mut anchor: Option<&GridSquare> = None;
            for radius in 1..30i32 {
                if anchor.is_some() { break; }
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        if dx.abs() != radius && dy.abs() != radius { continue; }
                        if let Some(&idx) = grid_map.get(&(gx + dx, gy + dy)) {
                            anchor = Some(&grid_squares[idx]);
                        }
                    }
                }
            }

            let (color, est_x, est_y) = if let Some(a) = anchor {
                let ex = (a.input_x as i32 + (gx - a.gx) * size as i32)
                    .max(0).min(img_w as i32 - size as i32) as u32;
                let ey = (a.input_y as i32 + (gy - a.gy) * size as i32)
                    .max(0).min(img_h as i32 - size as i32) as u32;
                (mean_color(img, ex, ey, size), ex, ey)
            } else {
                let raw_gx = gx + full_min_gx;
                let raw_gy = gy + full_min_gy;
                let ex = (seed_input_x_i + raw_gx * size as i32).max(0).min(img_w as i32 - size as i32) as u32;
                let ey = (seed_input_y_i + raw_gy * size as i32).max(0).min(img_h as i32 - size as i32) as u32;
                (mean_color(img, ex, ey, size), ex, ey)
            };
            output.put_pixel(gx as u32, gy as u32, Rgb(color));

            let idx = grid_squares.len();
            grid_map.insert((gx, gy), idx);
            grid_squares.push(GridSquare {
                gx, gy,
                input_x: est_x,
                input_y: est_y,
                size,
                color,
                tier: CellTier::Sampled,
            });
        }
    }

    let total = (grid_w * grid_h) as usize;
    let expanded = pre_fallback_count - seed_count;
    let fallback = grid_squares.len() - pre_fallback_count;
    println!("Grid cells: {} seeds, {} edge-expanded, {} sampled ({:.1}% from detection+expansion)",
        seed_count, expanded, fallback,
        pre_fallback_count as f32 / total as f32 * 100.0);

    OutputResult {
        grid_squares,
        output_image: output,
        grid_width: grid_w,
        grid_height: grid_h,
        grid_map,
    }
}

