//! Bounded offscreen capture of the actual UI through its production CPU rasterizer.
use crate::ui::Desktop;
use anyhow::{Result, ensure};
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

struct PresentedFrame {
    time: Duration,
    splash: bool,
    rgb: Vec<u8>,
}

/// Keeps only the opening and first desktop frame, then saves them after the native host exits.
pub(crate) struct StartupRecording {
    directory: PathBuf,
    start: Option<Instant>,
    dimensions: [u32; 2],
    resized: bool,
    frames: Vec<PresentedFrame>,
}

impl StartupRecording {
    pub(crate) fn new(directory: PathBuf) -> Result<Self> {
        ensure!(
            directory.is_absolute() && !directory.exists(),
            "Use a fresh absolute frame directory"
        );
        Ok(Self {
            directory,
            start: None,
            dimensions: [0; 2],
            resized: false,
            frames: Vec::new(),
        })
    }

    pub(crate) fn presented(
        &mut self,
        time: Instant,
        size: [u32; 2],
        splash: bool,
        bgra: &[[u8; 4]],
    ) {
        const MAX_FRAMES: usize = 76;
        const MIN_FRAME_INTERVAL: Duration = Duration::from_millis(30);
        const RECORDING_PIXEL_BUDGET: usize = 1_100_000;
        if self.frames.last().is_some_and(|frame| !frame.splash)
            || (self.frames.is_empty() && !splash)
        {
            return;
        }
        let start = *self.start.get_or_insert(time);
        let elapsed = time.saturating_duration_since(start);
        // Preserve the timestamp of the first Applications frame even if it is close to the last splash frame.
        if splash
            && (self.frames.len() >= MAX_FRAMES - 1
                || self
                    .frames
                    .last()
                    .is_some_and(|frame| elapsed.saturating_sub(frame.time) < MIN_FRAME_INTERVAL))
        {
            return;
        }
        let [width, height] = size;
        let mut step = 1;
        while (width / step) as usize * (height / step) as usize > RECORDING_PIXEL_BUDGET {
            step *= 2;
        }
        let dimensions = [width / step, height / step];
        if !self.frames.is_empty() && self.dimensions != dimensions {
            self.resized = true;
            return;
        }
        self.dimensions = dimensions;
        let mut rgb = Vec::with_capacity((self.dimensions[0] * self.dimensions[1] * 3) as usize);
        for y in 0..self.dimensions[1] {
            for x in 0..self.dimensions[0] {
                let [b, g, r, _] = bgra[((y * step) * width + x * step) as usize];
                rgb.extend_from_slice(&[r, g, b]);
            }
        }
        self.frames.push(PresentedFrame {
            time: elapsed,
            splash,
            rgb,
        });
    }

    pub(crate) fn save(self) -> Result<()> {
        ensure!(
            !self.resized,
            "The diagnostic window was resized during recording"
        );
        ensure!(
            self.frames.len() > 2 && self.frames.last().is_some_and(|frame| !frame.splash),
            "The native host did not present a complete opening sequence"
        );
        fs::create_dir(&self.directory)?;
        let mut timings = Vec::with_capacity(self.frames.len());
        for (index, frame) in self.frames.into_iter().enumerate() {
            let name = format!("frame-{index:03}.png");
            let path = self.directory.join(&name);
            write_rgb_png(&path, self.dimensions, &frame.rgb)?;
            timings.push(serde_json::json!({
                "file": name,
                "seconds": frame.time.as_secs_f64(),
                "splash": frame.splash,
            }));
        }
        fs::write(
            self.directory.join("frames.json"),
            serde_json::to_vec_pretty(&timings)?,
        )?;
        Ok(())
    }
}

fn write_rgb_png(path: &Path, dimensions: [u32; 2], pixels: &[u8]) -> Result<()> {
    let file = fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, dimensions[0], dimensions[1]);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    writer.finish()?;
    Ok(())
}

pub fn run(
    path: &Path,
    screen: &str,
    size: [u32; 2],
    scale: f32,
    theme: crate::settings::Theme,
) -> Result<()> {
    ensure!(
        path.is_absolute(),
        "Screenshot output must be an absolute path"
    );
    ensure!(
        (800..=2400).contains(&size[0])
            && (600..=1800).contains(&size[1])
            && (1.0..=2.0).contains(&scale),
        "Unsupported capture dimensions or scale"
    );
    let ctx = egui::Context::default();
    ctx.set_pixels_per_point(scale);
    let mut desktop = Desktop::preview(&ctx, screen)?;
    desktop.preview_theme(theme);
    let mut renderer = EguiSoftwareRender::new(ColorFieldOrder::Bgra);
    let width = (size[0] as f32 * scale).round() as usize;
    let height = (size[1] as f32 * scale).round() as usize;
    let mut pixels = vec![[0, 0, 0, 255]; width * height];
    let mut last_shapes = vec![];
    let mut stable = 0;
    let start = Instant::now();
    for frame in 0..12 {
        ensure!(
            start.elapsed() < Duration::from_secs(5),
            "Capture exceeded its readiness deadline"
        );
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0] as f32, size[1] as f32),
            )),
            time: Some(frame as f64 / 60.),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| desktop.update(ctx));
        if output.shapes == last_shapes && output.textures_delta.is_empty() {
            stable += 1;
        } else {
            stable = 0;
        }
        last_shapes = output.shapes.clone();
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        renderer.render(
            &mut BufferMutRef::new(&mut pixels, width, height),
            &primitives,
            &output.textures_delta,
            output.pixels_per_point,
        );
        if stable >= 2 {
            let mut rgb = Vec::with_capacity(width * height * 3);
            for pixel in &pixels {
                rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
            let parent = path
                .parent()
                .ok_or_else(|| anyhow::anyhow!("Missing screenshot parent"))?;
            fs::create_dir_all(parent)?;
            let temp = parent.join(format!("capture-{}.tmp", uuid::Uuid::new_v4()));
            write_rgb_png(&temp, [width as u32, height as u32], &rgb)?;
            fs::rename(temp, path)?;
            fs::write(
                path.with_extension("json"),
                serde_json::to_vec_pretty(
                    &serde_json::json!({"version":crate::VERSION,"backend":"production CPU rasterizer","surface":"client area, offscreen","screen":screen,"theme":theme,"scenario":"deterministic isolated fixtures; all actions disabled","physical_pixels":[width,height],"logical_size":size,"scale":scale,"frames":frame+1,"elapsed_ms":start.elapsed().as_millis()}),
                )?,
            )?;
            return Ok(());
        }
    }
    anyhow::bail!("Capture did not reach a stable layout within 12 frames")
}
