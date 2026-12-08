//! The sidebar's Quick Access panel (below Favourites): each project's own files, folders and URLs the user keeps
//! at hand. Add them with the header's + (browse, or type a URL) or by dropping files anywhere
//! on the sidebar. A click opens the item: a file in its associated app, a folder in Explorer, a
//! URL in the default browser. Drag a row to reorder it; right-click for more.

use super::*;

/// Header height (the panel's collapsed height) and smallest open height.
const HEADER_H: f32 = 28.0;
const MIN_H: f32 = 64.0;
const ROW_H: f32 = 26.0;

const URL_COL: Color32 = LINK;
const FILE_COL: Color32 = TEXT_DIM;
const FOLDER_COL: Color32 = ORANGE;

/// The Add URL / Edit dialog.
pub(super) struct QuickEdit {
    /// The project whose list it's in.
    project: PathBuf,
    /// The item edited; None = a new URL.
    index: Option<usize>,
    name: String,
    target: String,
    /// Give the target box the keyboard on the first frame.
    focus: bool,
}

/// A URL rather than a file path ("https://…", "mailto:…", "www.…").
fn is_url(target: &str) -> bool {
    let t = target.trim();
    let scheme = t.split_once("://").is_some_and(|(s, _)| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)));
    scheme || t.starts_with("mailto:") || t.starts_with("www.")
}

/// A typed URL with its scheme ("example.com" → "https://example.com").
fn normalize_url(url: &str) -> String {
    let u = url.trim();
    if u.contains("://") || u.starts_with("mailto:") { u.to_string() } else { format!("https://{u}") }
}

/// The name shown for an item: its own, else the file / folder name, else the URL without its scheme.
fn display_name(item: &QuickItem) -> String {
    if !item.name.trim().is_empty() {
        return item.name.trim().to_string();
    }
    let t = item.target.trim();
    if is_url(t) {
        let rest = t.split_once("://").map_or(t, |(_, r)| r);
        return rest.strip_prefix("www.").unwrap_or(rest).trim_end_matches('/').to_string();
    }
    Path::new(t).file_name().map_or_else(|| t.to_string(), |n| n.to_string_lossy().into_owned())
}

impl App {
    /// The current project's Quick Access items (empty when there's no project).
    pub(super) fn quick_items(&self) -> &[QuickItem] {
        let cur = self.current_project();
        self.s.projects.iter().find(|p| p.path == cur).map_or(&[], |p| &p.quick_items)
    }

    /// A project's Quick Access list.
    fn quick_items_of(&mut self, project: &Path) -> Option<&mut Vec<QuickItem>> {
        self.s.projects.iter_mut().find(|p| p.path == project).map(|p| &mut p.quick_items)
    }

    /// The current project's Quick Access list.
    fn quick_items_mut(&mut self) -> Option<&mut Vec<QuickItem>> {
        let cur = self.current_project();
        self.quick_items_of(&cur)
    }

    /// Whether the pointer is over the sidebar (where dropped files go to Quick Access). Asks
    /// Windows: egui's pointer position isn't updated while files are dragged in from Explorer.
    pub(super) fn drop_on_sidebar(&self, ctx: &egui::Context) -> bool {
        let Some(rect) = self.sidebar_rect else { return false };
        let Some((x, y)) = winsys::cursor_in_main() else { return false };
        let ppp = ctx.pixels_per_point();
        rect.contains(egui::pos2(x / ppp, y / ppp))
    }

    /// Adds files / folders to Quick Access (skipping ones already there).
    pub(super) fn add_quick_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let mut added = 0;
        for p in paths {
            let target = p.display().to_string();
            if self.quick_items().iter().any(|q| q.target.eq_ignore_ascii_case(&target)) {
                continue;
            }
            let Some(list) = self.quick_items_mut() else { return };
            list.push(QuickItem { name: String::new(), target });
            added += 1;
        }
        let msg = match added {
            0 => "Already in Quick Access".to_string(),
            1 => "Added to Quick Access".to_string(),
            n => format!("Added {n} items to Quick Access"),
        };
        self.toast(msg, if added > 0 { GREEN } else { TEXT_DIM }, ctx);
    }

    /// Opens an item: a URL in the default browser, a file in its associated app, a folder in Explorer.
    fn open_quick(&mut self, i: usize, ctx: &egui::Context) {
        let Some(item) = self.quick_items().get(i) else { return };
        let target = item.target.trim().to_string();
        if is_url(&target) {
            crate::links::open_url(&normalize_url(&target));
            return;
        }
        let path = PathBuf::from(&target);
        if !path.exists() {
            self.toast(format!("Not found: {target}"), RED, ctx);
            return;
        }
        if let Err(e) = std::process::Command::new("explorer.exe").arg(&path).spawn() {
            self.toast(format!("Couldn't open {target}: {e}"), RED, ctx);
        }
    }

    /// Shows a file or folder selected in its Explorer folder.
    fn reveal_quick(&self, i: usize) {
        use std::os::windows::process::CommandExt;
        let Some(item) = self.quick_items().get(i) else { return };
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", item.target.trim())).spawn();
    }

    /// The panel's height in a sidebar `avail` px tall: just its header when it's empty, else the
    /// saved height (dragged from its top edge), at most 40% of the sidebar.
    pub(super) fn quick_height(&mut self, avail: f32) -> f32 {
        // Items saved before Quick Access was per project go to the first project shown.
        if !self.s.quick_items.is_empty() {
            let old = std::mem::take(&mut self.s.quick_items);
            if let Some(list) = self.quick_items_mut() {
                list.extend(old);
            }
        }
        if self.quick_items().is_empty() {
            return HEADER_H;
        }
        self.s.quick_h.clamp(MIN_H.min(self.quick_fit()), (avail * 0.4).max(MIN_H))
    }

    /// The height that shows every row with no empty space below (a double-click on the top
    /// edge sets it).
    fn quick_fit(&self) -> f32 {
        HEADER_H + self.quick_items().len() as f32 * (ROW_H + 1.0) + 4.0
    }

    /// The Quick Access panel in `rect` (the bottom of the sidebar, `avail` px tall), under the
    /// Favourites panel that's `fav_h` px tall.
    pub(super) fn quick_panel(&mut self, ui: &mut Ui, rect: egui::Rect, avail: f32, fav_h: f32) {
        let ctx = ui.ctx().clone();
        let n = self.quick_items().len();
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));

        // Resize handle along the top edge (only when there's something to show).
        let mut line = BORDER;
        if n > 0 {
            let edge = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top()), Vec2::new(rect.width(), 8.0));
            let h = ui.interact(edge, egui::Id::unique("quick_resize"), Sense::click_and_drag()).on_hover_text("Drag to resize, double-click to fit the rows");
            if h.double_clicked() {
                self.s.quick_h = self.quick_fit();
                if let Some(fav_min) = self.favorites_min() {
                    let new_q = self.s.quick_h.clamp(MIN_H, (avail * 0.4).max(MIN_H));
                    self.s.favorites_h = (fav_h - (new_q - rect.height())).max(fav_min);
                }
            }
            if h.hovered() || h.dragged() {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
                line = ACCENT_HI;
            }
            // Remembers the grab offset and both panels' heights at the start of the drag.
            let grab_id = egui::Id::unique("quick_resize_grab");
            if h.drag_started() {
                if let Some(p) = h.interact_pointer_pos() {
                    ctx.data_mut(|d| d.insert_temp(grab_id, (p.y - rect.top(), rect.height(), fav_h)));
                }
            }
            if h.dragged() {
                if let Some(p) = h.interact_pointer_pos() {
                    let (grab, start_q, start_fav) = ctx.data(|d| d.get_temp::<(f32, f32, f32)>(grab_id)).unwrap_or((0.0, rect.height(), fav_h));
                    // Clamped to the 40% cap when laid out (quick_height).
                    let max = ctx.content_rect().height();
                    self.s.quick_h = (rect.bottom() - (p.y - grab)).clamp(MIN_H, max);
                    // The edge is shared with Favourites: it gives or takes the same height, so
                    // its top edge (and the session list above) stays put. Only once it's at its
                    // smallest does Quick Access push it up.
                    if let Some(fav_min) = self.favorites_min() {
                        let new_q = self.s.quick_h.clamp(MIN_H.min(self.quick_fit()), (avail * 0.4).max(MIN_H));
                        self.s.favorites_h = (start_fav - (new_q - start_q)).max(fav_min);
                    }
                }
            }
        }
        ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, line));

        // Header: title, count, and the + menu.
        let head = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), HEADER_H));
        let plus = egui::Rect::from_center_size(egui::pos2(head.right() - 10.0, head.center().y + 1.0), Vec2::splat(20.0));
        let p = ui.painter();
        p.text(egui::pos2(head.left(), head.center().y + 1.0), egui::Align2::LEFT_CENTER, "QUICK ACCESS", egui::FontId::new(11.0, bold()), TEXT_DIM);
        if n > 0 {
            p.text(egui::pos2(plus.left() - 6.0, head.center().y + 1.0), egui::Align2::RIGHT_CENTER, n.to_string(), egui::FontId::proportional(11.5), TEXT_FAINT);
        }
        let tip = if n == 0 {
            "Keep this project's files, folders and URLs at hand: drop files anywhere on this side panel, or use + to browse for them or add a URL"
        } else {
            "Click an item to open it: a file in its associated app, a folder in Explorer, a URL in the default browser. Drop files on this side panel to add them. Drag a row to reorder it, or the top edge to resize."
        };
        ui.interact(egui::Rect::from_min_max(head.min, egui::pos2(plus.left() - 2.0, head.bottom())), egui::Id::unique("quick_head"), Sense::hover()).on_hover_text(tip);
        let plus_resp = ui.interact(plus, egui::Id::unique("quick_add"), Sense::click()).on_hover_text("Add files, a folder or a URL");
        let pc = if plus_resp.hovered() { TEXT } else { TEXT_DIM };
        if plus_resp.hovered() {
            ui.painter().rect_filled(plus, 4.0, CARD_HI);
        }
        let (c, s) = (plus.center(), Stroke::new(1.6, pc));
        ui.painter().hline(c.x - 5.0..=c.x + 5.0, c.y, s);
        ui.painter().vline(c.x, c.y - 5.0..=c.y + 5.0, s);
        let mut add_files = false;
        let mut add_folder = false;
        let mut add_url = false;
        egui::Popup::menu(&plus_resp).show(|ui| {
            if ui.button("Add files…").clicked() {
                add_files = true;
            }
            if ui.button("Add folder…").clicked() {
                add_folder = true;
            }
            if ui.button("Add URL…").clicked() {
                add_url = true;
            }
        });

        // Rows.
        let mut open = None;
        let mut reveal = None;
        let mut remove = None;
        let mut edit = None;
        let mut dragging: Option<(usize, bool)> = None;
        let mut moved: Option<(usize, usize)> = None;
        if n > 0 {
            let body = egui::Rect::from_min_max(egui::pos2(rect.left(), head.bottom()), rect.max);
            let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body));
            // A bar that shows while the rows overflow (the floating one hides until hovered). Without
            // min_scrolled_height(0) the viewport is at least 64 px, taller than a small panel's
            // rows area, so the rows were cut off by the panel with no bar.
            body_ui.spacing_mut().scroll = crate::theme::shown_scroll();
            egui::ScrollArea::vertical().id_salt("quick_scroll").min_scrolled_height(0.0).auto_shrink([false, false]).show(&mut body_ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut rows: Vec<egui::Rect> = Vec::with_capacity(n);
                for idx in 0..n {
                    let item = &self.quick_items()[idx];
                    let target = item.target.trim().to_string();
                    let url = is_url(&target);
                    let path = Path::new(&target);
                    let (folder, missing) = if url { (false, false) } else { (path.is_dir(), !path.exists()) };
                    let name = display_name(item);

                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click_and_drag());
                    rows.push(r);
                    if resp.dragged() || resp.drag_stopped() {
                        dragging = Some((idx, resp.drag_stopped()));
                    }
                    let lifted = resp.dragged();
                    let hot = resp.hovered() || lifted;
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let p = ui.painter();
                    if lifted {
                        p.rect_stroke(r, 5.0, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
                    } else if hot {
                        p.rect_filled(r, 5.0, CARD_HI);
                    }
                    let icon = egui::Rect::from_center_size(egui::pos2(r.left() + 12.0, r.center().y), Vec2::splat(12.0));
                    if url {
                        paint_globe_icon(p, icon, URL_COL);
                    } else if folder {
                        paint_folder_icon(p, icon, FOLDER_COL);
                    } else {
                        paint_file_icon(p, icon, if missing { TEXT_FAINT } else { FILE_COL });
                    }
                    let col = if missing { TEXT_FAINT } else if hot { TEXT } else { TEXT_DIM };
                    let mut job = egui::text::LayoutJob::simple_singleline(name, egui::FontId::proportional(13.0), col);
                    job.wrap.max_width = r.width() - 26.0 - 8.0;
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let g = ui.fonts_mut(|fo| fo.layout_job(job));
                    p.galley(egui::pos2(r.left() + 26.0, r.center().y - g.size().y / 2.0), g, col);

                    let how = if url {
                        "Click to open it in the default browser"
                    } else if missing {
                        "Not found: it was moved or deleted"
                    } else if folder {
                        "Click to open the folder in Explorer"
                    } else {
                        "Click to open it in its associated app"
                    };
                    let resp = resp.on_hover_text(format!("{target}\n\n{how}"));
                    if resp.clicked() {
                        open = Some(idx);
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Open").clicked() {
                            open = Some(idx);
                        }
                        if !url && !missing && ui.button("Show in folder").clicked() {
                            reveal = Some(idx);
                        }
                        if ui.button(if url { "Copy URL" } else { "Copy path" }).clicked() {
                            ui.ctx().copy_text(target.clone());
                        }
                        if ui.button("Edit…").clicked() {
                            edit = Some(idx);
                        }
                        if ui.button("Remove from Quick Access").clicked() {
                            remove = Some(idx);
                        }
                    });
                }

                // While dragging: a line where the row would land; dropping there moves it.
                let Some((from, released)) = dragging else { return };
                let Some(y) = ui.ctx().pointer_latest_pos().map(|p| p.y) else { return };
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                let last = rows.len() - 1;
                let to = (0..rows.len()).find(|&i| y < rows[i].center().y).unwrap_or(last + 1);
                if to != from && to != from + 1 {
                    let line_y = if to > last { rows[last].bottom() } else if to == 0 { rows[0].top() } else { (rows[to - 1].bottom() + rows[to].top()) / 2.0 };
                    ui.painter().hline(rows[from].x_range().shrink(4.0), line_y, Stroke::new(2.0, ACCENT_HI));
                    if released {
                        moved = Some((from, to));
                    }
                }
                // Scroll when held near the top or bottom edge.
                let clip = ui.clip_rect();
                let edge = ROW_H.min(clip.height() / 4.0);
                if !released && y < clip.top() + edge {
                    ui.scroll_with_delta(Vec2::new(0.0, 6.0));
                    ui.ctx().request_repaint();
                } else if !released && y > clip.bottom() - edge {
                    ui.scroll_with_delta(Vec2::new(0.0, -6.0));
                    ui.ctx().request_repaint();
                }
            });
        }

        // Files held over the sidebar: say where they'll go.
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) && self.drop_on_sidebar(&ctx) {
            if let Some(sb) = self.sidebar_rect {
                let r = sb.shrink(6.0);
                let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("quick_drop_hint")));
                p.rect_filled(r, 10.0, Color32::from_rgba_unmultiplied(0, 120, 212, 40));
                p.rect_stroke(r, 10.0, Stroke::new(2.0, ACCENT_HI), egui::StrokeKind::Inside);
                p.text(r.center(), egui::Align2::CENTER_CENTER, "Drop to add to Quick Access", egui::FontId::new(16.0, bold()), TEXT);
            }
            ctx.request_repaint();
        }

        if let Some((from, to)) = moved {
            if let Some(list) = self.quick_items_mut() {
                let it = list.remove(from);
                list.insert(if to > from { to - 1 } else { to }, it);
            }
        }
        if let Some(i) = open {
            self.open_quick(i, &ctx);
        }
        if let Some(i) = reveal {
            self.reveal_quick(i);
        }
        if let Some(i) = edit {
            let it = &self.quick_items()[i];
            self.quick_edit = Some(QuickEdit { project: self.current_project(), index: Some(i), name: it.name.clone(), target: it.target.clone(), focus: true });
        }
        if let Some(i) = remove {
            if let Some(list) = self.quick_items_mut() {
                list.remove(i);
            }
        }
        if add_url {
            self.quick_edit = Some(QuickEdit { project: self.current_project(), index: None, name: String::new(), target: String::new(), focus: true });
        }
        if add_files {
            if let Some(files) = rfd::FileDialog::new().set_title("Add files to Quick Access").pick_files() {
                self.add_quick_paths(files, &ctx);
            }
        }
        if add_folder {
            if let Some(dir) = rfd::FileDialog::new().set_title("Add a folder to Quick Access").pick_folder() {
                self.add_quick_paths(vec![dir], &ctx);
            }
        }
    }

    /// Add URL (new) / Edit (an existing item's name and path or URL).
    pub(super) fn quick_edit_dialog(&mut self, ctx: &egui::Context) {
        let Some(ed) = self.quick_edit.as_mut() else { return };
        let editing_url = ed.index.is_none() || is_url(&ed.target);
        let mut choice: Option<bool> = None;
        let m = egui::Modal::new(egui::Id::unique("quick_edit")).frame(egui::Frame::new().fill(PANEL).corner_radius(10).stroke(Stroke::new(1.0, BORDER)).inner_margin(20)).show(ctx, |ui| {
            ui.set_width(460.0);
            let title = if ed.index.is_none() { "Add URL" } else { "Edit Quick Access item" };
            ui.label(RichText::new(title).size(18.0).family(bold()).color(Color32::WHITE));
            ui.add_space(12.0);
            ui.label(RichText::new(if editing_url { "URL" } else { "Path" }).color(TEXT_DIM));
            let hint = if editing_url { "https://example.com" } else { "C:\\path\\to\\file.txt" };
            let t = ui.add(egui::TextEdit::singleline(&mut ed.target).hint_text(hint).desired_width(f32::INFINITY));
            if std::mem::take(&mut ed.focus) {
                t.request_focus();
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Name (optional)").color(TEXT_DIM));
            let nm = ui.add(egui::TextEdit::singleline(&mut ed.name).hint_text("Shown in the list; empty = from the URL or file name").desired_width(f32::INFINITY));
            let enter = (t.lost_focus() || nm.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
            ui.add_space(14.0);
            let ok = !ed.target.trim().is_empty();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if ed.index.is_none() { "Add" } else { "Save" };
                if ui.add_enabled(ok, egui::Button::new(RichText::new(label).color(Color32::WHITE)).fill(ACCENT).min_size(Vec2::new(80.0, 28.0))).clicked() || (enter && ok) {
                    choice = Some(true);
                }
                if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(70.0, 28.0))).clicked() {
                    choice = Some(false);
                }
            });
        });
        if m.should_close() && choice.is_none() {
            choice = Some(false);
        }
        let Some(save) = choice else { return };
        let ed = self.quick_edit.take().unwrap();
        if !save {
            return;
        }
        let target = if editing_url { normalize_url(&ed.target) } else { ed.target.trim().trim_matches('"').to_string() };
        let item = QuickItem { name: ed.name.trim().to_string(), target };
        let Some(list) = self.quick_items_of(&ed.project) else { return };
        match ed.index {
            Some(i) if i < list.len() => list[i] = item,
            _ => list.push(item),
        }
    }
}

/// File icon: a page with a folded top-right corner.
fn paint_file_icon(p: &egui::Painter, r: egui::Rect, col: Color32) {
    let s = Stroke::new(1.4, col);
    let (l, t, rt, b) = (r.left() + 1.5, r.top(), r.right() - 1.5, r.bottom());
    let fold = r.width() * 0.32;
    p.add(egui::Shape::closed_line(vec![egui::pos2(l, t), egui::pos2(rt - fold, t), egui::pos2(rt, t + fold), egui::pos2(rt, b), egui::pos2(l, b)], s));
    p.add(egui::Shape::line(vec![egui::pos2(rt - fold, t), egui::pos2(rt - fold, t + fold), egui::pos2(rt, t + fold)], s));
}

/// Folder icon: a filled folder with a tab.
fn paint_folder_icon(p: &egui::Painter, r: egui::Rect, col: Color32) {
    let (l, rt, b) = (r.left(), r.right(), r.bottom() - 1.0);
    let t = r.top() + 1.5;
    let tab = egui::Rect::from_min_max(egui::pos2(l, t), egui::pos2(l + r.width() * 0.45, t + 3.0));
    p.rect_filled(tab, 1.0, col);
    p.rect_filled(egui::Rect::from_min_max(egui::pos2(l, t + 2.0), egui::pos2(rt, b)), 1.5, col);
}

/// URL icon: a globe (circle, equator, meridian ellipse).
fn paint_globe_icon(p: &egui::Painter, r: egui::Rect, col: Color32) {
    let s = Stroke::new(1.3, col);
    let c = r.center();
    let rad = r.width() / 2.0 - 0.5;
    p.circle_stroke(c, rad, s);
    p.hline(c.x - rad..=c.x + rad, c.y, s);
    let pts: Vec<egui::Pos2> = (0..=24).map(|k| {
        let a = k as f32 / 24.0 * std::f32::consts::TAU;
        egui::pos2(c.x + a.cos() * rad * 0.42, c.y + a.sin() * rad)
    }).collect();
    p.add(egui::Shape::closed_line(pts, s));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_paths() {
        assert!(is_url("https://example.com/a"));
        assert!(is_url("www.example.com"));
        assert!(is_url("mailto:a@b.c"));
        assert!(!is_url(r"C:\notes\todo.txt"));
        assert!(!is_url("X:/proj/index.html"));
        assert_eq!(normalize_url("example.com"), "https://example.com");
        assert_eq!(normalize_url(" http://x.y "), "http://x.y");
    }

    #[test]
    fn names() {
        let item = |t: &str| QuickItem { name: String::new(), target: t.into() };
        assert_eq!(display_name(&item("https://www.example.com/docs/")), "example.com/docs");
        assert_eq!(display_name(&item(r"C:\notes\todo.txt")), "todo.txt");
        assert_eq!(display_name(&QuickItem { name: " Todo ".into(), target: r"C:\a.txt".into() }), "Todo");
    }
}
