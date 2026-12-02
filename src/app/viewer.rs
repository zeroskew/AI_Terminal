//! The image viewer and toasts.

use super::*;

impl App {
    pub(super) fn viewer(&mut self, ctx: &egui::Context) {
        let Some(v) = &mut self.viewer else { return };
        // Arrow keys, Home/End and the mouse's back/forward buttons step through the session's
        // pasted images.
        let total = v.list.len();
        let last = total.saturating_sub(1);
        v.idx = v.idx.min(last);
        ctx.input(|inp| {
            if (inp.key_pressed(Key::ArrowLeft) || inp.pointer.button_pressed(egui::PointerButton::Extra1)) && v.idx > 0 {
                v.idx -= 1;
            }
            if (inp.key_pressed(Key::ArrowRight) || inp.pointer.button_pressed(egui::PointerButton::Extra2)) && v.idx < last {
                v.idx += 1;
            }
            if inp.key_pressed(Key::Home) {
                v.idx = 0;
            }
            if inp.key_pressed(Key::End) {
                v.idx = last;
            }
        });
        let Some(path) = v.list.get(v.idx).cloned() else {
            self.viewer = None;
            return;
        };
        let i = v.idx;
        let mut step: isize = 0;
        let mut zoom_fit = v.zoom_fit;
        let last_shown = v.last_shown;
        let neighbours: Vec<PathBuf> = [i.wrapping_sub(1), i + 1, i + 2].iter().filter_map(|&j| v.list.get(j).cloned()).collect();
        let screen = ctx.content_rect();
        let max = Vec2::new(screen.width() * 0.86, screen.height() * 0.8);
        // Load the images either side ahead of time (at the size they'll be drawn), so stepping
        // shows them at once instead of a "Loading…" frame and a blurry-then-sharp swap.
        for n in &neighbours {
            if let Slot::Ready { size, .. } = self.cache.get(ctx, n) {
                let shown = fitted(*size, zoom_fit, max);
                let _ = self.cache.texture_for(ctx, n, shown * ctx.pixels_per_point());
            }
        }
        let mut close = false;
        let mut copy_path = false;
        let mut copy_image = false;
        // The image is drawn at its fitted size; ask for a Lanczos copy of exactly that size.
        let slot_info = match self.cache.get(ctx, &path) {
            Slot::Ready { size, bytes, .. } => Some((*size, *bytes)),
            _ => None,
        }
        .and_then(|(size, bytes)| self.cache.texture_for(ctx, &path, fitted(size, zoom_fit, max) * ctx.pixels_per_point()).map(|t| (t, size, bytes)));
        let mut shown_size = None;
        // No fade-in: it would replay whenever the modal is rebuilt.
        let viewer_id = egui::Id::unique("viewer");
        let modal = egui::Modal::new(viewer_id).area(egui::Modal::default_area(viewer_id).fade_in(false)).frame(egui::Frame::new().fill(PANEL).corner_radius(10).stroke(Stroke::new(1.0, BORDER)).inner_margin(12)).show(ctx, |ui| {
            ui.set_max_width(max.x);
            ui.horizontal(|ui| {
                widgets::paint_icon(ui.painter(), Icon::Image, ui.cursor().min + Vec2::new(8.0, 10.0), 14.0, TEXT_DIM);
                ui.add_space(20.0);
                ui.label(RichText::new(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).family(bold()).color(TEXT));
                if let Some((_, size, bytes)) = slot_info {
                    ui.label(RichText::new(format!("{}×{}  ·  {}", size[0], size[1], images::human_size(bytes))).color(TEXT_DIM).size(12.5));
                }
                if total > 1 {
                    ui.add_space(6.0);
                    if nav_button(ui, true, i > 0) {
                        step = -1;
                    }
                    ui.label(RichText::new(format!("{} / {total}", i + 1)).color(TEXT_DIM).size(12.5));
                    if nav_button(ui, false, i < total - 1) {
                        step = 1;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::corner_close_button(ui, 12.0).clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(6.0);
            match slot_info {
                Some((tex, size, _)) => {
                    let shown = fitted(size, zoom_fit, max);
                    shown_size = Some(shown);
                    // Claim the image's full size up front: left to itself the scroll area sizes to
                    // the space the modal had last frame, so the window would grow over several
                    // frames towards a bigger image.
                    let view = shown.min(max - Vec2::new(0.0, 70.0));
                    egui::ScrollArea::both().max_width(max.x).max_height(max.y - 70.0).min_scrolled_width(view.x).min_scrolled_height(view.y).show_hinted(ui, |ui| {
                        let r = ui.add(egui::Image::new((tex, shown)).sense(Sense::click()));
                        if r.clicked() {
                            zoom_fit = !zoom_fit;
                        }
                        r.on_hover_text(if zoom_fit { "Click for actual size" } else { "Click to fit" });
                    });
                }
                None => {
                    // Keep the previous image's footprint while this one loads, so the window
                    // doesn't collapse and spring back.
                    let msg = match self.cache.get(ctx, &path) {
                        Slot::Failed(e) => format!("Can't load the image: {e}"),
                        _ => "Loading…".into(),
                    };
                    let (rect, _) = ui.allocate_exact_size(last_shown.unwrap_or(Vec2::new(480.0, 270.0)).min(max - Vec2::new(0.0, 70.0)), Sense::hover());
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(13.0), TEXT_DIM);
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(path.display().to_string()).color(TEXT_FAINT).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Open").on_hover_text("Open in the default image viewer").clicked() {
                        let _ = std::process::Command::new("explorer.exe").arg(&path).spawn();
                    }
                    if ui.button("Show in folder").clicked() {
                        let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn();
                    }
                    if ui.button("Copy image").clicked() {
                        copy_image = true;
                    }
                    if ui.button("Copy path").clicked() {
                        copy_path = true;
                    }
                });
            });
        });
        if modal.should_close() {
            close = true;
        }
        if let Some(v) = &mut self.viewer {
            v.zoom_fit = zoom_fit;
            // The modal is centred using last frame's size: redo a frame whose size changed, so
            // it never shows off-centre for a frame.
            if shown_size.is_some() && shown_size != v.last_shown && v.last_shown.is_some() {
                ctx.request_discard("image viewer resized");
            }
            if shown_size.is_some() {
                v.last_shown = shown_size;
            }
            v.idx = v.idx.saturating_add_signed(step).min(v.list.len().saturating_sub(1));
        }
        if copy_path {
            ctx.copy_text(path.display().to_string());
            self.toast("Path copied".into(), GREEN, ctx);
        }
        if copy_image {
            let res = image::open(&path).map_err(|e| e.to_string()).and_then(|img| {
                let rgba = img.to_rgba8();
                let data = arboard::ImageData { width: rgba.width() as usize, height: rgba.height() as usize, bytes: std::borrow::Cow::Owned(rgba.into_raw()) };
                arboard::Clipboard::new().and_then(|mut c| c.set_image(data)).map_err(|e| e.to_string())
            });
            match res {
                Ok(()) => self.toast("Image copied".into(), GREEN, ctx),
                Err(e) => self.toast(format!("Couldn't copy: {e}"), RED, ctx),
            }
        }
        if close {
            self.viewer = None;
            self.focus_terminal = true;
        }
    }

    pub(super) fn show_toast(&mut self, ctx: &egui::Context) {
        let Some((msg, col, until)) = &self.toast else { return };
        if ctx.input(|i| i.time) > *until {
            self.toast = None;
            return;
        }
        let (msg, col) = (msg.clone(), *col);
        egui::Area::new(egui::Id::unique("toast")).anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -44.0)).order(egui::Order::Tooltip).interactable(false).show(ctx, |ui| {
            egui::Frame::new().fill(CARD_HI).stroke(Stroke::new(1.0, col)).corner_radius(8).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                // One line when it fits the window; otherwise wrap at nearly the window's width
                // (left alone, the area's narrow default width wraps even short messages).
                let max_w = (ctx.content_rect().width() - 120.0).max(200.0);
                let font = egui::TextStyle::Body.resolve(ui.style());
                let w = ui.painter().layout_no_wrap(msg.clone(), font, TEXT).size().x;
                if w > max_w {
                    ui.set_width(max_w);
                    ui.add(egui::Label::new(RichText::new(msg).color(TEXT)).wrap());
                } else {
                    ui.add(egui::Label::new(RichText::new(msg).color(TEXT)).extend());
                }
            });
        });
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

/// The size an image of `size` pixels is drawn at: fitted inside `max` (less room for the header
/// and footer) and never enlarged, or its actual size.
fn fitted(size: [usize; 2], zoom_fit: bool, max: Vec2) -> Vec2 {
    let s = Vec2::new(size[0] as f32, size[1] as f32);
    let k = if zoom_fit { (max.x / s.x).min((max.y - 70.0) / s.y).min(1.0) } else { 1.0 };
    s * k
}

/// A small round previous/next button in the header. Returns whether it was clicked; drawn
/// dimmed and inert at the ends of the list.
fn nav_button(ui: &mut Ui, left: bool, enabled: bool) -> bool {
    let r = 11.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(r * 2.0), if enabled { Sense::click() } else { Sense::hover() });
    let c = rect.center();
    let hot = enabled && resp.hovered();
    let p = ui.painter();
    p.circle(c, r, if hot { CARD_HI } else { Color32::TRANSPARENT }, Stroke::new(1.0, if hot { TEXT_DIM } else { BORDER }));
    let col = if !enabled { TEXT_FAINT.gamma_multiply(0.5) } else if hot { TEXT } else { TEXT_DIM };
    let d = if left { -1.0 } else { 1.0 };
    let pts = vec![c + Vec2::new(-d * 2.5, -5.0), c + Vec2::new(d * 2.5, 0.0), c + Vec2::new(-d * 2.5, 5.0)];
    p.add(egui::Shape::line(pts, Stroke::new(1.8, col)));
    enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if left { "Previous image (←)" } else { "Next image (→)" }).clicked()
}
