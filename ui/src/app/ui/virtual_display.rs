//! Virtual device displays: a floating window that shows the
//! reconstructed output of a display decoder (SSD1306, ST7735, …).
//!
//! The window reads the binary stream from an analyzer's [`Output`],
//! feeds it to the matching [`VirtualDevice`], and renders the
//! framebuffer as a texture.

use crate::app::LaApp;
use crate::ui::Token;
use crate::ui::theme::ThemeExt;
use crate::ui::typography::Text;
use egui::{Align2, ColorImage, Context, Frame, TextureOptions, pos2, vec2};
use oxrok::decode::VirtualDevice;
use std::collections::HashMap;

/// Per-analyzer virtual device instance.
pub(crate) struct ActiveDisplay {
    device: Box<dyn VirtualDevice>,
    binary_class: usize,
    consumed: usize,
    texture: Option<egui::TextureHandle>,
}

/// UI state for virtual displays.
#[derive(Default)]
pub(crate) struct VirtualDisplayState {
    pub active: HashMap<u32, ActiveDisplay>,
}

impl LaApp {
    /// Renders virtual display windows for every active virtual device.
    pub(crate) fn virtual_displays(&mut self, ctx: &Context) {
        let Some(session) = &self.session else { return };

        let mut to_close = Vec::new();

        let analyzer_ids: Vec<u32> = self.ui.vdisplay.active.keys().copied().collect();

        for analyzer_id in analyzer_ids {
            let analyzer = session.analyzers.iter().find(|a| a.id == analyzer_id);
            let Some(analyzer) = analyzer else {
                to_close.push(analyzer_id);
                continue;
            };

            let out = &analyzer.out;
            let ad = self.ui.vdisplay.active.get_mut(&analyzer_id).unwrap();

            let bin = out.binary.read();
            if let Some(stream) = bin.get(ad.binary_class) {
                if stream.bytes.len() > ad.consumed {
                    ad.device.feed(&stream.bytes[ad.consumed..]);
                    ad.consumed = stream.bytes.len();
                }
            }
            drop(bin);

            let info = ad.device.info();
            let fb = ad.device.framebuffer();
            let rgba = fb.to_rgba();
            let image = ColorImage::from_rgba_unmultiplied([fb.width as usize, fb.height as usize], &rgba);
            let tex = ad.texture.get_or_insert_with(|| {
                ctx.load_texture(format!("vdev_{}", info.id), image.clone(), TextureOptions::NEAREST)
            });
            tex.set(image, TextureOptions::NEAREST);

            let title = format!("{} — {}", info.name, analyzer.name);
            let scale = 3.0_f32;
            let img_w = fb.width as f32 * scale;
            let img_h = fb.height as f32 * scale;

            let mut open = true;
            egui::Window::new(&title)
                .id(egui::Id::unique(("vdev", analyzer_id)))
                .open(&mut open)
                .resizable(false)
                .default_size([img_w + 16.0, img_h + 48.0])
                .frame(Frame::new().fill(ctx.la_theme().color(Token::Card)))
                .show(ctx, |ui| {
                    let theme = ui.la_theme();
                    let (rect, _) = ui.allocate_exact_size(vec2(img_w, img_h), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
                    ui.painter().image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );

                    ui.add_space(4.0);
                    let status = format!("{}\u{00d7}{} \u{2022} {} bytes", fb.width, fb.height, ad.consumed,);
                    ui.painter().text(
                        pos2(rect.left(), rect.bottom() + 6.0),
                        Align2::LEFT_TOP,
                        &status,
                        Text::Caption.font_id(),
                        theme.color(Token::Ink3),
                    );
                    ui.allocate_space(vec2(img_w, 18.0));
                });

            if !open {
                to_close.push(analyzer_id);
            }
        }

        for id in to_close {
            self.ui.vdisplay.active.remove(&id);
        }
    }

    /// Opens a virtual display for the given analyzer, if its decoder
    /// has a matching virtual device.
    pub(crate) fn open_virtual_display(&mut self, analyzer_id: u32) {
        let Some(session) = &self.session else { return };
        let analyzer = session.analyzers.iter().find(|a| a.id == analyzer_id);
        let Some(analyzer) = analyzer else { return };

        if let Some(def) = self.vdev_registry.for_decoder(&analyzer.decoder) {
            let device = (def.new)();
            self.ui.vdisplay.active.insert(
                analyzer_id,
                ActiveDisplay { binary_class: def.info.binary_class, device, consumed: 0, texture: None },
            );
        }
    }

    /// Whether the given analyzer has a virtual device available.
    pub(crate) fn has_virtual_device(&self, decoder_id: &str) -> bool {
        self.vdev_registry.for_decoder(decoder_id).is_some()
    }
}
