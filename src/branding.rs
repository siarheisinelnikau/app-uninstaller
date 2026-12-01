//! The window uses the same original artwork as the executable resource.
pub fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: crate::icon_pixels::rgba(32),
        width: 32,
        height: 32,
    }
}

pub(crate) fn load_mark(ctx: &egui::Context) -> egui::TextureHandle {
    let rgba = crate::icon_pixels::rgba(128);
    ctx.load_texture(
        "application-mark",
        egui::ColorImage::from_rgba_unmultiplied([128, 128], &rgba),
        egui::TextureOptions::LINEAR,
    )
}
