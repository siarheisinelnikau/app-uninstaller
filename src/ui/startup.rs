//! The launch scene uses the same CPU renderer as the desktop.

use crate::{
    design,
    settings::{Settings, Theme},
};
use egui::{
    Color32, Context, LayerId, Mesh, Rect, RichText, Sense, TextureHandle, TextureId, UiBuilder,
    Vec2, emath::Rot2, pos2, vec2,
};
use std::{io::Cursor, time::Duration};

const DURATION: f64 = 1.94;
const HANDOFF_START: f32 = 0.74;
const FRAME_INTERVAL: Duration = Duration::from_millis(32);
const UV: Rect = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));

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
    artwork: Option<Artwork>,
    attempted_artwork: bool,
    pub(super) drawn: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Frame(f32);

impl Frame {
    pub(super) fn reveals_desktop(self) -> bool {
        self.0 >= HANDOFF_START
    }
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
        self.artwork = None;
    }

    #[cfg(any(windows, test))]
    pub(super) fn presented(&mut self, ctx: &Context, render_time: Duration) {
        if matches!(self.playback, Playback::Pending) {
            let frame_time = ctx.input(|input| input.time);
            self.playback = Playback::Live(frame_time + render_time.as_secs_f64());
            ctx.request_repaint_after(FRAME_INTERVAL);
        }
    }

    pub(super) fn begin_frame(
        &mut self,
        ctx: &Context,
        settings: &Settings,
        reduced_motion: bool,
    ) -> Option<Frame> {
        self.drawn = false;
        if !settings.show_splash_on_launch
            || reduced_motion
            || (!matches!(self.playback, Playback::Complete)
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
        {
            self.dismiss();
        }
        let now = ctx.input(|input| input.time);
        match self.playback {
            Playback::Pending => Some(Frame(0.)),
            Playback::Live(start) if now - start < DURATION => {
                let elapsed = (now - start).max(0.);
                let remaining = Duration::from_secs_f64(DURATION - elapsed);
                ctx.request_repaint_after(FRAME_INTERVAL.min(remaining));
                Some(Frame((elapsed / DURATION) as f32))
            }
            Playback::Still(progress) => Some(Frame(progress)),
            _ => {
                self.dismiss();
                None
            }
        }
    }

    pub(super) fn paint(
        &mut self,
        ctx: &Context,
        settings: &Settings,
        mark: TextureId,
        loading_inventory: bool,
        frame: Frame,
        first_row_center: Option<egui::Pos2>,
    ) {
        if !self.attempted_artwork {
            self.attempted_artwork = true;
            self.artwork = Artwork::load(ctx);
        }
        self.drawn = true;
        if scene(
            ctx,
            settings,
            mark,
            self.artwork.as_ref(),
            loading_inventory,
            frame.0,
            first_row_center,
        ) {
            self.dismiss();
            ctx.request_discard("Skip the launch scene");
        }
    }
}

struct Artwork {
    drawer: TextureHandle,
    card: TextureHandle,
    stack: TextureHandle,
}

impl Artwork {
    fn load(ctx: &Context) -> Option<Self> {
        Some(Self {
            drawer: load_sprite(
                ctx,
                "startup-drawer",
                include_bytes!("../../assets/startup-drawer.png"),
            )?,
            card: load_sprite(
                ctx,
                "startup-card",
                include_bytes!("../../assets/startup-card.png"),
            )?,
            stack: load_sprite(
                ctx,
                "startup-stack",
                include_bytes!("../../assets/startup-stack.png"),
            )?,
        })
    }
}

fn load_sprite(ctx: &Context, name: &str, data: &[u8]) -> Option<TextureHandle> {
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    if frame.color_type != png::ColorType::Rgba {
        return None;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [frame.width as usize, frame.height as usize],
        &pixels[..frame.buffer_size()],
    );
    Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
}

fn ease(progress: f32, start: f32, end: f32) -> f32 {
    let t = ((progress - start) / (end - start)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn scene(
    ctx: &Context,
    settings: &Settings,
    mark: TextureId,
    art: Option<&Artwork>,
    loading_inventory: bool,
    progress: f32,
    first_row_center: Option<egui::Pos2>,
) -> bool {
    let screen = ctx.content_rect();
    let size = screen.size();
    let at = |x, y| screen.min + vec2(size.x * x, size.y * y);
    let unit = size.x.min(size.y * 1.52);
    let lift = ease(progress, 0.04, 0.48);
    let arc = ease(progress, 0.38, HANDOFF_START);
    let retreat = ease(progress, 0.23, 0.87);
    let drawer_scale = ease(progress, 0.23, HANDOFF_START);
    let wipe = ease(progress, HANDOFF_START, 0.99);
    let merge = ease(progress, HANDOFF_START, 1.);
    let title_opacity = 1. - ease(progress, 0.72, 0.90);
    let colors = design::palette(settings.theme);
    let studio_light = match settings.theme {
        Theme::Dark => Color32::from_rgb(36, 49, 71),
        Theme::Light => Color32::from_rgb(224, 231, 245),
    };
    let curtain = Rect::from_min_max(screen.min, at(1. - wipe, 1.));

    let layer = LayerId::new(egui::Order::Foreground, egui::Id::new("launch-scene"));
    let painter = ctx.layer_painter(layer);
    let plate = painter.with_clip_rect(curtain);
    paint_gradient(
        &plate,
        screen,
        [
            colors.background,
            studio_light,
            colors.background,
            colors.surface,
        ],
    );
    if wipe > 0. {
        let edge = curtain.right();
        let shade = Color32::from_black_alpha((73. * (1. - wipe)) as u8);
        let clear = Color32::TRANSPARENT;
        paint_gradient(
            &painter,
            Rect::from_min_max(
                pos2(edge, screen.top()),
                pos2((edge + 22.).min(screen.right()), screen.bottom()),
            ),
            [shade, clear, clear, shade],
        );
    }

    let drawer_center = at(0.485 + 0.26 * retreat, 0.63 + 0.17 * retreat);
    let drawer_width = unit * (0.50 - 0.06 * drawer_scale);
    let drawer = Rect::from_center_size(drawer_center, vec2(drawer_width, drawer_width * 0.805));
    let stack_width = drawer_width * (0.80 - 0.06 * lift);
    let stack = Rect::from_center_size(
        drawer_center
            + vec2(
                -drawer_width * 0.03 * lift,
                -drawer_width * (0.04 + 0.05 * lift),
            ),
        vec2(stack_width, stack_width * 0.733),
    );
    let lip = Rect::from_min_max(
        pos2(drawer.left(), drawer.top() + drawer.height() * 0.69),
        drawer.right_bottom(),
    );

    let destination = first_row_center.unwrap_or(screen.min + vec2(size.x * 0.255, 330.));
    let center = at(
        0.482 - 0.065 * lift + 0.174 * arc,
        0.64 - 0.335 * lift + 0.036 * arc,
    )
    .lerp(destination, merge);
    let width = unit * (0.355 + 0.12 * lift + 0.025 * arc);
    let card = Rect::from_center_size(center, vec2(width, width * 0.516));
    let angle = -0.018 - 0.12 * lift + 0.138 * arc;
    if let Some(art) = art {
        plate.image(art.drawer.id(), drawer, UV, Color32::WHITE);
        plate.image(art.stack.id(), stack, UV, Color32::WHITE);
        let card_painter = if wipe == 0. { &plate } else { &painter };
        draw_card(card_painter, card, art.card.id(), angle, merge);
        if lift < 0.8 {
            plate
                .with_clip_rect(lip)
                .image(art.drawer.id(), drawer, UV, Color32::WHITE);
        }
    }

    let brand = at(0.05, 0.085);
    plate.image(
        mark,
        Rect::from_center_size(brand + vec2(14., 3.), vec2(28., 28.)),
        UV,
        Color32::WHITE.gamma_multiply(title_opacity),
    );
    plate.text(
        brand + vec2(42., 0.),
        egui::Align2::LEFT_CENTER,
        "AppUninstaller",
        egui::FontId::proportional(27.),
        colors.text.gamma_multiply(title_opacity),
    );
    if loading_inventory {
        plate.text(
            brand + vec2(42., 29.),
            egui::Align2::LEFT_CENTER,
            settings.language.text("Loading installed applications…"),
            egui::FontId::proportional(14.),
            colors.muted.gamma_multiply(title_opacity),
        );
    }

    egui::Area::new(layer.id)
        .fixed_pos(screen.min)
        .default_size(size)
        .constrain(false)
        .fade_in(false)
        .order(layer.order)
        .sense(Sense::click())
        .show(ctx, |ui| {
            ui.set_min_size(size);
            if ui.is_sizing_pass() {
                ctx.request_discard("Lay out the launch controls before presentation");
            }
            let skip_position = at(0.05, 0.885);
            ui.scope_builder(
                UiBuilder::new().max_rect(Rect::from_min_size(skip_position, vec2(245., 32.))),
                |ui| {
                    ui.set_opacity(1. - ease(progress, 0.82, 0.96));
                    ui.add(
                        egui::Button::new(
                            RichText::new(settings.language.text("Skip animation"))
                                .color(colors.text),
                        )
                        .corner_radius(6)
                        .fill(colors.surface)
                        .stroke(egui::Stroke::new(1., studio_light)),
                    )
                    .clicked()
                },
            )
            .inner
        })
        .inner
}

fn paint_gradient(painter: &egui::Painter, rect: Rect, colors: [Color32; 4]) {
    let mut mesh = Mesh::default();
    for (point, color) in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .into_iter()
    .zip(colors)
    {
        mesh.colored_vertex(point, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn draw_card(painter: &egui::Painter, card: Rect, id: TextureId, angle: f32, merge: f32) {
    let rotation = Rot2::from_angle(angle);
    let points = [
        card.left_top(),
        card.right_top(),
        card.right_bottom(),
        card.left_bottom(),
    ]
    .map(|point| card.center() + rotation * (point - card.center()));
    let opacity = 1. - merge;
    let shadow_offset = Vec2::new(8., 14.);
    let shadow = points.map(|point| point + shadow_offset);
    painter.add(egui::Shape::convex_polygon(
        shadow.to_vec(),
        Color32::from_black_alpha((70. * opacity) as u8),
        egui::Stroke::NONE,
    ));
    let mut mesh = Mesh::with_texture(id);
    for (pos, uv) in points.into_iter().zip([
        UV.left_top(),
        UV.right_top(),
        UV.right_bottom(),
        UV.left_bottom(),
    ]) {
        mesh.vertices.push(egui::epaint::Vertex {
            pos,
            uv,
            color: Color32::WHITE.gamma_multiply(opacity),
        });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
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
    fn opening_clock_waits_for_presentation_and_honors_motion_preferences() {
        let ctx = Context::default();
        let settings = Settings::default();
        let mut splash = Splash::default();
        splash.start();
        let _ = ctx.run(
            egui::RawInput {
                time: Some(5.),
                ..Default::default()
            },
            |ctx| {
                assert_eq!(splash.begin_frame(ctx, &settings, false).unwrap().0, 0.);
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                time: Some(7.),
                ..Default::default()
            },
            |ctx| {
                assert_eq!(splash.begin_frame(ctx, &settings, false).unwrap().0, 0.);
            },
        );
        splash.presented(&ctx, Duration::from_millis(100));
        let _ = ctx.run(
            egui::RawInput {
                time: Some(8.7),
                ..Default::default()
            },
            |ctx| {
                assert!(
                    splash
                        .begin_frame(ctx, &settings, false)
                        .unwrap()
                        .reveals_desktop()
                );
            },
        );
        let _ = ctx.run(
            egui::RawInput {
                time: Some(9.1),
                ..Default::default()
            },
            |ctx| {
                assert!(splash.begin_frame(ctx, &settings, false).is_none());
            },
        );
        splash.start();
        assert!(
            splash
                .begin_frame(
                    &ctx,
                    &Settings {
                        show_splash_on_launch: false,
                        ..settings.clone()
                    },
                    false
                )
                .is_none()
        );
        splash.start();
        assert!(splash.begin_frame(&ctx, &settings, true).is_none());
    }

    #[test]
    fn bundled_archive_layers_decode() {
        assert!(Artwork::load(&Context::default()).is_some());
    }

    #[test]
    fn archive_layers_keep_their_dimensions_through_the_handoff() {
        let ctx = Context::default();
        let settings = Settings::default();
        let artwork = Artwork::load(&ctx).unwrap();
        let texture_ids = [artwork.card.id(), artwork.drawer.id(), artwork.stack.id()];
        let size_at = |progress, destination| {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1120., 760.))),
                    ..Default::default()
                },
                |ctx| {
                    scene(
                        ctx,
                        &settings,
                        TextureId::default(),
                        Some(&artwork),
                        false,
                        progress,
                        Some(destination),
                    );
                },
            );
            texture_ids.map(|id| {
                let mesh = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Mesh(mesh) if mesh.texture_id == id => Some(mesh),
                        _ => None,
                    })
                    .unwrap();
                let origin = mesh.vertices[0].pos;
                [
                    origin.distance(mesh.vertices[1].pos),
                    origin.distance(mesh.vertices[3].pos),
                ]
            })
        };
        let before = size_at(HANDOFF_START, pos2(290., 330.));
        for progress in [0.85, 0.96] {
            let after = size_at(progress, pos2(300., 355.));
            for (start, end) in before.into_iter().zip(after) {
                for (a, b) in start.into_iter().zip(end) {
                    assert!((a - b).abs() < 0.002, "Layer changed size from {a} to {b}");
                }
            }
        }
    }
}
