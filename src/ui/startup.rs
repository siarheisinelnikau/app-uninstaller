//! The first desktop view, shown while Windows registrations are being loaded.

use crate::{design, settings::Settings};
use egui::{Context, RichText, TextureId, vec2};

pub(super) fn show(ctx: &Context, settings: &Settings, mark: TextureId) {
    let colors = design::palette(settings.theme);
    let l = settings.language;
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(colors.background).inner_margin(24.))
        .show(ctx, |ui| {
            let leading_space = (ui.available_height() - 172.) / 2.;
            ui.add_space(leading_space.max(0.));
            ui.vertical_centered(|ui| {
                ui.image((mark, vec2(112., 112.)));
                ui.heading(
                    RichText::new("AppUninstaller")
                        .strong()
                        .color(colors.accent_text),
                );
                ui.label(
                    RichText::new(l.text("Loading installed applications…")).color(colors.muted),
                );
            });
        });
}
