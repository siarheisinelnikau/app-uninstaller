//! A finite opening scene, drawn by the same CPU renderer as the desktop.

use crate::{design, settings::Settings};
use egui::{
    Align, Color32, Context, Layout, Rect, RichText, Stroke, StrokeKind, TextureHandle, TextureId,
    UiBuilder, pos2, vec2,
};
use std::{io::Cursor, time::Duration};

const DURATION: f64 = 1.18;
// This only affects the opening. The window host still coalesces frames and sleeps when hidden.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);

#[derive(Default)]
enum Playback {
    Pending,
    Live(f64),
    Still(f32),
    #[default]
    Complete,
}

#[derive(Default)]
pub(super) struct Splash {
    playback: Playback,
    archive: Option<TextureHandle>,
    attempted_artwork: bool,
    pub(super) drawn: bool,
}

impl Splash {
    pub(super) fn start(&mut self) {
        self.playback = Playback::Pending;
    }

    pub(super) fn freeze(&mut self, progress: f32) {
        self.playback = Playback::Still(progress);
    }

    fn dismiss(&mut self) {
        self.playback = Playback::Complete;
    }

    fn frame(&mut self, now: f64, enabled: bool, reduced_motion: bool) -> Option<(f32, bool)> {
        if !enabled || reduced_motion {
            self.dismiss();
        }
        match self.playback {
            Playback::Pending => {
                self.playback = Playback::Live(now);
                Some((0., true))
            }
            Playback::Live(start) if now - start < DURATION => {
                Some((((now - start).max(0.) / DURATION) as f32, true))
            }
            Playback::Still(progress) => Some((progress, false)),
            _ => {
                self.dismiss();
                None
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &Context,
        settings: &Settings,
        mark: TextureId,
        loading_inventory: bool,
        reduced_motion: bool,
    ) -> bool {
        let now = ctx.input(|input| input.time);
        let frame = self.frame(now, settings.show_splash_on_launch, reduced_motion);
        self.drawn = false;
        if let Some((progress, live)) = frame {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.dismiss();
            } else {
                if !self.attempted_artwork {
                    self.attempted_artwork = true;
                    self.archive = load_archive(ctx);
                }
                self.drawn = true;
                let skip = scene(
                    ctx,
                    settings,
                    mark,
                    self.archive.as_ref().map(TextureHandle::id),
                    loading_inventory,
                    progress,
                );
                if skip {
                    self.dismiss();
                    ctx.request_repaint();
                } else if live {
                    let remaining = Duration::from_secs_f64(DURATION * (1. - f64::from(progress)));
                    ctx.request_repaint_after(FRAME_INTERVAL.min(remaining));
                }
                return true;
            }
        }
        self.archive = None;
        false
    }
}

fn load_archive(ctx: &Context) -> Option<TextureHandle> {
    let data = include_bytes!("../../assets/startup-archive.png");
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    if frame.color_type != png::ColorType::Rgb {
        return None;
    }
    let image = egui::ColorImage::from_rgb(
        [frame.width as usize, frame.height as usize],
        &pixels[..frame.buffer_size()],
    );
    Some(ctx.load_texture("startup-archive", image, egui::TextureOptions::LINEAR))
}

fn ease(progress: f32, start: f32, end: f32) -> f32 {
    let t = ((progress - start) / (end - start)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn scene(
    ctx: &Context,
    settings: &Settings,
    mark: TextureId,
    archive: Option<TextureId>,
    loading_inventory: bool,
    progress: f32,
) -> bool {
    let colors = design::palette(settings.theme);
    let l = settings.language;
    let lift = ease(progress, 0.06, 0.42);
    let travel = ease(progress, 0.38, 0.77);
    let handoff = ease(progress, 0.77, 1.);
    let ink = Color32::from_rgb(25, 38, 56);
    let amber = Color32::from_rgb(243, 181, 126);
    let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(colors.background))
        .show(ctx, |ui| {
            let screen = ui.max_rect();
            let margin = screen.width() * 0.052;
            let image_width = screen.width() * 0.59;
            let image_height = image_width * 0.625;
            let image = Rect::from_min_size(
                pos2(
                    screen.right() - margin - image_width,
                    screen.center().y - image_height * 0.5,
                ),
                vec2(image_width, image_height),
            );
            let reveal = Rect::from_min_max(
                pos2(image.left() + image.width() * handoff, image.top()),
                image.right_bottom(),
            );
            let painter = ui.painter();
            let plate = painter.with_clip_rect(reveal);
            plate.rect_filled(image, 0., ink);
            if let Some(texture) = archive {
                // Small parallax keeps the stationary panel and the traveling card distinct.
                let art = image.expand(5.).translate(vec2(-6. * travel, 4. * lift));
                plate.image(texture, art, uv, Color32::WHITE);
            }
            plate.rect_stroke(image, 0., Stroke::new(1., colors.muted), StrokeKind::Inside);

            let slot = pos2(
                image.left() + 0.43 * image_width,
                image.top() + 0.54 * image_height,
            );
            let center = slot
                + vec2(
                    image_width * (0.26 * travel + 0.33 * handoff),
                    -image_height * (0.18 * lift + 0.14 * travel + 0.16 * handoff),
                );
            let card_width = image_width * (0.186 + 0.061 * lift - 0.03 * travel);
            let card = Rect::from_center_size(center, vec2(card_width, card_width * 0.55));
            paint_inventory_card(&plate, card, lift, travel, ink, amber);

            let opening_text = pos2(screen.left() + margin, screen.center().y - 72.);
            let title_pos = opening_text.lerp(screen.min + vec2(72., 16.), handoff);
            let badge = (opening_text + vec2(15., -34.)).lerp(screen.min + vec2(42., 29.), handoff);
            painter.image(
                mark,
                Rect::from_center_size(badge, vec2(32., 32.)),
                uv,
                Color32::WHITE,
            );
            let text_width = (image.left() - opening_text.x - 26.).max(230.);
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(title_pos, vec2(text_width, 154.)))
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.set_width(text_width);
                    ui.label(
                        RichText::new("AppUninstaller")
                            .strong()
                            .size(egui::lerp(39.0..=24.0, handoff))
                            .color(colors.text),
                    );
                    if handoff > 0.55 {
                        return false;
                    }
                    ui.label(
                        RichText::new(l.text(if loading_inventory {
                            "Loading installed applications…"
                        } else {
                            "Installed applications"
                        }))
                        .color(colors.muted),
                    );
                    ui.add_space(8.);
                    ui.button(l.text("Skip animation")).clicked()
                },
            )
            .inner
        })
        .inner
}

fn paint_inventory_card(
    painter: &egui::Painter,
    card: Rect,
    lift: f32,
    travel: f32,
    ink: Color32,
    amber: Color32,
) {
    let shadow = card.translate(vec2(6. + 9. * lift, 8. + 12. * lift));
    painter.rect_filled(shadow, 9., Color32::BLACK.gamma_multiply(0.35));
    painter.rect_filled(card, 9., ink);
    painter.rect_stroke(card, 9., Stroke::new(1.5, amber), StrokeKind::Inside);

    let origin = card.min + vec2(card.width() * 0.1, card.height() * 0.24);
    let glyph_size = card.height() * 0.5;
    let glyph = Rect::from_min_size(origin, vec2(glyph_size, glyph_size));
    let blue = Color32::from_rgb(157, 196, 233);
    painter.rect_filled(glyph, 5., blue);
    let window = glyph.shrink(glyph_size * 0.21);
    painter.rect_stroke(window, 2., Stroke::new(1.3, ink), StrokeKind::Inside);
    let window_line = window.min + vec2(0., window.height() * 0.34);
    painter.line_segment(
        [window_line, window_line + vec2(window.width(), 0.)],
        Stroke::new(1.2, ink),
    );
    let row = origin + vec2(glyph_size + card.width() * 0.075, glyph_size * 0.29);
    for (offset, width) in [(0., 0.26), (glyph_size * 0.35, 0.18)] {
        let start = row + vec2(0., offset);
        painter.line_segment(
            [start, start + vec2(card.width() * width, 0.)],
            Stroke::new(2., blue),
        );
    }

    let remove = pos2(card.right() - card.width() * 0.135, card.center().y);
    let radius = card.height() * 0.15;
    painter.circle_filled(remove, radius, amber.gamma_multiply(0.25 + 0.75 * travel));
    painter.line_segment(
        [
            remove - vec2(radius * 0.55, 0.),
            remove + vec2(radius * 0.55, 0.),
        ],
        Stroke::new(2., if travel > 0.55 { ink } else { amber }),
    );
}

#[cfg(windows)]
pub(super) fn windows_reduces_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };

    let mut enabled = 0i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes a Win32 BOOL to the supplied pointer.
    let success = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        )
    };
    success == 0 || enabled == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_finishes_and_disabled_or_reduced_motion_never_starts() {
        let mut splash = Splash::default();
        splash.start();
        assert_eq!(splash.frame(2., true, false), Some((0., true)));
        assert!(splash.frame(3., true, false).unwrap().0 > 0.77);
        assert_eq!(splash.frame(3.19, true, false), None);
        assert_eq!(splash.frame(6., true, false), None);
        splash.start();
        assert_eq!(splash.frame(0., false, false), None);
        splash.start();
        assert_eq!(splash.frame(0., true, true), None);
    }

    #[test]
    fn bundled_archive_decodes() {
        assert!(load_archive(&Context::default()).is_some());
    }
}
