use cloudkey_display::{validate_page, Renderer, HEIGHT, WIDTH};
use serde_json::Value;
use std::time::Instant;

const FPS: f64 = 25.0;
const WARMUP_FRAMES: usize = 250;
const DEFAULT_FRAMES: usize = 5_000;

fn main() -> Result<(), String> {
    let frames = std::env::args()
        .nth(1)
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| "frame count must be a positive integer".to_owned())
        })
        .transpose()?
        .unwrap_or(DEFAULT_FRAMES);
    if frames == 0 {
        return Err("frame count must be a positive integer".into());
    }

    let raw: Value = serde_json::from_str(include_str!("../../../../examples/scene-page.json"))
        .map_err(|error| error.to_string())?;
    let page = validate_page(&raw, "scene-benchmark", 0.0)?;
    let renderer = Renderer::bundled();
    let mut pixels = vec![0; WIDTH * HEIGHT];
    for index in 0..WARMUP_FRAMES {
        renderer.render_into(&mut pixels, &page.data, index as f64 / FPS);
        std::hint::black_box(pixels.as_slice());
    }

    let start = Instant::now();
    for index in 0..frames {
        let frame_number = WARMUP_FRAMES + index;
        renderer.render_into(&mut pixels, &page.data, frame_number as f64 / FPS);
        std::hint::black_box(pixels.as_slice());
    }
    let elapsed = start.elapsed().as_secs_f64();
    let milliseconds_per_frame = elapsed * 1000.0 / frames as f64;
    println!(
        "Rendered {frames} frames: {milliseconds_per_frame:.3} ms/frame, {:.1} frames/s ({}x{} scene)",
        1000.0 / milliseconds_per_frame,
        WIDTH,
        HEIGHT
    );
    Ok(())
}
