# Opixel Detection Algorithm

Detects the "Opixel" (original pixel) grid in AI-generated pixel art that has been upscaled, then produces a downscaled output recovering the original pixel art.

## Pipeline Overview

1. **Edge Detection** — find pixel boundaries in the upscaled image
2. **Size Detection** — determine the Opixel size via autocorrelation
3. **Square Detection** — find all axis-aligned squares at that size with edges on their boundaries
4. **Grid Assignment** — assign detected squares to integer grid coordinates via BFS + fallback placement
5. **Edge-Guided Expansion** — BFS outward from seeds, using edge map to refine input positions
6. **Output Rendering** — produce the downscaled image from seed + expanded cells
7. **Color Reduction** — merge similar adjacent colors to clean up averaging artifacts

---

## 1. Edge Detection (`edges.rs`)

Computes a per-pixel edge strength map combining absolute and locally-normalized Sobel gradients.

- **Sobel gradient**: Standard 3x3 Sobel operator on the luminance channel. Produces raw gradient magnitude at each pixel.
- **Local contrast normalization**: For each pixel, divide raw Sobel by the average Sobel magnitude in a 33x33 window (radius 16). This boosts subtle edges in dark/uniform areas that would otherwise be drowned out by high-contrast edges elsewhere.
- **Combined output**: `max(raw_normalized, locally_normalized)` — an edge is strong if it's either absolutely strong OR strong relative to its local context.
- **Final normalization**: Scale to [0, 1].

This ensures we detect both high-contrast boundaries (character outlines) and subtle boundaries (background tile patterns with similar colors).

## 2. Size Detection (autocorrelation in `seeds.rs`)

Determines the Opixel grid spacing using autocorrelation of edge projections.

- **Project edges onto axes**: Sum all edge values per column (X projection) and per row (Y projection). This collapses the 2D edge map into 1D signals showing where vertical and horizontal edge lines concentrate.
- **Autocorrelation**: For each candidate lag (size 5 to max), compute the autocorrelation of both projections. Real grid lines repeat at regular intervals, so the autocorrelation peaks at the grid spacing.
- **Harmonic detection**: The autocorrelation also peaks at 2x, 3x, etc. of the fundamental. We find all local maxima, then test each as a potential fundamental by checking how many other peaks it explains as harmonics (within 15% tolerance). The fundamental with the highest total harmonic score wins.

Example: for an image with 10px Opixels, autocorrelation peaks at 10, 20, 31, 40. The harmonic detector identifies 10 as the fundamental.

## 3. Square Detection (`seeds.rs`)

Slides a window of the detected Opixel size across every pixel position and scores each candidate.

### Side Scoring
For each of the 4 sides of a candidate square, we measure:
- **Average edge strength**: Mean of all edge map values along that side's pixel strip.
- **Coherence**: Fraction of pixels along the side that individually exceed a per-pixel threshold (0.03). This distinguishes real edges (consistent line, high coherence) from noise (scattered spikes, low coherence).

A side is "bounded" if: `avg >= 0.06 AND coherence >= 0.5`.

### Interior Cleanliness
A real Opixel has edges on its boundaries but is uniform inside. We compute the average edge strength of interior pixels (excluding 1px border) and reject candidates where `interior_avg > boundary_avg * 0.5`.

### Acceptance Criteria
A candidate square is accepted if it has **2+ adjacent bounded sides** (left+top, top+right, right+bottom, or bottom+left). This is the minimum needed to anchor a corner of the Opixel grid.

### Non-Maximum Suppression (NMS)
Candidates are sorted by total score (sum of side strengths + bounded count bonus + cleanliness bonus), then greedily selected. Each accepted square claims its pixels; subsequent candidates overlapping >30% with claimed pixels are rejected.

### Image Border Handling
Image borders do NOT count as edges (score = 0). Corner squares touching 2+ image borders are filtered out entirely.

## 4. Grid Assignment (`output.rs`)

Maps detected squares to integer grid coordinates, preserving spatial topology.

### Phase 1: BFS from Center
- Find a well-connected square near the image center as the seed (assigned grid coord (0,0)).
- BFS through the adjacency graph: neighbors are squares ~size px apart (±3px tolerance) in the 4 cardinal directions.
- Each neighbor gets grid coords offset by (±1, 0) or (0, ±1) from its parent.

### Phase 2: Disconnected Placement
Squares not reached by BFS (disconnected components) get grid coords computed directly from their input position relative to the BFS seed: `gx = round((sq.x - seed.x) / size)`. Conflicts (two squares mapping to the same grid cell) are skipped.

### Full Image Grid
The output grid extends to cover the entire input image, not just the detected area. Grid bounds are computed from the seed's position: `min_gx = -ceil(seed_x / size)`, etc.

## 5. Edge-Guided Expansion (`output.rs`)

BFS outward from all placed seed cells, filling every remaining grid cell with edge-refined positioning.

For each unplaced neighbor of a placed cell:
- **Shared boundary search**: Look for a strong edge line at the boundary between the placed cell and the candidate. For horizontal movement, search for a vertical edge; for vertical movement, search for a horizontal edge. Search within ±3px of the expected boundary position.
- **Perpendicular edge search**: Check for edges on the candidate's other two sides (top/bottom or left/right) to refine the perpendicular axis.
- **Edge strength**: A column/row is considered an edge if its average edge map value exceeds 0.03.
- **Fallback**: If no edge is found on the shared boundary, use the neighbor's position + size offset. If no perpendicular edge is found, inherit the neighbor's coordinate on that axis.

This ensures that each cell's input position is anchored through a chain of edge-refined offsets from the nearest seed, rather than a single global grid estimate. In areas with clear edges, the expansion snaps to actual boundaries. In uniform areas (no edges), it smoothly extrapolates from the nearest well-positioned cells.

## 6. Output Rendering (`output.rs`)

- **Seed + expanded cells**: Mean color of the input pixels at each cell's refined input position.
- **Fallback cells** (rare, only if BFS expansion couldn't reach): Estimate input position from the BFS seed anchor using `seed_pos + grid_offset * size`.

In practice, the edge-guided expansion fills 100% of grid cells, so the fallback path is not exercised.

## 7. Color Reduction (`quantize.rs`)

### Spatial Merge (default, threshold 50)
Union-find based: adjacent output pixels with perceptual color distance below the threshold are merged to their component's mean color. Uses weighted distance: `2*dR² + 4*dG² + dB²`.

This cleans up near-duplicate colors from averaging artifacts while preserving intentional color differences (including subtle gradients and background patterns), since only spatially adjacent similar colors are merged.

### Optional Median-Cut (`--colors N`)
Standard median-cut quantization to a target palette size. Applied after spatial merge. Splits color space along the channel with greatest weighted range, recursively, until the target bucket count is reached. Each pixel maps to its nearest palette color.

---

## Key Parameters

| Parameter | Value | Description |
|-----------|-------|-------------|
| Sobel normalization radius | 16px | Window for local contrast normalization |
| Edge threshold (side avg) | 0.06 | Min average edge strength for a bounded side |
| Per-pixel edge threshold | 0.03 | Min individual pixel strength for coherence |
| Min coherence | 0.50 | Min fraction of side pixels above per-pixel threshold |
| Interior/boundary ratio | 0.50 | Max interior edge avg relative to boundary avg |
| Adjacency tolerance | ±3px | How close two squares must be to count as neighbors |
| NMS overlap threshold | 0.30 | Max pixel overlap with claimed area |
| Spatial merge threshold | 50 | Weighted color distance for adjacent merging |

## CLI Usage

```
opixel -i input.png -o output_dir/ [options]

Options:
  --edge-threshold <f32>     Override auto edge threshold
  --max-size <u32>           Max Opixel size to check
  --merge-threshold <u32>    Spatial merge aggressiveness (default: 50)
  --colors <u32>             Optional median-cut palette target
```

## Output Files

- `output.png` — final downscaled pixel art
- `debug_edges.png` — edge map visualization (red = above threshold)
- `debug_seeds.png` — detected squares overlaid on dimmed original
- `debug_coverage.png` — detected squares filled with mean colors
