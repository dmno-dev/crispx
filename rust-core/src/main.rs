use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "crispx", about = "Optimize pixel art images")]
struct Args {
    /// Input image path
    #[arg(short, long)]
    input: PathBuf,

    /// Output directory for debug images
    #[arg(short, long, default_value = "sample-output")]
    output: PathBuf,

    /// Edge threshold (0.0–1.0, default auto)
    #[arg(long)]
    edge_threshold: Option<f32>,

    /// Max size to check (default: auto based on image size)
    #[arg(long)]
    max_size: Option<u32>,

    /// Color merge threshold - higher merges more aggressively (default: 50)
    #[arg(long, default_value = "50")]
    merge_threshold: u32,

    /// Max colors via median-cut (optional, applied after spatial merge)
    #[arg(long)]
    colors: Option<u32>,
}

fn main() -> Result<()> {
    let args = Args::parse();

    println!("Loading image: {}", args.input.display());
    let img = image::open(&args.input)?.to_rgb8();
    let (w, h) = img.dimensions();
    println!("Image size: {}x{}", w, h);

    std::fs::create_dir_all(&args.output)?;

    let result = crispx::process(
        &img,
        args.edge_threshold,
        args.max_size,
        args.merge_threshold,
        args.colors,
        false,
    );

    println!("Optimal Opixel size: {} px", result.optimal_size);
    println!("Total detected squares: {}", result.num_squares);

    // Write output
    let output_path = args.output.join("output.png");
    std::fs::write(&output_path, &result.png_data)?;
    println!("Saved: output.png ({}x{})", result.grid_width, result.grid_height);

    Ok(())
}
