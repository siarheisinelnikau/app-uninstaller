//! Shared visual roles; no animations or decorative rendering in settled views.
use egui::{Color32, Context, FontId, TextStyle};
#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub surface: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub selection: Color32,
    pub border: Color32,
    control_border: Color32,
    hover: Color32,
    warning: Color32,
    error: Color32,
}
pub fn palette(theme: crate::settings::Theme) -> Palette {
    if theme == crate::settings::Theme::Dark {
        Palette {
            background: Color32::from_rgb(18, 23, 33),
            surface: Color32::from_rgb(26, 34, 47),
            text: Color32::from_rgb(235, 240, 250),
            muted: Color32::from_rgb(171, 183, 203),
            accent: Color32::from_rgb(54, 92, 159),
            accent_text: Color32::from_rgb(168, 198, 255),
            selection: Color32::from_rgb(37, 59, 91),
            border: Color32::from_rgb(55, 71, 93),
            control_border: Color32::from_rgb(104, 120, 146),
            hover: Color32::from_rgb(45, 60, 84),
            warning: Color32::from_rgb(243, 193, 115),
            error: Color32::from_rgb(255, 143, 159),
        }
    } else {
        Palette {
            background: Color32::from_rgb(242, 245, 250),
            surface: Color32::WHITE,
            text: Color32::from_rgb(28, 41, 64),
            muted: Color32::from_rgb(83, 99, 122),
            accent: Color32::from_rgb(45, 81, 148),
            accent_text: Color32::from_rgb(38, 75, 139),
            selection: Color32::from_rgb(223, 233, 252),
            border: Color32::from_rgb(201, 213, 230),
            control_border: Color32::from_rgb(126, 143, 169),
            hover: Color32::from_rgb(233, 239, 249),
            warning: Color32::from_rgb(134, 80, 13),
            error: Color32::from_rgb(158, 51, 71),
        }
    }
}

pub fn apply_theme(ctx: &Context, theme: crate::settings::Theme) {
    let colors = palette(theme);
    // Pin the saved preference: an OS ThemeChanged event must not select another style.
    ctx.set_theme(if theme == crate::settings::Theme::Dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    let mut visuals = if theme == crate::settings::Theme::Dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.widgets.noninteractive.fg_stroke.color = colors.text;
    visuals.widgets.noninteractive.bg_stroke.color = colors.border;
    for (widget, fill, border) in [
        (
            &mut visuals.widgets.inactive,
            colors.surface,
            colors.control_border,
        ),
        (
            &mut visuals.widgets.hovered,
            colors.hover,
            colors.control_border,
        ),
        (
            &mut visuals.widgets.active,
            colors.selection,
            colors.accent_text,
        ),
        (
            &mut visuals.widgets.open,
            colors.selection,
            colors.control_border,
        ),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = egui::Stroke::new(1_f32, border);
        widget.fg_stroke.color = colors.text;
        widget.corner_radius = egui::CornerRadius::same(4);
    }
    visuals.selection.bg_fill = colors.accent;
    visuals.selection.stroke.color = Color32::WHITE;
    visuals.hyperlink_color = colors.accent_text;
    visuals.warn_fg_color = colors.warning;
    visuals.error_fg_color = colors.error;
    visuals.panel_fill = colors.background;
    visuals.window_fill = colors.surface;
    visuals.window_stroke.color = colors.border;
    visuals.extreme_bg_color = colors.background;
    ctx.set_visuals(visuals);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(
        if theme == crate::settings::Theme::Dark {
            egui::SystemTheme::Dark
        } else {
            egui::SystemTheme::Light
        },
    ));
}

pub fn configure(ctx: &Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut bold = fonts.families[&egui::FontFamily::Proportional].clone();
    #[cfg(windows)]
    if let Ok(windows) = crate::command::windows_directory() {
        let directory = std::path::PathBuf::from(windows).join("Fonts");
        let read = |file: &str| {
            let path = directory.join(file);
            std::fs::metadata(&path)
                .is_ok_and(|metadata| metadata.len() < 2 * 1024 * 1024)
                .then(|| std::fs::read(path).ok())
                .flatten()
        };
        if let Some(bytes) = read("segoeui.ttf") {
            fonts.font_data.insert(
                "Windows UI".into(),
                egui::FontData::from_owned(bytes).into(),
            );
            for family in [
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default(),
                &mut bold,
            ] {
                family.insert(0, "Windows UI".into());
            }
            // The launch scene's title is set in the bold face when Windows has it.
            if let Some(bytes) = read("segoeuib.ttf") {
                fonts.font_data.insert(
                    "Windows UI Bold".into(),
                    egui::FontData::from_owned(bytes).into(),
                );
                bold.insert(0, "Windows UI Bold".into());
            }
        }
    }
    fonts
        .families
        .insert(egui::FontFamily::Name(crate::ui::TITLE_FAMILY.into()), bold);
    ctx.set_fonts(fonts);
    apply_theme(ctx, crate::settings::Theme::default());
    ctx.all_styles_mut(|style| {
        style.wrap_mode = Some(egui::TextWrapMode::Wrap);
        for (role, size) in [
            (TextStyle::Heading, 22.),
            (TextStyle::Body, 15.),
            (TextStyle::Button, 14.),
            (TextStyle::Small, 12.),
        ] {
            style.text_styles.insert(role, FontId::proportional(size));
        }
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::monospace(13.));
        style.spacing.item_spacing = egui::vec2(12., 10.);
        style.spacing.button_padding = egui::vec2(16., 9.);
        style.animation_time = 0.10;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_theme_and_typography_survive_opposite_os_theme_events() {
        let ctx = Context::default();
        configure(&ctx);
        for (saved, os_theme, expected) in [
            (
                crate::settings::Theme::Light,
                egui::Theme::Dark,
                egui::Theme::Light,
            ),
            (
                crate::settings::Theme::Dark,
                egui::Theme::Light,
                egui::Theme::Dark,
            ),
            (
                crate::settings::Theme::Light,
                egui::Theme::Dark,
                egui::Theme::Light,
            ),
        ] {
            apply_theme(&ctx, saved);
            let _ = ctx.run(
                egui::RawInput {
                    system_theme: Some(os_theme),
                    ..Default::default()
                },
                |ctx| {
                    assert_eq!(ctx.theme(), expected);
                    let style = ctx.style();
                    assert_eq!(
                        style.visuals.dark_mode,
                        saved == crate::settings::Theme::Dark
                    );
                    assert_eq!(style.visuals.panel_fill, palette(saved).background);
                    assert_eq!(style.visuals.window_fill, palette(saved).surface);
                    assert_eq!(style.text_styles[&TextStyle::Body].size, 15.);
                    assert_eq!(style.text_styles[&TextStyle::Heading].size, 22.);
                    assert_eq!(style.spacing.item_spacing, egui::vec2(12., 10.));
                    assert_eq!(style.spacing.button_padding, egui::vec2(16., 9.));
                },
            );
        }
    }
}
