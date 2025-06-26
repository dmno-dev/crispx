pub mod edges;
pub mod seeds;
pub mod debug;
pub mod output;
pub mod quantize;

use image::{codecs::png::PngEncoder, ImageEncoder, RgbImage};
use serde::Serialize;
use wasm_bindgen::prelude::*;

#[derive(Serialize)]
pub struct DebugImages {
    pub edges: Vec<u8>,
    pub seeds: Vec<u8>,
    pub coverage: Vec<u8>,
    pub tiers: Vec<u8>,
}

#[derive(Serialize)]
pub struct ProcessResult {
    pub png_data: Vec<u8>,
    pub grid_width: u32,
    pub grid_height: u32,
    pub optimal_size: u32,
    pub num_squares: usize,
    pub debug: Option<DebugImages>,
}

/// Core processing pipeline shared by both native CLI and WASM.
pub fn process(
    img: &RgbImage,
    edge_threshold: Option<f32>,
    max_size: Option<u32>,
    merge_threshold: u32,
    colors: Option<u32>,
    include_debug: bool,
) -> ProcessResult {
    let (w, h) = img.dimensions();

    // 1. Edge map
    let edge_map = edges::compute_edge_map(img);
    let threshold = edge_threshold.unwrap_or_else(|| edges::auto_threshold(&edge_map));

    // 2. Detect squares
    let max_sz = max_size.unwrap_or((w.min(h) / 8).min(40));
    let result = seeds::detect_squares(&edge_map, max_sz);
    let num_squares = result.accepted_squares.len();

    // 3. Build output
    let out = output::build_output(img, &edge_map, &result.accepted_squares, result.optimal_size);

    // 4. Debug images (before color reduction mutates output)
    let debug = if include_debug {
        Some(DebugImages {
            edges: debug::render_edge_map(&edge_map, threshold),
            seeds: debug::render_seed_map(img, &result.accepted_squares, result.optimal_size),
            coverage: debug::render_coverage_map(img, &result.accepted_squares),
            tiers: debug::render_tier_map(&out.grid_squares, &out.grid_map, out.grid_width, out.grid_height),
        })
    } else {
        None
    };

    // 5. Color reduction
    let mut output_img = out.output_image;
    quantize::spatial_merge(&mut output_img, merge_threshold);
    if let Some(max_colors) = colors {
        quantize::median_cut_quantize(&mut output_img, max_colors);
    }

    // 6. Encode to PNG
    let mut png_data = Vec::new();
    let encoder = PngEncoder::new(&mut png_data);
    encoder
        .write_image(
            output_img.as_raw(),
            out.grid_width,
            out.grid_height,
            image::ExtendedColorType::Rgb8,
        )
        .expect("PNG encoding failed");

    ProcessResult {
        png_data,
        grid_width: out.grid_width,
        grid_height: out.grid_height,
        optimal_size: result.optimal_size,
        num_squares,
        debug,
    }
}

/// WASM entry point: accepts PNG bytes, returns result as JS object.
#[wasm_bindgen]
pub fn process_image(
    png_bytes: &[u8],
    merge_threshold: u32,
    colors: i32,         // -1 = no limit
    edge_threshold: f32, // -1.0 = auto
    max_size: i32,       // -1 = auto
    include_debug: bool,
) -> Result<JsValue, JsError> {
    let img = image::load_from_memory(png_bytes)
        .map_err(|e| JsError::new(&format!("Failed to decode image: {}", e)))?
        .to_rgb8();

    let et = if edge_threshold < 0.0 { None } else { Some(edge_threshold) };
    let ms = if max_size < 0 { None } else { Some(max_size as u32) };
    let c = if colors < 0 { None } else { Some(colors as u32) };

    let result = process(&img, et, ms, merge_threshold, c, include_debug);

    serde_wasm_bindgen::to_value(&result)
        .map_err(|e| JsError::new(&format!("Serialization failed: {}", e)))
}
