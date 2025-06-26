/// Spatial color merging: merge adjacent pixels with very similar colors.
/// This cleans up averaging artifacts without destroying intentional gradients.

use image::{Rgb, RgbImage};

/// Union-Find data structure for connected components.
struct UnionFind {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
            rank: vec![0; n],
        }
    }

    fn find(&mut self, x: usize) -> usize {
        if self.parent[x] != x {
            self.parent[x] = self.find(self.parent[x]);
        }
        self.parent[x]
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb { return; }
        if self.rank[ra] < self.rank[rb] {
            self.parent[ra] = rb;
        } else if self.rank[ra] > self.rank[rb] {
            self.parent[rb] = ra;
        } else {
            self.parent[rb] = ra;
            self.rank[ra] += 1;
        }
    }
}

/// Perceptual color distance squared between two RGB colors.
fn color_dist_sq(a: &[u8; 3], b: &[u8; 3]) -> u32 {
    let dr = a[0] as i32 - b[0] as i32;
    let dg = a[1] as i32 - b[1] as i32;
    let db = a[2] as i32 - b[2] as i32;
    // Weighted: green most sensitive, then red, then blue
    (2 * dr * dr + 4 * dg * dg + db * db) as u32
}

/// Merge adjacent pixels with similar colors.
/// `threshold` controls how similar colors need to be to merge (lower = stricter).
/// A threshold of ~100-200 works well for cleaning up averaging artifacts.
pub fn spatial_merge(img: &mut RgbImage, threshold: u32) {
    let (w, h) = img.dimensions();
    let n = (w * h) as usize;

    // Read all pixel colors
    let mut colors: Vec<[u8; 3]> = Vec::with_capacity(n);
    for y in 0..h {
        for x in 0..w {
            colors.push(img.get_pixel(x, y).0);
        }
    }

    // Union-find: merge adjacent pixels within threshold
    let mut uf = UnionFind::new(n);

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;

            // Check right neighbor
            if x + 1 < w {
                let ridx = (y * w + x + 1) as usize;
                if color_dist_sq(&colors[idx], &colors[ridx]) <= threshold {
                    uf.union(idx, ridx);
                }
            }

            // Check bottom neighbor
            if y + 1 < h {
                let bidx = ((y + 1) * w + x) as usize;
                if color_dist_sq(&colors[idx], &colors[bidx]) <= threshold {
                    uf.union(idx, bidx);
                }
            }
        }
    }

    // Compute mean color per component
    let mut comp_sum: std::collections::HashMap<usize, (u64, u64, u64, u64)> = std::collections::HashMap::new();
    for i in 0..n {
        let root = uf.find(i);
        let e = comp_sum.entry(root).or_insert((0, 0, 0, 0));
        e.0 += colors[i][0] as u64;
        e.1 += colors[i][1] as u64;
        e.2 += colors[i][2] as u64;
        e.3 += 1;
    }

    let comp_colors: std::collections::HashMap<usize, [u8; 3]> = comp_sum.iter().map(|(&root, &(r, g, b, count))| {
        (root, [(r / count) as u8, (g / count) as u8, (b / count) as u8])
    }).collect();

    // Apply
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            let root = uf.find(idx);
            img.put_pixel(x, y, Rgb(comp_colors[&root]));
        }
    }

    let unique_colors = comp_colors.len();
    let original_unique = {
        let mut c = colors.clone();
        c.sort_unstable();
        c.dedup();
        c.len()
    };
    println!("Spatial merge: {} → {} unique colors (threshold: {})", original_unique, unique_colors, threshold);
}

/// Reduce the color palette via median-cut quantization.
pub fn median_cut_quantize(img: &mut RgbImage, max_colors: u32) {
    let (w, h) = img.dimensions();
    let mut pixels: Vec<[u8; 3]> = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            pixels.push(img.get_pixel(x, y).0);
        }
    }

    let palette = median_cut(&pixels, max_colors as usize);

    for y in 0..h {
        for x in 0..w {
            let p = img.get_pixel(x, y).0;
            img.put_pixel(x, y, Rgb(find_nearest(&p, &palette)));
        }
    }

    let mut unique = pixels;
    for y in 0..h {
        for x in 0..w {
            unique[(y * w + x) as usize] = img.get_pixel(x, y).0;
        }
    }
    unique.sort_unstable();
    unique.dedup();
    println!("Median-cut: reduced to {} colors (target: {})", unique.len(), max_colors);
}

fn find_nearest(color: &[u8; 3], palette: &[[u8; 3]]) -> [u8; 3] {
    let mut best = palette[0];
    let mut best_dist = color_dist_sq(color, &best);
    for &p in &palette[1..] {
        let d = color_dist_sq(color, &p);
        if d < best_dist {
            best_dist = d;
            best = p;
        }
    }
    best
}

fn median_cut(pixels: &[[u8; 3]], max_colors: usize) -> Vec<[u8; 3]> {
    if pixels.is_empty() { return vec![[0, 0, 0]]; }

    let mut buckets: Vec<Vec<[u8; 3]>> = vec![pixels.to_vec()];

    while buckets.len() < max_colors {
        let mut best_idx = 0;
        let mut best_range = 0u32;
        for (i, bucket) in buckets.iter().enumerate() {
            if bucket.len() < 2 { continue; }
            let range = weighted_range(bucket);
            if range > best_range {
                best_range = range;
                best_idx = i;
            }
        }
        if best_range == 0 { break; }

        let bucket = buckets.remove(best_idx);
        let (a, b) = split_bucket(bucket);
        if !a.is_empty() { buckets.push(a); }
        if !b.is_empty() { buckets.push(b); }
    }

    buckets.iter().map(|b| bucket_mean(b)).collect()
}

fn weighted_range(bucket: &[[u8; 3]]) -> u32 {
    let mut min = [255u8; 3];
    let mut max = [0u8; 3];
    for p in bucket {
        for c in 0..3 {
            if p[c] < min[c] { min[c] = p[c]; }
            if p[c] > max[c] { max[c] = p[c]; }
        }
    }
    let weights = [2u32, 4, 1];
    (0..3).map(|c| weights[c] * (max[c] as u32 - min[c] as u32)).max().unwrap_or(0)
}

fn split_bucket(mut bucket: Vec<[u8; 3]>) -> (Vec<[u8; 3]>, Vec<[u8; 3]>) {
    let mut min = [255u8; 3];
    let mut max = [0u8; 3];
    for p in &bucket {
        for c in 0..3 {
            if p[c] < min[c] { min[c] = p[c]; }
            if p[c] > max[c] { max[c] = p[c]; }
        }
    }
    let weights = [2u32, 4, 1];
    let ch = (0..3).max_by_key(|&c| weights[c] * (max[c] as u32 - min[c] as u32)).unwrap();
    bucket.sort_unstable_by_key(|p| p[ch]);
    let mid = bucket.len() / 2;
    let b = bucket.split_off(mid);
    (bucket, b)
}

fn bucket_mean(bucket: &[[u8; 3]]) -> [u8; 3] {
    if bucket.is_empty() { return [0, 0, 0]; }
    let mut sum = [0u64; 3];
    for p in bucket {
        for c in 0..3 { sum[c] += p[c] as u64; }
    }
    let n = bucket.len() as u64;
    [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8]
}
