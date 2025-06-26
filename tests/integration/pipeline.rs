//! Integration tests for the full optimization pipeline

#[cfg(test)]
mod tests {
    use pixelart_optimizer::pixelate_bytes;
    use std::fs;

    #[test]
    fn test_basic_optimization() {
        // Load test image
        let test_image_path = "spirit_moose.png";
        if !std::path::Path::new(test_image_path).exists() {
            eprintln!("Test image not found, skipping test");
            return;
        }

        let input = fs::read(test_image_path).expect("Failed to read test image");
        let original_size = input.len();

        // Run optimization with default settings
        let result = pixelate_bytes(
            &input,
            16,     // n_colors
            8,      // scale (downscale factor)
            None,   // output_size
            None,   // palette
            false,  // normalize_grid
            true,   // preserve_edges
            2.5,    // delta_e_threshold
            false,  // auto_size
            false,  // thorough
            0.90,   // min_quality
            4,      // compression_level
        );

        assert!(result.is_ok(), "Optimization failed: {:?}", result.err());

        let (png, palette) = result.unwrap();

        // Verify output
        assert!(!png.is_empty(), "Output PNG is empty");
        assert!(!palette.is_empty(), "Palette is empty");
        assert!(palette.len() <= 16, "Too many colors in palette");

        // File size should be reduced
        println!("Original size: {} bytes", original_size);
        println!("Optimized size: {} bytes", png.len());
        println!("Compression ratio: {:.2}x", original_size as f64 / png.len() as f64);
        println!("Colors used: {}", palette.len());

        // Generally expect at least 2x compression
        assert!(
            png.len() < original_size,
            "Output should be smaller than input"
        );
    }

    #[test]
    fn test_grid_normalization() {
        let test_image_path = "spirit_moose.png";
        if !std::path::Path::new(test_image_path).exists() {
            eprintln!("Test image not found, skipping test");
            return;
        }

        let input = fs::read(test_image_path).expect("Failed to read test image");

        let result = pixelate_bytes(
            &input,
            16,
            8,
            None,
            None,
            true,   // normalize_grid = true
            true,
            2.5,
            false,
            false,
            0.90,
            4,
        );

        assert!(result.is_ok(), "Grid normalization failed");
    }

    #[test]
    fn test_auto_size_optimization() {
        let test_image_path = "spirit_moose.png";
        if !std::path::Path::new(test_image_path).exists() {
            eprintln!("Test image not found, skipping test");
            return;
        }

        let input = fs::read(test_image_path).expect("Failed to read test image");

        let result = pixelate_bytes(
            &input,
            16,
            4,      // scale is ignored when auto_size = true
            None,
            None,
            false,
            true,
            2.5,
            true,   // auto_size = true
            false,  // thorough = false (use fast analysis)
            0.90,
            4,
        );

        assert!(result.is_ok(), "Auto size optimization failed");

        let (png, palette) = result.unwrap();
        println!("Auto-sized output: {} bytes, {} colors", png.len(), palette.len());
    }

    #[test]
    fn test_perceptual_color_deduplication() {
        let test_image_path = "spirit_moose.png";
        if !std::path::Path::new(test_image_path).exists() {
            eprintln!("Test image not found, skipping test");
            return;
        }

        let input = fs::read(test_image_path).expect("Failed to read test image");

        // Test with aggressive deduplication (higher delta-E)
        let result_aggressive = pixelate_bytes(
            &input,
            32,     // Request more colors
            8,
            None,
            None,
            false,
            true,
            5.0,    // Higher threshold = more aggressive deduplication
            false,
            false,
            0.90,
            4,
        );

        assert!(result_aggressive.is_ok());
        let (_, palette_aggressive) = result_aggressive.unwrap();

        // Test with conservative deduplication (lower delta-E)
        let result_conservative = pixelate_bytes(
            &input,
            32,
            8,
            None,
            None,
            false,
            true,
            1.0,    // Lower threshold = less deduplication
            false,
            false,
            0.90,
            4,
        );

        assert!(result_conservative.is_ok());
        let (_, palette_conservative) = result_conservative.unwrap();

        println!("Aggressive (Δ=5.0): {} colors", palette_aggressive.len());
        println!("Conservative (Δ=1.0): {} colors", palette_conservative.len());

        // Aggressive should have fewer or equal colors
        assert!(
            palette_aggressive.len() <= palette_conservative.len(),
            "Aggressive deduplication should result in fewer colors"
        );
    }
}
