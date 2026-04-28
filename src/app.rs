// src/app.rs  – main UI (eframe / egui)

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use crate::{diff, session};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};

// ── Theme colours (GitHub-inspired light) ─────────────────────────────────────
const C_BG: egui::Color32 = egui::Color32::from_rgb(246, 248, 250); // panel bg
const C_SURFACE: egui::Color32 = egui::Color32::WHITE;
const C_SURFACE2: egui::Color32 = egui::Color32::from_rgb(241, 243, 245);
const C_BORDER: egui::Color32 = egui::Color32::from_rgb(208, 215, 222);
const C_TEXT: egui::Color32 = egui::Color32::from_rgb(36, 41, 47);
const C_MUTED: egui::Color32 = egui::Color32::from_rgb(101, 109, 118);
const C_BLUE: egui::Color32 = egui::Color32::from_rgb(9, 105, 218);
const C_GREEN: egui::Color32 = egui::Color32::from_rgb(31, 136, 61);
const C_RED: egui::Color32 = egui::Color32::from_rgb(207, 34, 46);
const C_YELLOW: egui::Color32 = egui::Color32::from_rgb(130, 80, 0);
const C_PURPLE: egui::Color32 = egui::Color32::from_rgb(130, 80, 215);

fn status_color(s: &session::TodoStatus) -> egui::Color32 {
    match s {
        session::TodoStatus::InProgress => C_BLUE,
        session::TodoStatus::Done => C_GREEN,
        session::TodoStatus::Blocked => C_RED,
        session::TodoStatus::Pending => C_MUTED,
        session::TodoStatus::Other(_) => C_MUTED,
    }
}

// ── Tabs ───────────────────────────────────────────────────────────────────────
#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Plan,
    Todos,
    Inbox,
    Events,
    Checkpoints,
}

// ── App state ──────────────────────────────────────────────────────────────────
pub struct App {
    sessions: Vec<session::SessionInfo>,
    selected: Option<usize>,
    detail: Option<session::SessionDetail>,
    tab: Tab,
    search: String,

    // Compare / adversarial
    compare_mode: bool,
    cmp_a: usize,
    cmp_b: usize,
    diff_mode: bool,
    cmp_detail_a: Option<session::SessionDetail>,
    cmp_detail_b: Option<session::SessionDetail>,
    cached_diff: Option<(String, String, Vec<diff::Line>)>, // (id_a, id_b, diff)

    // Live refresh
    needs_reload: Arc<AtomicBool>,
    last_reload: Instant,
    _watcher: Option<notify::RecommendedWatcher>,

    // Markdown rendering cache
    markdown_cache: CommonMarkCache,
}

impl App {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let sessions = session::load_all_sessions();
        let flag = Arc::new(AtomicBool::new(false));

        // Start file watcher in background
        let flag_clone = flag.clone();
        let watcher = {
            use notify::Watcher;
            let flag2 = flag_clone.clone();
            notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if res.is_ok() {
                    flag2.store(true, Ordering::Relaxed);
                }
            })
            .ok()
            .and_then(|mut w| {
                w.watch(&session::session_root(), notify::RecursiveMode::Recursive)
                    .ok()?;
                Some(w)
            })
        };

        App {
            sessions,
            selected: None,
            detail: None,
            tab: Tab::Plan,
            search: String::new(),
            compare_mode: false,
            cmp_a: 0,
            cmp_b: 1,
            diff_mode: false,
            cmp_detail_a: None,
            cmp_detail_b: None,
            cached_diff: None,
            needs_reload: flag,
            last_reload: Instant::now(),
            _watcher: watcher,
            markdown_cache: CommonMarkCache::default(),
        }
    }

    fn reload_sessions(&mut self) {
        let old_id = self.selected.and_then(|i| self.sessions.get(i)).map(|s| s.id.clone());
        self.sessions = session::load_all_sessions();
        // Restore selection by ID
        if let Some(id) = old_id {
            self.selected = self.sessions.iter().position(|s| s.id == id);
        }
        self.last_reload = Instant::now();
    }

    fn load_detail(&mut self, idx: usize) {
        if let Some(info) = self.sessions.get(idx) {
            let id = info.id.clone();
            self.detail = Some(session::load_detail(&id));
        }
    }

    fn ensure_compare_details(&mut self) {
        let id_a = self.sessions.get(self.cmp_a).map(|s| s.id.clone());
        let id_b = self.sessions.get(self.cmp_b).map(|s| s.id.clone());

        if let Some(ref id) = id_a {
            if self.cmp_detail_a.as_ref().map(|d| &d.id) != Some(id) {
                self.cmp_detail_a = Some(session::load_detail(id));
                self.cached_diff = None;
            }
        }
        if let Some(ref id) = id_b {
            if self.cmp_detail_b.as_ref().map(|d| &d.id) != Some(id) {
                self.cmp_detail_b = Some(session::load_detail(id));
                self.cached_diff = None;
            }
        }

        // Build diff cache if needed
        if self.diff_mode && self.cached_diff.is_none() {
            if let (Some(da), Some(db)) = (&self.cmp_detail_a, &self.cmp_detail_b) {
                let pa = da.plan_content.clone().unwrap_or_default();
                let pb = db.plan_content.clone().unwrap_or_default();
                let computed = diff::diff(&pa, &pb);
                self.cached_diff = Some((da.id.clone(), db.id.clone(), computed));
            }
        }
    }
}

// ── eframe::App ────────────────────────────────────────────────────────────────
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Live file-change refresh
        if self.needs_reload.load(Ordering::Relaxed) {
            self.needs_reload.store(false, Ordering::Relaxed);
            self.reload_sessions();
            if let Some(idx) = self.selected {
                self.load_detail(idx);
            }
            if self.compare_mode {
                self.cmp_detail_a = None;
                self.cmp_detail_b = None;
                self.cached_diff = None;
            }
        }
        // Periodic background refresh every 15 s
        if self.last_reload.elapsed() > Duration::from_secs(15) {
            self.reload_sessions();
            self.last_reload = Instant::now();
        }

        ctx.request_repaint_after(Duration::from_secs(2));

        // ── Header ───────────────────────────────────────────────────────────
        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::none().fill(C_SURFACE).stroke(egui::Stroke::new(1.0, C_BORDER)).inner_margin(egui::Margin::symmetric(12.0, 6.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("🤖  Copilot Session Monitor").size(15.0).strong().color(C_TEXT));

                    let active = self.sessions.iter().filter(|s| s.is_active).count();
                    if active > 0 {
                        ui.add_space(8.0);
                        badge(ui, &format!("● {active} LIVE"), C_GREEN, egui::Color32::from_rgb(230, 255, 237));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("↻  Refresh").clicked() {
                            self.reload_sessions();
                        }
                        ui.add_space(8.0);
                        let cmp_label = if self.compare_mode { "✕  Close Compare" } else { "⚔  Adversarial Compare" };
                        let cmp_btn = egui::Button::new(cmp_label)
                            .fill(if self.compare_mode { egui::Color32::from_rgb(255, 235, 235) } else { C_SURFACE2 });
                        if ui.add(cmp_btn).clicked() {
                            self.compare_mode = !self.compare_mode;
                            if self.compare_mode {
                                self.ensure_compare_details();
                            }
                        }
                    });
                });
            });

        // ── Compare mode ─────────────────────────────────────────────────────
        if self.compare_mode {
            self.draw_compare(ctx);
            return;
        }

        // ── Normal mode: left session list + right detail ─────────────────
        egui::SidePanel::left("session_list")
            .resizable(true)
            .default_width(270.0)
            .min_width(200.0)
            .max_width(380.0)
            .frame(egui::Frame::none().fill(C_BG).stroke(egui::Stroke::new(1.0, C_BORDER)))
            .show(ctx, |ui| {
                self.draw_session_list(ui);
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(C_SURFACE))
            .show(ctx, |ui| {
                self.draw_detail_panel(ui);
            });
    }
}

// ── Session list ───────────────────────────────────────────────────────────────
impl App {
    fn draw_session_list(&mut self, ui: &mut egui::Ui) {
        // Search bar – use Frame for padding so desired_width fills correctly
        ui.add_space(6.0);
        egui::Frame::none()
            .inner_margin(egui::Margin::symmetric(8.0, 0.0))
            .show(ui, |ui| {
                let search = egui::TextEdit::singleline(&mut self.search)
                    .hint_text("🔍  Search sessions…")
                    .desired_width(ui.available_width());
                ui.add(search);
            });
        ui.add_space(4.0);
        ui.add(egui::Separator::default());

        let search_q = self.search.to_lowercase();
        let filtered: Vec<usize> = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                search_q.is_empty()
                    || s.name.to_lowercase().contains(&search_q)
                    || s.cwd.to_lowercase().contains(&search_q)
            })
            .map(|(i, _)| i)
            .collect();

        egui::ScrollArea::vertical()
            .id_salt("session_list_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for idx in filtered {
                    let info = &self.sessions[idx];
                    let selected = self.selected == Some(idx);

                    let frame_fill = if selected { egui::Color32::from_rgb(225, 237, 255) } else { C_BG };
                    let frame = egui::Frame::none()
                        .fill(frame_fill)
                        .inner_margin(egui::Margin::symmetric(10.0, 7.0));

                    let resp = frame.show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        // Row 1: status dot + name
                        ui.horizontal(|ui| {
                            if info.is_active {
                                ui.label(egui::RichText::new("●").color(C_GREEN).size(10.0));
                            } else {
                                ui.label(egui::RichText::new("○").color(C_MUTED).size(10.0));
                            }
                            let name_rt = egui::RichText::new(&info.name)
                                .size(13.0)
                                .color(C_TEXT)
                                .strong();
                            ui.label(name_rt);
                        });

                        // Row 2: cwd
                        if !info.cwd.is_empty() {
                            let short_cwd = short_path(&info.cwd);
                            ui.label(egui::RichText::new(format!("📁 {short_cwd}")).size(11.0).color(C_MUTED));
                        }

                        // Row 3: todo badges – wrapped so they don't overflow
                        ui.horizontal_wrapped(|ui| {
                            let ts = &info.todo_summary;
                            if ts.in_progress > 0 {
                                badge(ui, &format!("▶ {}", ts.in_progress), C_BLUE, egui::Color32::from_rgb(220, 234, 255));
                            }
                            if ts.pending > 0 {
                                badge(ui, &format!("○ {}", ts.pending), C_MUTED, C_SURFACE2);
                            }
                            if ts.done > 0 {
                                badge(ui, &format!("✓ {}", ts.done), C_GREEN, egui::Color32::from_rgb(230, 255, 237));
                            }
                            if ts.blocked > 0 {
                                badge(ui, &format!("✗ {}", ts.blocked), C_RED, egui::Color32::from_rgb(255, 230, 230));
                            }
                            if info.has_plan {
                                badge(ui, "plan", C_PURPLE, egui::Color32::from_rgb(240, 230, 255));
                            }
                            if info.unread_inbox > 0 {
                                badge(ui, &format!("📬 {}", info.unread_inbox), C_BLUE, egui::Color32::from_rgb(220, 234, 255));
                            }
                        });

                        // Row 4: time
                        ui.label(egui::RichText::new(session::time_ago(info.last_modified)).size(10.5).color(C_MUTED));
                    });

                    // Clickable whole card
                    let rect = resp.response.rect;
                    let interact = ui.interact(rect, egui::Id::new(&info.id), egui::Sense::click());
                    if interact.clicked() {
                        self.selected = Some(idx);
                        self.tab = Tab::Plan;
                        self.load_detail(idx);
                    }
                    if interact.hovered() && !selected {
                        ui.painter().rect_filled(rect, 0.0, egui::Color32::from_rgba_premultiplied(0, 0, 0, 8));
                    }

                    ui.add(egui::Separator::default());
                }
            });
    }
}

// ── Detail panel ───────────────────────────────────────────────────────────────
impl App {
    fn draw_detail_panel(&mut self, ui: &mut egui::Ui) {
        if self.selected.is_none() {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new("← Select a session").size(16.0).color(C_MUTED));
            });
            return;
        }

        let idx = self.selected.unwrap();
        let name = self.sessions.get(idx).map(|s| s.name.clone()).unwrap_or_default();
        let is_active = self.sessions.get(idx).map(|s| s.is_active).unwrap_or(false);

        // Tab bar – two rows: [session name + LIVE] / [tab buttons]
        egui::TopBottomPanel::top("tab_bar")
            .frame(egui::Frame::none().fill(C_BG).stroke(egui::Stroke::new(1.0, C_BORDER)).inner_margin(egui::Margin::symmetric(12.0, 4.0)))
            .show_inside(ui, |ui| {
                // Row 1: session name + live badge
                ui.horizontal(|ui| {
                    let display_name = if name.len() > 40 {
                        format!("{}…", &name[..40])
                    } else {
                        name.clone()
                    };
                    ui.label(egui::RichText::new(display_name).size(12.0).color(C_MUTED));
                    if is_active {
                        badge(ui, "● LIVE", C_GREEN, egui::Color32::from_rgb(230, 255, 237));
                    }
                });
                // Row 2: tab buttons (always fits, no overflow)
                ui.horizontal(|ui| {
                    for (t, label) in [
                        (Tab::Plan, "📋 Plan"),
                        (Tab::Todos, "✅ Todos"),
                        (Tab::Inbox, "📬 Inbox"),
                        (Tab::Events, "📅 Events"),
                        (Tab::Checkpoints, "🏁 Checkpoints"),
                    ] {
                        let active = self.tab == t;
                        let txt = egui::RichText::new(label).size(13.0)
                            .color(if active { C_BLUE } else { C_MUTED });
                        let btn = egui::Button::new(txt)
                            .fill(egui::Color32::TRANSPARENT)
                            .stroke(egui::Stroke::new(if active { 2.0 } else { 0.0 }, C_BLUE))
                            .frame(false);
                        if ui.add(btn).clicked() {
                            self.tab = t;
                        }
                        ui.add_space(4.0);
                    }
                });
            });

        // Content
        let detail = self.detail.clone();
        egui::ScrollArea::vertical()
            .id_salt("detail_scroll")
            .show(ui, |ui| {
                ui.add_space(12.0);
                let content_margin = egui::Margin::symmetric(20.0, 0.0);
                egui::Frame::none().inner_margin(content_margin).show(ui, |ui| {
                    match &detail {
                        None => {
                            ui.label(egui::RichText::new("Loading…").color(C_MUTED));
                        }
                        Some(d) => match self.tab {
                            Tab::Plan => {
                                if let Some(ref plan) = d.plan_content {
                                    CommonMarkViewer::new()
                                        .show(ui, &mut self.markdown_cache, plan);
                                } else {
                                    ui.label(egui::RichText::new("No plan.md in this session.").color(C_MUTED));
                                }
                            }
                            Tab::Todos => draw_todos(ui, &d.todos),
                            Tab::Inbox => draw_inbox(ui, &d.inbox),
                            Tab::Events => draw_events(ui, &d.events),
                            Tab::Checkpoints => {
                                if let Some(ref cp) = d.checkpoints {
                                    CommonMarkViewer::new()
                                        .show(ui, &mut self.markdown_cache, cp);
                                } else {
                                    ui.label(egui::RichText::new("No checkpoints.").color(C_MUTED));
                                }
                            }
                        },
                    }
                });
                ui.add_space(24.0);
            });
    }
}

// ── Compare / Adversarial view ─────────────────────────────────────────────────
impl App {
    fn draw_compare(&mut self, ctx: &egui::Context) {
        // Compare control bar
        egui::TopBottomPanel::top("compare_controls")
            .frame(egui::Frame::none().fill(C_BG).stroke(egui::Stroke::new(1.0, C_BORDER)).inner_margin(egui::Margin::symmetric(12.0, 6.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("⚔  Adversarial Compare").size(13.0).strong().color(C_TEXT));
                    ui.add_space(12.0);

                    // Session A selector
                    ui.label(egui::RichText::new("Session A:").size(12.0).color(C_MUTED));
                    let old_a = self.cmp_a;
                    egui::ComboBox::from_id_salt("cmp_a")
                        .selected_text(session_short_name(&self.sessions, self.cmp_a))
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for (i, s) in self.sessions.iter().enumerate() {
                                let live = if s.is_active { " 🟢" } else { "" };
                                ui.selectable_value(&mut self.cmp_a, i, format!("{}{live}", &s.name));
                            }
                        });
                    if self.cmp_a != old_a {
                        self.cmp_detail_a = None;
                        self.cached_diff = None;
                    }

                    ui.label(egui::RichText::new(" vs ").size(13.0).color(C_MUTED));

                    // Session B selector
                    ui.label(egui::RichText::new("Session B:").size(12.0).color(C_MUTED));
                    let old_b = self.cmp_b;
                    egui::ComboBox::from_id_salt("cmp_b")
                        .selected_text(session_short_name(&self.sessions, self.cmp_b))
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for (i, s) in self.sessions.iter().enumerate() {
                                let live = if s.is_active { " 🟢" } else { "" };
                                ui.selectable_value(&mut self.cmp_b, i, format!("{}{live}", &s.name));
                            }
                        });
                    if self.cmp_b != old_b {
                        self.cmp_detail_b = None;
                        self.cached_diff = None;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let diff_btn = egui::Button::new("Diff view")
                            .fill(if self.diff_mode { egui::Color32::from_rgb(255, 230, 180) } else { C_SURFACE2 });
                        if ui.add(diff_btn).clicked() {
                            self.diff_mode = !self.diff_mode;
                            self.cached_diff = None;
                        }
                        let rend_btn = egui::Button::new("Rendered")
                            .fill(if !self.diff_mode { egui::Color32::from_rgb(220, 234, 255) } else { C_SURFACE2 });
                        if ui.add(rend_btn).clicked() {
                            self.diff_mode = false;
                        }
                    });
                });
            });

        self.ensure_compare_details();

        // Inbox panel (bottom)
        let inbox_a = self.cmp_detail_a.as_ref().map(|d| d.inbox.clone()).unwrap_or_default();
        let inbox_b = self.cmp_detail_b.as_ref().map(|d| d.inbox.clone()).unwrap_or_default();
        let mut all_inbox = inbox_a;
        all_inbox.extend(inbox_b);
        all_inbox.sort_by(|a, b| b.sent_at.cmp(&a.sent_at));
        all_inbox.dedup_by_key(|m| m.id.clone());

        egui::TopBottomPanel::bottom("compare_inbox")
            .min_height(160.0)
            .max_height(220.0)
            .frame(egui::Frame::none().fill(C_SURFACE).stroke(egui::Stroke::new(1.0, C_BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new("📬  Session Inbox Messages").size(12.0).strong().color(C_MUTED));
                });
                ui.add(egui::Separator::default());
                egui::ScrollArea::vertical().id_salt("cmp_inbox_scroll").show(ui, |ui| {
                    egui::Frame::none().inner_margin(egui::Margin::symmetric(12.0, 4.0)).show(ui, |ui| {
                        if all_inbox.is_empty() {
                            ui.label(egui::RichText::new("No inbox messages between these sessions.").color(C_MUTED).size(12.0));
                        } else {
                            draw_inbox(ui, &all_inbox[..all_inbox.len().min(20)]);
                        }
                    });
                });
            });

        // Side-by-side plans
        let plan_a = self.cmp_detail_a.as_ref().and_then(|d| d.plan_content.clone());
        let plan_b = self.cmp_detail_b.as_ref().and_then(|d| d.plan_content.clone());
        let info_a = self.sessions.get(self.cmp_a).cloned();
        let info_b = self.sessions.get(self.cmp_b).cloned();
        let diff_lines = if self.diff_mode {
            self.cached_diff.as_ref().map(|(_, _, d)| d.clone())
        } else {
            None
        };
        let diff_mode = self.diff_mode;

        egui::SidePanel::left("compare_left")
            .resizable(true)
            .default_width(500.0)
            .min_width(300.0)
            .frame(egui::Frame::none().fill(C_SURFACE).stroke(egui::Stroke::new(1.0, C_BORDER)))
            .show(ctx, |ui| {
                compare_plan_panel(ui, "A", &info_a, &plan_a, diff_mode, diff_lines.as_deref(), false, C_BLUE, &mut self.markdown_cache);
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(C_SURFACE))
            .show(ctx, |ui| {
                compare_plan_panel(ui, "B", &info_b, &plan_b, diff_mode, diff_lines.as_deref(), true, egui::Color32::from_rgb(181, 101, 29), &mut self.markdown_cache);
            });
    }
}

fn compare_plan_panel(
    ui: &mut egui::Ui,
    side: &str,
    info: &Option<session::SessionInfo>,
    plan: &Option<String>,
    diff_mode: bool,
    diff_lines: Option<&[diff::Line]>,
    is_right: bool,
    accent: egui::Color32,
    cache: &mut CommonMarkCache,
) {
    let name = info.as_ref().map(|s| s.name.as_str()).unwrap_or("—");
    let is_live = info.as_ref().map(|s| s.is_active).unwrap_or(false);

    // Panel header
    let hdr_frame = egui::Frame::none()
        .fill(C_BG)
        .inner_margin(egui::Margin::symmetric(12.0, 6.0))
        .stroke(egui::Stroke::new(1.0, C_BORDER));
    hdr_frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            badge(ui, side, accent, egui::Color32::WHITE);
            ui.label(egui::RichText::new(name).size(13.0).color(C_TEXT));
            if is_live {
                badge(ui, "● LIVE", C_GREEN, egui::Color32::from_rgb(230, 255, 237));
            }
        });
    });

    egui::ScrollArea::vertical()
        .id_salt(format!("cmp_scroll_{side}"))
        .show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                .show(ui, |ui| {
                    if diff_mode {
                        if let Some(lines) = diff_lines {
                            render_diff_side(ui, lines, is_right);
                        } else {
                            ui.label(egui::RichText::new("Computing diff…").color(C_MUTED));
                        }
                    } else {
                        match plan {
                            Some(p) => {
                                CommonMarkViewer::new()
                                    .show(ui, cache, p);
                            }
                            None => {
                                ui.label(egui::RichText::new("No plan.md").color(C_MUTED));
                            }
                        }
                    }
                });
        });
}

fn render_diff_side(ui: &mut egui::Ui, lines: &[diff::Line], is_right: bool) {
    let iter: Box<dyn Iterator<Item = _>> = if is_right {
        Box::new(diff::render_right(lines))
    } else {
        Box::new(diff::render_left(lines))
    };

    for (line, is_changed) in iter {
        let (text, color, prefix) = match line {
            diff::Line::Added(t) => (t.as_str(), C_GREEN, "+ "),
            diff::Line::Removed(t) => (t.as_str(), C_RED, "− "),
            diff::Line::Same(t) => (t.as_str(), C_TEXT, "  "),
        };

        if is_changed {
            let bg = if matches!(line, diff::Line::Added(_)) {
                egui::Color32::from_rgb(235, 255, 240)
            } else {
                egui::Color32::from_rgb(255, 238, 238)
            };
            egui::Frame::none()
                .fill(bg)
                .inner_margin(egui::Margin::symmetric(4.0, 1.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(format!("{prefix}{text}"))
                            .monospace()
                            .size(12.0)
                            .color(color),
                    );
                });
        } else {
            ui.label(egui::RichText::new(format!("  {text}")).monospace().size(12.0).color(C_TEXT));
        }
    }
}

// ── Todos ──────────────────────────────────────────────────────────────────────
fn draw_todos(ui: &mut egui::Ui, todos: &[session::Todo]) {
    if todos.is_empty() {
        ui.label(egui::RichText::new("No todos.").color(C_MUTED));
        return;
    }

    for status in [
        session::TodoStatus::InProgress,
        session::TodoStatus::Pending,
        session::TodoStatus::Blocked,
        session::TodoStatus::Done,
    ] {
        let group: Vec<&session::Todo> = todos.iter().filter(|t| t.status == status).collect();
        if group.is_empty() {
            continue;
        }

        ui.add_space(6.0);
        ui.label(egui::RichText::new(status.label()).size(12.5).strong().color(status_color(&status)));
        ui.add_space(4.0);

        for todo in &group {
            let card = egui::Frame::none()
                .fill(C_SURFACE2)
                .stroke(egui::Stroke::new(1.0, C_BORDER))
                .rounding(egui::Rounding::same(6.0))
                .inner_margin(egui::Margin::same(10.0));
            card.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(status.icon()).color(status_color(&todo.status)).size(14.0));
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&todo.title).size(13.0).strong().color(C_TEXT));
                        if !todo.description.is_empty() {
                            let desc = &todo.description[..todo.description.len().min(200)];
                            ui.label(egui::RichText::new(desc).size(11.5).color(C_MUTED));
                        }
                        if !todo.deps.is_empty() {
                            ui.label(egui::RichText::new(format!("⛓ depends: {}", todo.deps.join(", "))).size(11.0).color(C_PURPLE));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        ui.label(egui::RichText::new(&todo.id).size(10.5).color(C_MUTED).monospace());
                    });
                });
            });
            ui.add_space(4.0);
        }
        ui.add_space(6.0);
    }
}

// ── Inbox ──────────────────────────────────────────────────────────────────────
fn draw_inbox(ui: &mut egui::Ui, inbox: &[session::InboxEntry]) {
    if inbox.is_empty() {
        ui.label(egui::RichText::new("No inbox messages.").color(C_MUTED));
        return;
    }

    for msg in inbox {
        let border_color = if msg.unread { C_BLUE } else { C_BORDER };
        let card = egui::Frame::none()
            .fill(C_SURFACE2)
            .stroke(egui::Stroke::new(1.5, border_color))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(10.0));
        card.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("👤 {}", msg.sender_name)).size(12.0).strong().color(C_PURPLE));
                if msg.unread {
                    badge(ui, "NEW", C_BLUE, egui::Color32::from_rgb(220, 234, 255));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if msg.sent_at > 0 {
                        let time_str = format_ts(msg.sent_at);
                        ui.label(egui::RichText::new(time_str).size(10.5).color(C_MUTED));
                    }
                });
            });
            if !msg.summary.is_empty() {
                ui.label(egui::RichText::new(&msg.summary).size(12.5).strong().color(C_TEXT));
            }
            if !msg.content.is_empty() {
                let snippet = &msg.content[..msg.content.len().min(300)];
                ui.label(egui::RichText::new(snippet).size(12.0).color(C_MUTED));
            }
        });
        ui.add_space(5.0);
    }
}

// ── Events ─────────────────────────────────────────────────────────────────────
fn draw_events(ui: &mut egui::Ui, events: &[session::EventEntry]) {
    if events.is_empty() {
        ui.label(egui::RichText::new("No events.").color(C_MUTED));
        return;
    }

    let icon_color = |t: &str| -> egui::Color32 {
        match t {
            "assistant.message" => C_BLUE,
            "user.message" => C_GREEN,
            "tool.execution_start" => C_YELLOW,
            _ => C_MUTED,
        }
    };
    let icon = |t: &str| -> &str {
        match t {
            "assistant.message" => "🤖",
            "user.message" => "👤",
            "tool.execution_start" => "⚙",
            "tool.execution_end" => "✓",
            _ => "·",
        }
    };

    egui::Frame::none()
        .fill(C_SURFACE2)
        .stroke(egui::Stroke::new(1.0, C_BORDER))
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            for ev in events {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(icon(&ev.event_type)).size(13.0));
                    let ts = short_ts(&ev.timestamp);
                    ui.label(egui::RichText::new(&ts).size(11.0).color(C_MUTED).monospace());
                    ui.label(
                        egui::RichText::new(&ev.event_type)
                            .size(11.5)
                            .color(icon_color(&ev.event_type))
                            .monospace(),
                    );
                    if !ev.summary.is_empty() {
                        let snippet = ev.summary.chars().take(120).collect::<String>();
                        ui.label(egui::RichText::new(snippet).size(12.0).color(C_TEXT));
                    }
                });
                ui.add(egui::Separator::default());
            }
        });
}

// ── Helpers ────────────────────────────────────────────────────────────────────
fn badge(ui: &mut egui::Ui, text: &str, fg: egui::Color32, bg: egui::Color32) {
    egui::Frame::none()
        .fill(bg)
        .rounding(egui::Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(5.0, 2.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).strong().color(fg));
        });
}

fn short_path(path: &str) -> String {
    let p = std::path::Path::new(path);
    match (p.parent(), p.file_name()) {
        (Some(parent), Some(name)) => {
            let parent_name = parent.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if parent_name.is_empty() {
                name.to_string_lossy().to_string()
            } else {
                format!("{parent_name}/{}", name.to_string_lossy())
            }
        }
        _ => path.to_string(),
    }
}

fn session_short_name(sessions: &[session::SessionInfo], idx: usize) -> String {
    sessions.get(idx).map(|s| {
        let live = if s.is_active { " 🟢" } else { "" };
        format!("{}{live}", s.name.chars().take(30).collect::<String>())
    }).unwrap_or_else(|| "—".to_string())
}

fn format_ts(ts: i64) -> String {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    let t = UNIX_EPOCH + Duration::from_millis(ts as u64);
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    format!("{h:02}:{m:02}")
}

fn short_ts(ts: &str) -> String {
    // ISO8601 → HH:MM:SS
    ts.find('T')
        .map(|i| ts[i + 1..].chars().take(8).collect())
        .unwrap_or_else(|| ts.chars().take(8).collect())
}
