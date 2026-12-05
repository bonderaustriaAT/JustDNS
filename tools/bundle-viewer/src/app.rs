// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Oberfläche.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText, Sense, TextStyle, Ui};
use serde_json::Value;

use crate::bundle::{Bundle, Level, Outcome};
use crate::report;
use crate::rules::{self, Finding, Severity};
use crate::util::{NOT_IN_BUNDLE, area_label, fmt_bytes, fmt_ms_short, fmt_rfc3339_local, get};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Diagnose,
    Bereiche,
    System,
    Systemlog,
    Abstuerze,
    Audit,
    UpdaterLog,
    Rohdateien,
}

const TABS: &[(Tab, &str)] = &[
    (Tab::Diagnose, "Diagnose"),
    (Tab::Bereiche, "Bereiche"),
    (Tab::System, "System"),
    (Tab::Systemlog, "Systemlog"),
    (Tab::Abstuerze, "Absturzberichte"),
    (Tab::Audit, "Audit"),
    (Tab::UpdaterLog, "Updater-Log"),
    (Tab::Rohdateien, "Rohdateien"),
];

struct Loaded {
    bundle: Bundle,
    findings: Vec<Finding>,
}

#[derive(Default, PartialEq, Clone)]
struct LogFilter {
    min: Option<Level>,
    target: String,
    search: String,
}

pub struct ViewerApp {
    loaded: Option<Loaded>,
    error: Option<String>,
    tab: Tab,
    filter: LogFilter,
    /// Filter, für den `log_rows` berechnet wurde.
    filter_cached: Option<LogFilter>,
    log_rows: Vec<usize>,
    raw_selected: Option<usize>,
    raw_lines: Vec<String>,
    toast: Option<(String, f64)>,
    pending: Option<PathBuf>,
}

impl ViewerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        cc.egui_ctx.all_styles_mut(|s| {
            use egui::FontId;
            s.text_styles
                .insert(TextStyle::Body, FontId::proportional(14.5));
            s.text_styles
                .insert(TextStyle::Button, FontId::proportional(14.0));
            s.text_styles
                .insert(TextStyle::Monospace, FontId::monospace(13.0));
            s.text_styles
                .insert(TextStyle::Heading, FontId::proportional(20.0));
            s.text_styles
                .insert(TextStyle::Small, FontId::proportional(11.5));
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(8.0, 3.0);
        });
        ViewerApp {
            loaded: None,
            error: None,
            tab: Tab::Diagnose,
            filter: LogFilter::default(),
            filter_cached: None,
            log_rows: Vec::new(),
            raw_selected: None,
            raw_lines: Vec::new(),
            toast: None,
            pending: path,
        }
    }

    fn load(&mut self, ctx: &egui::Context, path: &Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.error = Some(format!("{name} konnte nicht gelesen werden: {e}"));
                return;
            }
        };
        let res = std::panic::catch_unwind(|| {
            Bundle::from_zip_bytes(&name, &bytes).map(|bundle| {
                let findings = rules::run_all(&bundle);
                Loaded { bundle, findings }
            })
        });
        match res {
            Ok(Ok(l)) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                    "{} - JustDNS Bundle Viewer",
                    l.bundle.node_name()
                )));
                self.loaded = Some(l);
                self.error = None;
                self.filter_cached = None;
                self.raw_selected = None;
                self.raw_lines.clear();
                self.tab = Tab::Diagnose;
            }
            Ok(Err(e)) => self.error = Some(format!("{name}: {e}")),
            Err(_) => {
                self.error = Some(format!(
                    "{name}: Paket konnte nicht ausgewertet werden (interner Fehler)"
                ))
            }
        }
    }

    fn copy(&mut self, ui: &Ui, text: String) {
        ui.ctx().copy_text(text);
        self.toast = Some(("In die Zwischenablage kopiert".into(), ui.input(|i| i.time)));
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Support-Paket", &["zip"])
            .add_filter("Alle Dateien", &["*"])
            .pick_file()
        {
            self.load(ctx, &p);
        }
    }
}

// ---------------------------------------------------------------- Farben

fn sev_color(ui: &Ui, s: Severity) -> Color32 {
    let dark = ui.visuals().dark_mode;
    match (s, dark) {
        (Severity::Kritisch, true) => Color32::from_rgb(240, 110, 100),
        (Severity::Kritisch, false) => Color32::from_rgb(185, 35, 30),
        (Severity::Warnung, true) => Color32::from_rgb(235, 180, 80),
        (Severity::Warnung, false) => Color32::from_rgb(160, 100, 0),
        (Severity::Hinweis, true) => Color32::from_rgb(120, 170, 235),
        (Severity::Hinweis, false) => Color32::from_rgb(30, 90, 170),
    }
}

fn outcome_color(ui: &Ui, o: Option<Outcome>) -> Color32 {
    let dark = ui.visuals().dark_mode;
    match o {
        Some(Outcome::Fail) => sev_color(ui, Severity::Kritisch),
        Some(Outcome::Warn) => sev_color(ui, Severity::Warnung),
        Some(Outcome::Ok) if dark => Color32::from_rgb(110, 200, 120),
        Some(Outcome::Ok) => Color32::from_rgb(30, 130, 50),
        Some(Outcome::Info) => ui.visuals().text_color(),
        None => Color32::GRAY,
    }
}

fn level_color(ui: &Ui, l: Option<Level>) -> Color32 {
    match l {
        Some(Level::Error) => sev_color(ui, Severity::Kritisch),
        Some(Level::Warn) => sev_color(ui, Severity::Warnung),
        Some(Level::Info) => ui.visuals().text_color(),
        _ => ui.visuals().weak_text_color(),
    }
}

fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.5, color);
}

fn kv_grid(ui: &mut Ui, id: &str, rows: &[(String, String)]) {
    egui::Grid::new(id)
        .num_columns(2)
        .striped(true)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(k).strong());
                ui.add(egui::Label::new(v.as_str()).wrap());
                ui.end_row();
            }
        });
}

fn rows_text(rows: &[(String, String)]) -> String {
    rows.iter().map(|(k, v)| format!("{k}: {v}\n")).collect()
}

fn first_line(s: &str) -> (&str, usize) {
    let mut it = s.lines();
    let first = it.next().unwrap_or("");
    (first, it.count())
}

// ---------------------------------------------------------------- App

impl eframe::App for ViewerApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(p) = self.pending.take() {
            self.load(&ctx, &p);
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if let Some(p) = dropped.first() {
            self.load(&ctx, p);
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("JustDNS Bundle Viewer");
                ui.add_space(12.0);
                if ui.button("Paket öffnen").clicked() {
                    self.open_dialog(&ctx);
                }
                if let Some(l) = &self.loaded
                    && ui
                        .button("Alles als Bericht kopieren")
                        .on_hover_text("Kompakter Textbericht für Chat oder Ticket")
                        .clicked()
                {
                    let t = report::full_report(&l.bundle, &l.findings);
                    self.copy(ui, t);
                }
                if let Some((msg, t)) = &self.toast {
                    if ui.input(|i| i.time) - t < 2.0 {
                        ui.label(RichText::new(msg).weak());
                        ui.ctx().request_repaint_after_secs(0.5);
                    } else {
                        self.toast = None;
                    }
                }
            });
            if let Some(l) = &self.loaded {
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    for (k, v) in report::header_rows(&l.bundle) {
                        ui.label(RichText::new(format!("{k}:")).weak());
                        ui.label(RichText::new(v).strong());
                        ui.add_space(10.0);
                    }
                });
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    for (t, label) in TABS {
                        let text = if *t == Tab::Diagnose {
                            format!("{label} ({})", l.findings.len())
                        } else {
                            (*label).to_string()
                        };
                        ui.selectable_value(&mut self.tab, *t, text);
                    }
                });
            }
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(e) = &self.error {
                ui.colored_label(sev_color(ui, Severity::Kritisch), e);
                ui.separator();
            }
            if hovering {
                ui.heading("Loslassen zum Öffnen");
                return;
            }
            if self.loaded.is_none() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.heading("Kein Paket geöffnet");
                    ui.add_space(8.0);
                    ui.label(
                        "Support-Paket (.zip) hierher ziehen oder über \"Paket öffnen\" wählen.",
                    );
                    ui.add_space(8.0);
                    if ui.button("Paket öffnen").clicked() {
                        self.open_dialog(&ctx);
                    }
                });
                return;
            }
            match self.tab {
                Tab::Diagnose => self.ui_diagnose(ui),
                Tab::Bereiche => self.ui_areas(ui),
                Tab::System => self.ui_system(ui),
                Tab::Systemlog => self.ui_log(ui),
                Tab::Abstuerze => self.ui_crashes(ui),
                Tab::Audit => self.ui_audit(ui),
                Tab::UpdaterLog => self.ui_updater(ui),
                Tab::Rohdateien => self.ui_raw(ui),
            }
        });
    }
}

impl ViewerApp {
    fn ui_diagnose(&mut self, ui: &mut Ui) {
        let Some(l) = &self.loaded else { return };
        let mut to_copy = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                if l.findings.is_empty() {
                    ui.label("Keine Auffälligkeiten erkannt.");
                }
                for (i, f) in l.findings.iter().enumerate() {
                    let color = sev_color(ui, f.severity);
                    egui::Frame::group(ui.style())
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                dot(ui, color);
                                ui.label(RichText::new(f.severity.label()).color(color).strong());
                                ui.label(RichText::new(&f.title).strong().size(15.5));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Kopieren").clicked() {
                                            to_copy = Some(f.to_text());
                                        }
                                    },
                                );
                            });
                            if !f.explanation.is_empty() {
                                ui.add(egui::Label::new(&f.explanation).wrap());
                            }
                            if !f.todo.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Was tun:").strong());
                                    ui.add(egui::Label::new(&f.todo).wrap());
                                });
                            }
                            if !f.evidence.is_empty() {
                                egui::CollapsingHeader::new(format!(
                                    "Belege ({})",
                                    f.evidence.len()
                                ))
                                .id_salt(("ev", i))
                                .default_open(f.severity != Severity::Hinweis)
                                .show(ui, |ui| {
                                    for e in &f.evidence {
                                        ui.add(
                                            egui::Label::new(RichText::new(e).monospace()).wrap(),
                                        );
                                    }
                                });
                            }
                        });
                    ui.add_space(6.0);
                }
                if !l.bundle.problems.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Hinweise zum Paket selbst").strong());
                    for p in &l.bundle.problems {
                        ui.label(RichText::new(p).weak());
                    }
                }
            });
        if let Some(t) = to_copy {
            self.copy(ui, t);
        }
    }

    fn ui_areas(&mut self, ui: &mut Ui) {
        let Some(l) = &self.loaded else { return };
        let mut to_copy = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                if l.bundle.journal.is_empty() {
                    ui.label(format!("Journal: {NOT_IN_BUNDLE}"));
                }
                for area in report::area_keys(&l.bundle) {
                    let ev = l.bundle.events(&area);
                    let light = report::area_light(ev);
                    let fails = ev.iter().filter(|e| e.outcome == Outcome::Fail).count();
                    let warns = ev.iter().filter(|e| e.outcome == Outcome::Warn).count();
                    let id = ui.make_persistent_id(("area", &area));
                    egui::collapsing_header::CollapsingState::load_with_default_open(
                        ui.ctx(),
                        id,
                        light == Some(Outcome::Fail),
                    )
                    .show_header(ui, |ui| {
                        dot(ui, outcome_color(ui, light));
                        ui.label(RichText::new(area_label(&area)).strong());
                        let summary = if ev.is_empty() {
                            "keine Ereignisse".to_string()
                        } else {
                            format!("{} Ereignisse, {fails} Fehler, {warns} Warnungen", ev.len())
                        };
                        ui.label(RichText::new(summary).weak());
                        if !ev.is_empty() && ui.small_button("Bereich kopieren").clicked() {
                            to_copy = Some(report::area_text(&l.bundle, &area));
                        }
                    })
                    .body(|ui| {
                        if ev.is_empty() {
                            ui.label(RichText::new("Keine Ereignisse im Zeitfenster.").weak());
                        }
                        for e in ev.iter().rev() {
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Kopieren").clicked() {
                                    to_copy = Some(e.line());
                                }
                                ui.label(RichText::new(fmt_ms_short(e.at_ms)).monospace().weak());
                                ui.label(
                                    RichText::new(e.outcome.as_str())
                                        .monospace()
                                        .color(outcome_color(ui, Some(e.outcome))),
                                );
                                ui.label(RichText::new(&e.action).strong());
                                if e.count > 1 {
                                    let mut t = format!("x{}", e.count);
                                    if let Some(last) = e.last_ms {
                                        t.push_str(&format!(" bis {}", fmt_ms_short(last)));
                                    }
                                    ui.label(RichText::new(t).weak());
                                }
                                if let Some(d) = e.duration_ms {
                                    ui.label(RichText::new(format!("{d} ms")).weak());
                                }
                                if let Some(d) = &e.detail {
                                    ui.add(egui::Label::new(d.as_str()).wrap());
                                }
                            });
                        }
                    });
                }
            });
        if let Some(t) = to_copy {
            self.copy(ui, t);
        }
    }

    fn ui_system(&mut self, ui: &mut Ui) {
        let Some(l) = &self.loaded else { return };
        let b = &l.bundle;
        let sys = report::system_rows(b);
        let start = report::startup_rows(b);
        let env: Vec<(String, String)> = b
            .system()
            .and_then(|s| get(s, "env"))
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .map(|(k, v)| (k.clone(), crate::util::compact(v)))
                    .collect()
            })
            .unwrap_or_default();
        let mut to_copy = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("System");
                    if ui.small_button("Kopieren").clicked() {
                        to_copy = Some(rows_text(&sys));
                    }
                });
                kv_grid(ui, "sys", &sys);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.heading("Listen-Adressen (neuester Startbericht)");
                    if ui.small_button("Kopieren").clicked() {
                        to_copy = Some(rows_text(&start));
                    }
                });
                kv_grid(ui, "start", &start);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.heading("Umgebungsvariablen");
                    if !env.is_empty() && ui.small_button("Kopieren").clicked() {
                        to_copy = Some(rows_text(&env));
                    }
                });
                if env.is_empty() {
                    ui.label(NOT_IN_BUNDLE);
                } else {
                    kv_grid(ui, "env", &env);
                }
            });
        if let Some(t) = to_copy {
            self.copy(ui, t);
        }
    }

    fn refilter_log(&mut self) {
        if self.filter_cached.as_ref() == Some(&self.filter) {
            return;
        }
        let Some(l) = &self.loaded else { return };
        let tgt = self.filter.target.to_lowercase();
        let q = self.filter.search.to_lowercase();
        self.log_rows = l
            .bundle
            .log
            .iter()
            .enumerate()
            .filter(|(_, line)| match self.filter.min {
                Some(m) => line.level.is_some_and(|lv| lv >= m),
                None => true,
            })
            .filter(|(_, line)| tgt.is_empty() || line.target.to_lowercase().contains(&tgt))
            .filter(|(_, line)| q.is_empty() || line.message.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect();
        self.filter_cached = Some(self.filter.clone());
    }

    fn ui_log(&mut self, ui: &mut Ui) {
        if self
            .loaded
            .as_ref()
            .is_some_and(|l| l.bundle.file_text("logs/system.log").is_none())
        {
            ui.label(format!("Systemlog: {NOT_IN_BUNDLE}"));
            return;
        }
        let mut copy_all = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Level:");
            let label = |m: Option<Level>| match m {
                None => "Alle",
                Some(Level::Trace) => "ab TRACE",
                Some(Level::Debug) => "ab DEBUG",
                Some(Level::Info) => "ab INFO",
                Some(Level::Warn) => "ab WARN",
                Some(Level::Error) => "nur ERROR",
            };
            egui::ComboBox::from_id_salt("lvl")
                .selected_text(label(self.filter.min))
                .show_ui(ui, |ui| {
                    for m in [
                        None,
                        Some(Level::Debug),
                        Some(Level::Info),
                        Some(Level::Warn),
                        Some(Level::Error),
                    ] {
                        ui.selectable_value(&mut self.filter.min, m, label(m));
                    }
                });
            ui.label("Target:");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter.target)
                    .hint_text("z. B. ha")
                    .desired_width(140.0),
            );
            ui.label("Suche:");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter.search)
                    .hint_text("Text")
                    .desired_width(200.0),
            );
            if ui.button("Gefilterte kopieren").clicked() {
                copy_all = true;
            }
        });
        self.refilter_log();
        let Some(l) = &self.loaded else { return };
        let total = l.bundle.log.len();
        ui.label(RichText::new(format!("{} von {total} Zeilen", self.log_rows.len())).weak());
        ui.separator();
        let mut to_copy = None;
        if copy_all {
            to_copy = Some(
                self.log_rows
                    .iter()
                    .map(|&i| l.bundle.log[i].text() + "\n")
                    .collect::<String>(),
            );
        }
        let row_h = ui
            .spacing()
            .interact_size
            .y
            .max(ui.text_style_height(&TextStyle::Monospace));
        let rows = &self.log_rows;
        egui::ScrollArea::both().auto_shrink(false).show_rows(
            ui,
            row_h,
            rows.len(),
            |ui, range| {
                for &i in &rows[range] {
                    let line = &l.bundle.log[i];
                    ui.horizontal(|ui| {
                        ui.set_height(row_h);
                        if ui.small_button("Kopieren").clicked() {
                            to_copy = Some(line.text());
                        }
                        ui.label(RichText::new(&line.ts).monospace().weak());
                        if let Some(lv) = line.level {
                            ui.label(
                                RichText::new(format!("{:<5}", lv.as_str()))
                                    .monospace()
                                    .color(level_color(ui, Some(lv))),
                            );
                        }
                        if !line.target.is_empty() {
                            ui.label(RichText::new(&line.target).monospace().weak());
                        }
                        let (first, more) = first_line(&line.message);
                        let mut text = first.to_string();
                        if more > 0 {
                            text.push_str(&format!("  (+{more} Zeilen)"));
                        }
                        let r = ui.add(egui::Label::new(RichText::new(text).monospace()).extend());
                        if more > 0 {
                            r.on_hover_text(&line.message);
                        }
                    });
                }
            },
        );
        if let Some(t) = to_copy {
            self.copy(ui, t);
        }
    }

    fn ui_crashes(&mut self, ui: &mut Ui) {
        let Some(l) = &self.loaded else { return };
        let mut to_copy = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                if l.bundle.crash_reports.is_empty() {
                    ui.label("Keine Absturzberichte im Paket.");
                }
                for (name, text) in &l.bundle.crash_reports {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).strong());
                        if ui.small_button("Kopieren").clicked() {
                            to_copy = Some(text.clone());
                        }
                    });
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(egui::Label::new(RichText::new(text).monospace()).wrap());
                    });
                    ui.add_space(8.0);
                }
                if let Some(r) = &l.bundle.running {
                    ui.label(RichText::new("reports/running.json").strong());
                    let t = serde_json::to_string_pretty(r).unwrap_or_default();
                    ui.add(egui::Label::new(RichText::new(t).monospace()).wrap());
                }
            });
        if let Some(t) = to_copy {
            self.copy(ui, t);
        }
    }

    fn ui_audit(&mut self, ui: &mut Ui) {
        let Some(l) = &self.loaded else { return };
        if l.bundle.file_text("audit.jsonl").is_none() {
            ui.label(format!("Audit: {NOT_IN_BUNDLE}"));
            return;
        }
        let mut to_copy = None;
        ui.horizontal(|ui| {
            ui.label(format!("{} Einträge", l.bundle.audit.len()));
            if ui.button("Alles kopieren").clicked() {
                to_copy = Some(
                    l.bundle
                        .audit
                        .iter()
                        .map(|a| a.line() + "\n")
                        .collect::<String>(),
                );
            }
        });
        ui.separator();
        let row_h = ui.spacing().interact_size.y;
        let audit = &l.bundle.audit;
        egui::ScrollArea::both().auto_shrink(false).show_rows(
            ui,
            row_h,
            audit.len(),
            |ui, range| {
                for a in audit.iter().rev().skip(range.start).take(range.len()) {
                    ui.horizontal(|ui| {
                        ui.set_height(row_h);
                        if ui.small_button("Kopieren").clicked() {
                            to_copy = Some(a.line());
                        }
                        ui.label(RichText::new(fmt_rfc3339_local(&a.time)).monospace().weak());
                        let c = if a.success {
                            outcome_color(ui, Some(Outcome::Ok))
                        } else {
                            outcome_color(ui, Some(Outcome::Fail))
                        };
                        ui.label(
                            RichText::new(if a.success { "ok  " } else { "fail" })
                                .monospace()
                                .color(c),
                        );
                        ui.label(RichText::new(&a.actor).strong());
                        ui.label(&a.action);
                        if !a.target.is_empty() {
                            ui.label(RichText::new(&a.target).weak());
                        }
                        if !a.detail.is_empty() {
                            ui.add(egui::Label::new(&a.detail).extend());
                        }
                    });
                }
            },
        );
        if let Some(t) = to_copy {
            self.copy(ui, t);
        }
    }

    fn ui_updater(&mut self, ui: &mut Ui) {
        let Some(l) = &self.loaded else { return };
        let mut to_copy = None;
        if let Some(st) = l.bundle.state.get("updater") {
            let s = |p: &str| {
                get(st, p)
                    .map(crate::util::compact)
                    .unwrap_or_else(|| "-".into())
            };
            ui.label(format!(
                "Status: Phase {}, Ziel {}, Meldung {}",
                s("files.status.json.phase"),
                s("files.status.json.targetVersion"),
                s("files.status.json.message")
            ));
        }
        if l.bundle.updater_log.is_empty() {
            ui.label(format!("Updater-Log: {NOT_IN_BUNDLE}"));
            return;
        }
        if ui.button("Alles kopieren").clicked() {
            to_copy = Some(l.bundle.updater_log.join("\n"));
        }
        ui.separator();
        let row_h = ui.text_style_height(&TextStyle::Monospace);
        let lines = &l.bundle.updater_log;
        egui::ScrollArea::both()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show_rows(ui, row_h, lines.len(), |ui, range| {
                for line in &lines[range] {
                    let shown = match line.split_once(' ') {
                        Some((ts, rest)) if ts.contains('T') => {
                            format!("{}  {rest}", fmt_rfc3339_local(ts))
                        }
                        _ => line.clone(),
                    };
                    ui.add(egui::Label::new(RichText::new(shown).monospace()).extend());
                }
            });
        if let Some(t) = to_copy {
            self.copy(ui, t);
        }
    }

    fn select_raw(&mut self, idx: usize) {
        let Some(l) = &self.loaded else { return };
        let Some(f) = l.bundle.files.get(idx) else {
            return;
        };
        self.raw_selected = Some(idx);
        self.raw_lines = match &f.text {
            None => vec!["(Binärdatei, keine Textansicht)".into()],
            Some(t) if f.path.ends_with(".json") => serde_json::from_str::<Value>(t)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                .unwrap_or_else(|| t.clone())
                .lines()
                .map(str::to_string)
                .collect(),
            Some(t) if f.path.ends_with(".jsonl") => t
                .lines()
                .flat_map(|line| {
                    let pretty = serde_json::from_str::<Value>(line)
                        .ok()
                        .and_then(|v| serde_json::to_string_pretty(&v).ok())
                        .unwrap_or_else(|| line.to_string());
                    pretty.lines().map(str::to_string).collect::<Vec<_>>()
                })
                .collect(),
            Some(t) => t.lines().map(str::to_string).collect(),
        };
    }

    fn ui_raw(&mut self, ui: &mut Ui) {
        let mut select = None;
        let mut to_copy = None;
        {
            let Some(l) = &self.loaded else { return };
            egui::Panel::left("raw_list")
                .resizable(true)
                .default_size(280.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            for (i, f) in l.bundle.files.iter().enumerate() {
                                let text = format!("{}  ({})", f.path, fmt_bytes(f.size));
                                if ui
                                    .selectable_label(self.raw_selected == Some(i), text)
                                    .clicked()
                                {
                                    select = Some(i);
                                }
                            }
                        });
                });
            match self.raw_selected.and_then(|i| l.bundle.files.get(i)) {
                None => {
                    ui.label("Datei links auswählen.");
                }
                Some(f) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&f.path).strong());
                        if ui.small_button("Kopieren").clicked() {
                            to_copy = Some(self.raw_lines.join("\n"));
                        }
                    });
                    ui.separator();
                    let row_h = ui.text_style_height(&TextStyle::Monospace);
                    let lines = &self.raw_lines;
                    egui::ScrollArea::both()
                        .id_salt("raw_view")
                        .auto_shrink(false)
                        .show_rows(ui, row_h, lines.len(), |ui, range| {
                            for line in &lines[range] {
                                ui.add(egui::Label::new(RichText::new(line).monospace()).extend());
                            }
                        });
                }
            }
        }
        if let Some(i) = select {
            self.select_raw(i);
        }
        if let Some(t) = to_copy {
            self.copy(ui, t);
        }
    }
}
