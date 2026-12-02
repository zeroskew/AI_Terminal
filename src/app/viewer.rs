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
        let region = v.region;
        let neighbours: Vec<PathBuf> = [i.wrapping_sub(1), i + 1, i + 2].iter().filter_map(|&j| v.list.get(j).cloned()).collect();
        let ppp = ctx.pixels_per_point();
        // Load the images either side ahead of time (at the size they'll be drawn), so stepping
        // shows them at once instead of a "Loading…" frame and a blurry-then-sharp swap.
        if let Some(region) = region {
            for n in &neighbours {
                if let Slot::Ready { size, .. } = self.cache.get(ctx, n) {
                    let shown = fitted(*size, zoom_fit, region);
                    let _ = self.cache.texture_for(ctx, n, shown * ppp);
                }
            }
        }
        let mut close = ctx.input(|inp| inp.key_pressed(Key::Escape));
        let mut copy_path = false;
        let mut copy_image = false;
        let mut new_region = None;
        let screen = ctx.content_rect();

        // A dimmed backdrop that blocks the app behind; clicking it closes the viewer.
        let backdrop = egui::Area::new(egui::Id::unique("viewer_backdrop")).order(egui::Order::Middle).fixed_pos(screen.min).interactable(true).fade_in(false).show(ctx, |ui| {
            ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(150));
            ui.allocate_rect(screen, Sense::click())
        });
        if backdrop.inner.clicked() {
            close = true;
        }

        // A resizable, movable window; egui remembers its size and position (across restarts
        // too). The image is scaled to fit whatever size it has, so the window never jumps.
        let size = Vec2::new((screen.width() * 0.8).clamp(480.0, 1800.0), (screen.height() * 0.85).clamp(320.0, 1200.0));
        let win_id = egui::Id::unique("image_viewer_window");
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, win_id));
        egui::Window::new("Image viewer")
            .id(win_id)
            .order(egui::Order::Foreground)
            .title_bar(false)
            .frame(egui::Frame::new().fill(PANEL).corner_radius(10).stroke(Stroke::new(1.0, BORDER)).inner_margin(12))
            .default_size(size)
            .default_pos(screen.center() - size / 2.0)
            .min_size([420.0, 300.0])
            .resizable(true)
            .collapsible(false)
            .fade_in(false)
            .show(ctx, |ui| {
                // The window's inner rect: everything below is placed inside it, never past it
                // (content bigger than the window would make egui grow the window to fit).
                let full = ui.max_rect();
                let slot_info = match self.cache.get(ctx, &path) {
                    Slot::Ready { size, bytes, .. } => Some((*size, *bytes)),
                    _ => None,
                };
                ui.horizontal(|ui| {
                    widgets::paint_icon(ui.painter(), Icon::Image, ui.cursor().min + Vec2::new(8.0, 10.0), 14.0, TEXT_DIM);
                    ui.add_space(20.0);
                    if total > 1 {
                        if nav_button(ui, true, i > 0) {
                            step = -1;
                        }
                        ui.label(RichText::new(format!("{} / {total}", i + 1)).color(TEXT_DIM).size(12.5));
                        if nav_button(ui, false, i < total - 1) {
                            step = 1;
                        }
                        ui.add_space(6.0);
                    }
                    ui.label(RichText::new(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).family(bold()).color(TEXT));
                    if let Some((size, bytes)) = slot_info {
                        ui.label(RichText::new(format!("{}×{}  ·  {}", size[0], size[1], images::human_size(bytes))).color(TEXT_DIM).size(12.5));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::corner_close_button(ui, 12.0).clicked() {
                            close = true;
                        }
                    });
                });
                // The image area takes all the room between the header and the footer.
                const FOOTER_H: f32 = 30.0;
                let top = ui.min_rect().bottom() + 6.0;
                let footer = egui::Rect::from_min_max(egui::pos2(full.left(), full.bottom() - FOOTER_H), full.right_bottom());
                let rect = egui::Rect::from_min_max(egui::pos2(full.left(), top), egui::pos2(full.right(), (footer.top() - 6.0).max(top + 60.0)));
                let area = rect.size();
                new_region = Some(area);
                ui.painter().rect_filled(rect, 6.0, Color32::from_black_alpha(60));
                match slot_info.and_then(|(size, _)| self.cache.texture_for(ctx, &path, fitted(size, zoom_fit, area) * ppp).map(|t| (t, size))) {
                    Some((tex, size)) => {
                        let shown = fitted(size, zoom_fit, area);
                        let tip = if zoom_fit { "Click for actual size" } else { "Click to fit" };
                        if zoom_fit {
                            // Fitted: centred in the area.
                            let r = ui.put(egui::Rect::from_center_size(rect.center(), shown), egui::Image::new((tex, shown)).sense(Sense::click()));
                            if r.on_hover_text(tip).clicked() {
                                zoom_fit = false;
                            }
                        } else {
                            // A child that doesn't touch this layout: the area is already allocated
                            // (a scope here would add it again, growing the window every frame).
                            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                            egui::ScrollArea::both().auto_shrink(false).show_hinted(&mut child, |ui| {
                                let r = ui.add(egui::Image::new((tex, shown)).sense(Sense::click()));
                                if r.on_hover_text(tip).clicked() {
                                    zoom_fit = true;
                                }
                            });
                        }
                    }
                    None => {
                        let msg = match self.cache.get(ctx, &path) {
                            Slot::Failed(e) => format!("Can't load the image: {e}"),
                            _ => "Loading…".into(),
                        };
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(13.0), TEXT_DIM);
                    }
                }
                let mut footer_ui = ui.new_child(egui::UiBuilder::new().max_rect(footer).layout(Layout::right_to_left(Align::Center)));
                footer_ui.scope(|ui| {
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
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(path.display().to_string()).color(TEXT_FAINT).size(12.0)).truncate());
                    });
                });
                // Claim exactly the window's rect: no more (it would grow), no less (it would
                // shrink back to the header).
                ui.expand_to_include_rect(full);
            });
        if let Some(v) = &mut self.viewer {
            v.zoom_fit = zoom_fit;
            if new_region.is_some() {
                v.region = new_region;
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

/// The size an image of `size` pixels is drawn at: scaled down to fit `area` keeping its
/// proportions (never enlarged past its actual size), or its actual size.
fn fitted(size: [usize; 2], zoom_fit: bool, area: Vec2) -> Vec2 {
    let s = Vec2::new(size[0] as f32, size[1] as f32).max(Vec2::splat(1.0));
    let k = if zoom_fit { (area.x / s.x).min(area.y / s.y).min(1.0) } else { 1.0 };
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
