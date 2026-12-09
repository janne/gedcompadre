#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod archive;
mod layout;
mod media;
mod timeline;
mod tree;
use archive::{Archive, discover};
use eframe::egui::{self, Color32, RichText, Ui};
use std::path::{Path, PathBuf};

const INK: Color32 = Color32::from_rgb(28, 66, 57);
const PAPER: Color32 = Color32::from_rgb(249, 248, 243);

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("Gedcompadre")
            .with_inner_size([1080., 740.])
            .with_min_inner_size([720., 460.]),
        ..Default::default()
    };
    eframe::run_native(
        "Gedcompadre · Släktarkiv",
        opts,
        Box::new(|cc| {
            let mut visuals = egui::Visuals::light();
            visuals.panel_fill = PAPER;
            visuals.hyperlink_color = INK;
            visuals.selection.bg_fill = Color32::from_rgb(183, 216, 198);
            visuals.selection.stroke.color = INK;
            visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(235, 240, 234);
            cc.egui_ctx.set_visuals(visuals);
            install_title_font(&cc.egui_ctx);
            cc.egui_ctx.style_mut(|s| {
                s.spacing.item_spacing = egui::vec2(8., 7.);
                s.spacing.button_padding = egui::vec2(10., 6.);
            });
            Ok(Box::new(Explorer::new(
                std::env::args_os().nth(1).map(PathBuf::from),
                cc.storage,
            )))
        }),
    )
}
const LAST_FILE: &str = "last_gedcom_path";
const LAST_PERSON: &str = "last_gedcom_person";
#[derive(Default)]
struct Explorer {
    db: Archive,
    file: Option<PathBuf>,
    error: Option<String>,
    query: String,
    hits: Vec<String>,
    selected: String,
    layout: layout::Layout,
    side_depth: usize,
    gallery: media::Gallery,
    timeline: timeline::Timeline,
    camera: tree::Camera,
    transition: Option<tree::Transition>,
    back: Vec<String>,
    forward: Vec<String>,
}
impl Explorer {
    fn new(argument: Option<PathBuf>, storage: Option<&dyn eframe::Storage>) -> Self {
        let mut app = Self::default();
        let remembered = storage
            .and_then(|s| s.get_string(LAST_FILE))
            .map(PathBuf::from);
        if let Some(path) = argument.as_ref().or(remembered.as_ref()) {
            let same_archive = remembered.as_ref().is_some_and(|saved| {
                path == saved
                    || std::fs::canonicalize(path)
                        .ok()
                        .is_some_and(|p| Some(p) == std::fs::canonicalize(saved).ok())
            });
            let person = if same_archive {
                storage.and_then(|s| s.get_string(LAST_PERSON))
            } else {
                None
            };
            app.open(path.clone(), person.as_deref());
        } else if Path::new("data").is_dir() {
            app.open_folder(Path::new("data"));
        }
        app
    }
    fn choose_file(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Välj din GEDCOM-fil")
            .add_filter("GEDCOM", &["ged", "zip"])
            .pick_file()
        {
            self.open(path, None);
        }
    }
    fn open_folder(&mut self, dir: &Path) {
        let candidates = discover(dir);
        if candidates.is_empty() {
            self.error = Some("Välj en GEDCOM-fil eller en zipfil med en GEDCOM-export.".into());
            return;
        }
        for path in candidates {
            if self.open(path, None) {
                return;
            }
        }
    }
    fn open(&mut self, path: PathBuf, preferred_person: Option<&str>) -> bool {
        let zipped = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
        let opened = if zipped {
            media::Gallery::from_zip(&path)
        } else {
            Archive::read(&path).map(|db| (db, media::Gallery::default()))
        };
        match opened {
            Ok((db, mut gallery)) => {
                if !zipped {
                    if let Some(root) = path.parent() {
                        gallery.add_gedcom(&db, |relative| {
                            let file = root.join(relative);
                            file.is_file().then_some(file)
                        });
                    }
                }
                let selected = preferred_person
                    .filter(|id| db.people.contains_key(*id))
                    .unwrap_or(&db.home)
                    .to_owned();
                *self = Self {
                    layout: layout::Layout::build(&db, &selected),
                    gallery,
                    hits: db.order.clone(),
                    selected,
                    db,
                    file: Some(std::path::absolute(&path).unwrap_or(path)),
                    ..Default::default()
                };
                true
            }
            Err(msg) => {
                self.error = Some(msg);
                false
            }
        }
    }
    fn select(&mut self, id: String) {
        self.change_person(id, false);
    }
    fn change_person(&mut self, id: String, follow: bool) {
        if self.selected != id {
            self.back.push(self.selected.clone());
            self.forward.clear();
            self.navigate(id, follow);
        } else if !follow {
            self.transition = None;
            self.camera.focus();
        }
    }
    fn navigate(&mut self, id: String, follow: bool) {
        let mut target = self.camera;
        if follow {
            target.follow_card(self.layout.positions[&id].x);
        } else {
            target.focus();
        }
        let layout = layout::Layout::with_side_groups(&self.db, &id, self.side_depth);
        let old = std::mem::replace(&mut self.layout, layout);
        let previous = std::mem::replace(&mut self.selected, id);
        if old.positions.contains_key(&previous) {
            self.transition = Some(tree::Transition::new(
                old,
                previous,
                &self.selected,
                self.camera,
                target,
            ));
        } else {
            self.camera = target;
        }
    }
}
fn history_arrow(ui: &mut Ui, enabled: bool, forward: bool, label: &str) -> bool {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("").min_size(egui::vec2(32., 28.)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let c = response.rect.center();
    let dx = if forward { 7. } else { -7. };
    let tip = c + egui::vec2(dx, 0.);
    let stroke = egui::Stroke::new(1.7_f32, if enabled { INK } else { Color32::GRAY });
    for start in [
        c - egui::vec2(dx, 0.),
        c + egui::vec2(0., -6.),
        c + egui::vec2(0., 6.),
    ] {
        ui.painter().line_segment([start, tip], stroke);
    }
    response.on_hover_text(label).clicked()
}
fn install_title_font(ctx: &egui::Context) {
    let path = if cfg!(target_os = "macos") {
        std::path::PathBuf::from("/System/Library/Fonts/Supplemental/Georgia.ttf")
    } else if cfg!(target_os = "linux") {
        std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf")
    } else {
        std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_default()
            .join("Fonts/georgia.ttf")
    };
    let mut fonts = egui::FontDefinitions::default();
    let mut family = fonts.families[&egui::FontFamily::Proportional].clone();
    if let Ok(bytes) = std::fs::read(path) {
        fonts
            .font_data
            .insert("Georgia".into(), egui::FontData::from_owned(bytes).into());
        family.insert(0, "Georgia".into());
    }
    fonts
        .families
        .insert(egui::FontFamily::Name("Rubrik".into()), family);
    ctx.set_fonts(fonts);
}
fn title(text: &str, size: f32) -> RichText {
    RichText::new(text)
        .font(egui::FontId::new(
            size,
            egui::FontFamily::Name("Rubrik".into()),
        ))
        .color(INK)
}
fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.);
    ui.label(title(text, 20.));
}

fn result_row(ui: &mut Ui, p: &archive::Person, selected: bool) -> bool {
    let (r, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.), egui::Sense::click());
    if selected || response.hovered() {
        ui.painter().rect_filled(
            r,
            5.,
            if selected {
                Color32::from_rgb(222, 237, 226)
            } else {
                PAPER
            },
        );
    }
    let paint = ui
        .painter()
        .with_clip_rect(ui.clip_rect().intersect(r.shrink(3.)));
    let years = p.years();
    let sub = if years.is_empty() {
        p.id.trim_matches('@').to_string()
    } else {
        years
    };
    let mut job = egui::text::LayoutJob::simple(
        p.name.clone(),
        egui::FontId::proportional(14.),
        INK,
        r.width() - 16.,
    );
    job.wrap.max_rows = 1;
    paint.galley(r.min + egui::vec2(8., 3.), paint.layout_job(job), INK);
    paint.text(
        r.min + egui::vec2(8., 23.),
        egui::Align2::LEFT_TOP,
        sub,
        egui::FontId::proportional(11.),
        Color32::DARK_GRAY,
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &p.name)
    });
    response.on_hover_text(&p.name).clicked()
}

impl eframe::App for Explorer {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(path) = self.file.as_deref().and_then(Path::to_str) {
            storage.set_string(LAST_FILE, path.to_owned());
            storage.set_string(LAST_PERSON, self.selected.clone());
        }
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let mut next = None;
        egui::TopBottomPanel::top("huvud")
            .frame(egui::Frame::NONE.fill(INK).inner_margin(14))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (mark, _) =
                        ui.allocate_exact_size(egui::vec2(28., 28.), egui::Sense::hover());
                    let c = mark.center();
                    for d in [
                        egui::vec2(-9., -7.),
                        egui::vec2(0., -11.),
                        egui::vec2(9., -7.),
                    ] {
                        ui.painter().line_segment(
                            [c + egui::vec2(0., 9.), c + d],
                            egui::Stroke::new(1.5_f32, Color32::LIGHT_GRAY),
                        );
                        ui.painter()
                            .circle_filled(c + d, 3., Color32::from_rgb(203, 222, 182));
                    }
                    ui.label(title("Gedcompadre", 23.).color(Color32::WHITE));
                    ui.add_space(8.);
                    ui.label(RichText::new("Släktarkiv").color(Color32::from_rgb(202, 225, 209)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Öppna GEDCOM…").clicked() {
                            self.choose_file();
                        }
                    });
                });
            });
        if let Some(msg) = self.error.clone() {
            egui::TopBottomPanel::top("fel").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(msg);
                    if ui.button("Stäng").clicked() {
                        self.error = None;
                    }
                });
            });
        }
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Some(file) = &self.file {
                    ui.small(format!(
                        "{} personer  ·  {} familjer",
                        self.db.people.len(),
                        self.db.families.len()
                    ));
                    ui.separator();
                    ui.small(file.file_name().unwrap_or_default().to_string_lossy())
                        .on_hover_text(file.display().to_string());
                } else {
                    ui.small("Ingen fil öppen");
                }
            });
        });
        egui::SidePanel::left("register")
            .frame(
                egui::Frame::NONE
                    .fill(Color32::WHITE)
                    .inner_margin(egui::Margin {
                        left: 14,
                        right: 4,
                        top: 14,
                        bottom: 14,
                    }),
            )
            .default_width(248.)
            .width_range(210.0..=420.0)
            .show(ctx, |ui| {
                heading(ui, "Hitta en person");
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .desired_width(f32::INFINITY)
                        .margin(egui::vec2(8., 7.))
                        .hint_text("Namn, årtal eller person-ID"),
                );
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
                    search.request_focus();
                }
                if search.changed() {
                    self.hits = self.db.search(&self.query);
                    if !self.query.trim().is_empty() {
                        let q = self.query.trim().to_lowercase();
                        let target = self
                            .hits
                            .iter()
                            .find(|id| self.db.people[*id].name.to_lowercase() == q)
                            .or(self.hits.first());
                        if let Some(id) = target {
                            self.select(id.clone());
                        }
                    }
                }
                if !self.query.trim().is_empty() {
                    ui.small(format!("{} träffar", self.hits.len()));
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, true])
                        .id_salt(("träffar", &self.query))
                        .max_height(ui.available_height() * 0.43)
                        .show_rows(ui, 42., self.hits.len(), |ui, range| {
                            for i in range {
                                let id = &self.hits[i];
                                if result_row(ui, &self.db.people[id], id == &self.selected) {
                                    next = Some(id.clone());
                                }
                            }
                        });
                }
                ui.add_space(8.);
                ui.separator();
                if let Some(p) = self.db.people.get(&self.selected) {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, true])
                        .id_salt(("person", &p.id))
                        .show(ui, |ui| {
                            ui.add_space(12.);
                            ui.small(format!("Personkort  ·  {}", p.id.trim_matches('@')));
                            ui.label(title(&p.name, 25.));
                            ui.label(
                                RichText::new(p.lifespan(chrono::Local::now().date_naive()))
                                    .color(INK),
                            );
                            self.gallery.show(ui, &p.id);
                            self.timeline.show(ui, &self.db, p);
                            let siblings: std::collections::BTreeSet<_> = p
                                .origins
                                .iter()
                                .flat_map(|f| &self.db.families[f].children)
                                .filter(|id| *id != &p.id)
                                .filter_map(|id| self.db.people.get(id).map(|p| (&p.name, id)))
                                .collect();
                            if !siblings.is_empty() {
                                ui.add_space(10.);
                                ui.collapsing(format!("Syskon ({})", siblings.len()), |ui| {
                                    for (name, id) in siblings {
                                        if ui.link(name).clicked() {
                                            next = Some(id.clone());
                                        }
                                    }
                                });
                            }
                        });
                }
            });
        if let Some(id) = next.take() {
            self.select(id);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(PAPER))
            .show(ctx, |ui| {
                if self.file.is_none() {
                    egui::Frame::NONE.inner_margin(20).show(ui, |ui| {
                        heading(ui, "Öppna ett släktarkiv");
                        ui.label("Välj en GEDCOM-fil eller en zipfil med en GEDCOM-export.");
                    });
                    return;
                }
                let mut fit = false;
                egui::Frame::NONE.inner_margin(10).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(title("Släktträd", 22.));
                        if history_arrow(ui, !self.back.is_empty(), false, "Bakåt") {
                            let id = self.back.pop().unwrap();
                            self.forward.push(self.selected.clone());
                            self.navigate(id, false);
                        }
                        if history_arrow(ui, !self.forward.is_empty(), true, "Framåt") {
                            let id = self.forward.pop().unwrap();
                            self.back.push(self.selected.clone());
                            self.navigate(id, false);
                        }
                        ui.separator();
                        let previous = self.side_depth;
                        egui::ComboBox::from_id_salt("sidogrenar")
                            .selected_text(layout::SIDE_GROUPS[self.side_depth])
                            .show_ui(ui, |ui| {
                                ui.label("Visa släktingar till och med");
                                for (depth, label) in layout::SIDE_GROUPS.iter().enumerate() {
                                    ui.selectable_value(&mut self.side_depth, depth, *label);
                                }
                            });
                        if self.side_depth != previous {
                            self.transition = None;
                            self.layout = layout::Layout::with_side_groups(
                                &self.db,
                                &self.selected,
                                self.side_depth,
                            );
                        }
                        if ui.button("−").on_hover_text("Zooma ut").clicked() {
                            self.transition = None;
                            self.camera.zoom(0.8, egui::Vec2::ZERO);
                        }
                        ui.label(format!("{:.0} %", self.camera.scale * 100.));
                        if ui.button("+").on_hover_text("Zooma in").clicked() {
                            self.transition = None;
                            self.camera.zoom(1.25, egui::Vec2::ZERO);
                        }
                        if ui.button("Anpassa zoom").clicked() {
                            fit = true;
                        }
                        if ui.button("Centrera").clicked() {
                            self.transition = None;
                            self.camera.focus();
                        }
                    });
                });
                ui.separator();
                next = tree::show(
                    ui,
                    &self.db,
                    &self.db.people[&self.selected],
                    &self.layout,
                    fit,
                    &mut self.camera,
                    &mut self.transition,
                );
            });
        if let Some(id) = next {
            self.change_person(id, true);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_and_navigate_mixed_family_links() {
        let db=archive::parse("0 HEAD\n1 _HOME @P1@\n0 @P1@ INDI\n1 NAME Åsa /Öberg/\n1 BIRT\n2 DATE 8 MAY 1901\n2 PLAC Lund\n1 FAMS @F@\n0 @P2@ INDI\n1 NAME Bo /Öberg/\n0 @P3@ INDI\n1 FAMC @F@\n0 @F@ FAM\n1 WIFE @P1@\n1 CHIL @P2@\n0 TRLR").unwrap();
        assert_eq!(db.search("1901 åSA"), ["@P1@"]);
        assert_eq!(db.people["@P1@"].events[0].date, "8 maj 1901");
        assert_eq!(db.families["@F@"].adults, ["@P1@"]);
        assert_eq!(db.families["@F@"].children, ["@P2@", "@P3@"]);
        assert_eq!(db.people["@P2@"].origins, ["@F@"]);
        let mut app = Explorer {
            selected: db.home.clone(),
            db,
            ..Default::default()
        };
        app.select("@P2@".into());
        assert_eq!(app.back, ["@P1@"]);
        assert_eq!(app.selected, "@P2@");
    }

    #[test]
    fn restores_last_person_only_in_the_remembered_archive() {
        #[derive(Default)]
        struct Storage(std::collections::HashMap<String, String>);
        impl eframe::Storage for Storage {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }
            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.into(), value);
            }
            fn flush(&mut self) {}
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.ged");
        let other = dir.path().join("other.ged");
        std::fs::write(&path, "0 HEAD\n1 _HOME @A@\n0 @A@ INDI\n0 @B@ INDI").unwrap();
        std::fs::copy(&path, &other).unwrap();
        let mut storage = Storage::default();
        let mut app = Explorer::new(Some(path.clone()), None);
        app.select("@B@".into());
        eframe::App::save(&mut app, &mut storage);
        let reopened = Explorer::new(None, Some(&storage));
        assert_eq!(reopened.selected, "@B@");
        assert!(reopened.layout.positions.contains_key("@B@"));
        assert!(reopened.back.is_empty());
        assert_eq!(Explorer::new(Some(other), Some(&storage)).selected, "@A@");
        std::fs::write(path, "0 @A@ INDI").unwrap();
        assert_eq!(Explorer::new(None, Some(&storage)).selected, "@A@");
    }

    #[test]
    #[ignore = "kräver en lokal GEDCOM-fil i data/"]
    fn local_archive() {
        let mut app = Explorer::default();
        app.open_folder(Path::new("data"));
        assert!(app.file.as_ref().is_some_and(|p| p.is_absolute()));
        let reopened = Explorer::new(app.file.clone(), None);
        assert_eq!(app.file, reopened.file);
        assert_eq!(app.db.people.len(), reopened.db.people.len());
        assert!(app.file.is_some());
        assert!(app.layout.positions.contains_key(&app.selected));
        assert!(app.layout.positions.len() < app.db.people.len());
        let positions = app
            .layout
            .positions
            .values()
            .map(|pos| (pos.x.to_bits(), pos.y.to_bits()))
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(positions.len(), app.layout.positions.len());
        assert!(!app.db.search(&app.selected).is_empty());
        let family = app
            .db
            .families
            .values()
            .find(|f| !f.adults.is_empty() && !f.children.is_empty())
            .unwrap();
        let parent = family.adults[0].clone();
        let child = family.children[0].clone();
        assert!(app.db.people.contains_key(&parent) && app.db.people.contains_key(&child));
        app.select(parent.clone());
        app.select(child);
        assert_eq!(app.back.last(), Some(&parent));
    }
}
