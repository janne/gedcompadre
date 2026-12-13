#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use gedcompadre::archive;
mod layout;
mod media;
mod palette;
mod timeline;
mod tree;
use archive::{Archive, discover};
use eframe::egui::{self, RichText, Ui};
use std::path::{Path, PathBuf};

use palette::{INK, PAPER};

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("icons/Gedcompadre.png"))
        .expect("Inbyggd programikon");
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("Gedcompadre")
            .with_icon(icon)
            .with_inner_size([1080., 740.])
            .with_min_inner_size([720., 460.]),
        ..Default::default()
    };
    eframe::run_native(
        "Gedcompadre · Släktarkiv",
        opts,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(palette::visuals());
            install_title_font(&cc.egui_ctx);
            cc.egui_ctx.style_mut(|s| {
                s.spacing.item_spacing = egui::vec2(8., 7.);
                s.spacing.button_padding = egui::vec2(10., 6.);
                // egui's small text (9 pt) is hard to read on the person card.
                if let Some(small) = s.text_styles.get_mut(&egui::TextStyle::Small) {
                    small.size = 11.;
                }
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
/// A Disgen database being exported in the background.
struct Loading {
    source: PathBuf,
    preferred: Option<(String, String)>,
    result: std::sync::mpsc::Receiver<Result<Exported, String>>,
}
/// The GEDZIP file made from Disgen, kept for Exportera….
struct Exported {
    gdz: PathBuf,
    _dir: tempfile::TempDir,
    packed: usize,
    /// Files Disgen refers to that were not found in DgPic.
    missing: Vec<String>,
}
#[derive(Default)]
struct Explorer {
    db: Archive,
    /// The open file, or Disgen's data folder.
    file: Option<PathBuf>,
    error: Option<String>,
    /// A short message about what just happened, such as a finished export.
    notice: Option<String>,
    /// More about the notice, shown on hover.
    notice_detail: Option<String>,
    loading: Option<Loading>,
    exported: Option<Exported>,
    query: String,
    hits: Vec<String>,
    hit: usize,
    focus_search: bool,
    /// The focus person the tree is laid out around.
    selected: String,
    /// The person shown in the side panel and framed in the tree.
    chosen: String,
    /// The person the side panel showed last, to scroll it to the top on a change.
    card_shown: String,
    /// Whether the list of search hits is unfolded below the search field.
    list_open: bool,
    /// How far the hit list is scrolled, to keep the current hit in view.
    list_offset: f32,
    layout: layout::Layout,
    side_depth: usize,
    /// "Inga syskon" in the menu: the focus row without siblings.
    hide_siblings: bool,
    gallery: media::Gallery,
    timeline: timeline::Timeline,
    camera: tree::Camera,
    transition: Option<tree::Transition>,
    back: Vec<String>,
    forward: Vec<String>,
    /// The person the search last showed. While the tree still stands on
    /// that person, the next hit replaces it in the history, so typing an
    /// ID letter by letter leaves one step back to where the search began.
    search_shown: Option<String>,
    /// The Disgen flag picked in the tree's flag menu.
    marked_flag: Option<String>,
    /// The people who have the picked flag, outlined in the tree.
    marked: std::collections::HashSet<String>,
    /// How many people have each flag, counted when the menu first opens.
    flag_counts: std::collections::HashMap<String, usize>,
    /// The people with the picked flag in the order the arrows step
    /// through them: the person the flag names first, then the youngest.
    flag_order: Vec<String>,
    /// Where in `flag_order` the tree stands.
    flag_step: Option<usize>,
    /// The person the flag list last showed, like `search_shown`.
    flag_shown: Option<String>,
    flag_list_open: bool,
    flag_list_offset: f32,
    /// Scroll the flag list to the focus after an arrow was used.
    flag_follow: bool,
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
            app.open(path.clone(), person.as_deref().map(|id| (id, "")));
        } else if Path::new("data").is_dir() {
            app.open_folder(Path::new("data"));
        }
        app
    }
    fn choose_file(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Välj din GEDCOM-fil")
            .add_filter("GEDCOM", &["ged", "zip", "gdz"])
            .pick_file()
        {
            // Stay with the focus person when the new file has the same person,
            // e.g. a newer export of the same tree.
            let name = self.db.people.get(&self.selected).map(|p| p.name.clone());
            let id = self.selected.clone();
            self.open(path, name.as_ref().map(|name| (id.as_str(), name.as_str())));
        }
    }
    fn choose_disgen(&mut self) {
        let Some(dir) = rfd::FileDialog::new()
            .set_title("Välj Disgens datamapp (den som innehåller Data och DgPic)")
            .pick_folder()
        else {
            return;
        };
        if !gedcompadre::disgen::is_folder(&dir) {
            self.error = Some(
                "Mappen innehåller inte Disgens databas. Välj Disgens datamapp, den som innehåller mapparna Data och DgPic."
                    .into(),
            );
            return;
        }
        let name = self.db.people.get(&self.selected).map(|p| p.name.clone());
        let id = self.selected.clone();
        self.open(dir, name.as_ref().map(|name| (id.as_str(), name.as_str())));
    }
    /// Export Disgen to a GEDZIP file in the background, then open it.
    fn open_disgen(&mut self, source: PathBuf, preferred: Option<(&str, &str)>) {
        let (send, result) = std::sync::mpsc::channel();
        let input = source.clone();
        std::thread::spawn(move || {
            let made = (|| {
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                let gdz = dir.path().join("Disgen.gdz");
                let summary = gedcompadre::disgen::export(&input, &gdz)?;
                Ok(Exported {
                    gdz,
                    _dir: dir,
                    packed: summary.packed,
                    missing: summary.missing,
                })
            })();
            let _ = send.send(made);
        });
        self.error = None;
        self.notice = None;
        self.notice_detail = None;
        self.loading = Some(Loading {
            source,
            preferred: preferred.map(|(id, name)| (id.to_owned(), name.to_owned())),
            result,
        });
    }
    fn receive_disgen(&mut self, ctx: &egui::Context) {
        let Some(loading) = &self.loading else {
            return;
        };
        let made = match loading.result.try_recv() {
            Ok(made) => made,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("Disgen kunde inte läsas.".into())
            }
        };
        let Loading {
            source, preferred, ..
        } = self.loading.take().unwrap();
        match made {
            Ok(exported) => {
                let preferred = preferred.as_ref().map(|(i, n)| (i.as_str(), n.as_str()));
                if self.open(exported.gdz.clone(), preferred) {
                    self.file = Some(std::path::absolute(&source).unwrap_or(source));
                    // Tell how many pictures and files came along, and which are missing.
                    let found = format!("{} bilder och filer från DgPic", exported.packed);
                    if exported.missing.is_empty() {
                        self.notice = Some(found);
                    } else {
                        self.notice = Some(format!(
                            "{found}, {} saknas",
                            exported.missing.len()
                        ));
                        self.notice_detail = Some(format!(
                            "Saknas i DgPic:\n{}",
                            exported.missing.join("\n")
                        ));
                    }
                    self.exported = Some(exported);
                }
            }
            Err(e) => self.error = Some(format!("Disgen kunde inte läsas. {e}")),
        }
    }
    /// The GEDCOM 7 file that Exportera… copies: the one made from Disgen,
    /// or the open file when it already is one.
    fn exportable(&self) -> Option<&Path> {
        self.exported.as_ref().map(|e| e.gdz.as_path()).or_else(|| {
            self.file.as_deref().filter(|f| {
                f.extension().is_some_and(|e| e.eq_ignore_ascii_case("gdz"))
            })
        })
    }
    fn export(&mut self) {
        let Some(from) = self.exportable().map(Path::to_owned) else {
            return;
        };
        let stem = self
            .file
            .as_deref()
            .and_then(Path::file_stem)
            .map_or("Släktarkiv".into(), |s| s.to_string_lossy().into_owned());
        let name = if self.exported.is_some() {
            format!("{stem} {}.gdz", chrono::Local::now().format("%Y-%m-%d"))
        } else {
            format!("{stem}.gdz")
        };
        let Some(dest) = rfd::FileDialog::new()
            .set_title("Exportera till GEDCOM 7")
            .set_file_name(&name)
            .add_filter("GEDCOM 7 (GEDZIP)", &["gdz"])
            .save_file()
        else {
            return;
        };
        match std::fs::copy(&from, &dest) {
            Ok(_) => {
                self.notice = Some(format!("Exporterade {}", dest.display()));
                self.notice_detail = None;
                self.error = None;
            }
            Err(e) => self.error = Some(format!("Exporten kunde inte sparas. {e}")),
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
    /// Open an archive. `preferred_person` is an id and name to focus if the
    /// archive has that person; an empty name accepts any name.
    fn open(&mut self, path: PathBuf, preferred_person: Option<(&str, &str)>) -> bool {
        // Disgen's data folder or backup is exported to GEDCOM 7 first.
        if gedcompadre::disgen::is_folder(&path)
            || (archive::is_zip(&path) && gedcompadre::disgen::is_backup(&path))
        {
            self.open_disgen(path, preferred_person);
            return true;
        }
        let zipped = archive::is_zip(&path);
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
                    .filter(|(id, name)| {
                        db.people
                            .get(*id)
                            .is_some_and(|p| name.is_empty() || p.name == *name)
                    })
                    .map_or(db.home.as_str(), |(id, _)| id)
                    .to_owned();
                *self = Self {
                    layout: layout::Layout::build(&db, &selected),
                    gallery,
                    chosen: selected.clone(),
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
    /// Make `id` the focus person and centre its card. With `frame` the
    /// card is also zoomed to a comfortable reading size, even if it already
    /// was the focus.
    fn change_person(&mut self, id: String, frame: bool) {
        if self.selected != id {
            self.back.push(self.selected.clone());
            self.forward.clear();
            self.navigate(id, frame);
        } else {
            self.chosen = id;
            let mut target = self.camera;
            if frame {
                target.frame();
            } else {
                target.focus();
            }
            self.transition = Some(tree::Transition::camera(self.camera, target));
        }
    }
    fn navigate(&mut self, id: String, frame: bool) {
        let mut target = self.camera;
        if frame {
            target.frame();
        } else {
            target.focus();
        }
        self.chosen = id.clone();
        let layout =
            layout::Layout::with_options(&self.db, &id, !self.hide_siblings, self.side_depth);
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
    fn mark_flag(&mut self, flag: Option<String>) {
        self.marked = match &flag {
            Some(flag) => self
                .db
                .people
                .values()
                .filter(|p| p.flags.contains(flag))
                .map(|p| p.id.clone())
                .collect(),
            None => Default::default(),
        };
        self.flag_order = self.marked.iter().cloned().collect();
        let named = flag
            .as_ref()
            .and_then(|f| self.db.flags.get(f))
            .and_then(|f| f.person(&self.db));
        let db = &self.db;
        let marked = &self.marked;
        // The start of a branch has no child with the flag.
        let starts_branch = |p: &archive::Person| {
            !p.households
                .iter()
                .filter_map(|f| db.families.get(f))
                .flat_map(|f| &f.children)
                .any(|c| marked.contains(c))
        };
        let year = |p: &archive::Person| {
            p.events
                .iter()
                .filter(|e| matches!(e.label, "Födelse" | "Dop"))
                .find_map(|e| {
                    e.date
                        .split(|c: char| !c.is_ascii_digit())
                        .find(|w| w.len() == 4)
                        .and_then(|w| w.parse::<i32>().ok())
                })
        };
        self.flag_order.sort_by_cached_key(|id| {
            let p = &db.people[id];
            let y = year(p);
            (
                Some(id.as_str()) != named,
                !starts_branch(p),
                y.is_none(),
                std::cmp::Reverse(y),
                p.name.clone(),
            )
        });
        self.flag_step = None;
        self.flag_shown = None;
        self.marked_flag = flag;
    }
    /// Show the next or previous person with the picked flag, or the first
    /// one when `forward` is None.
    fn step_flag(&mut self, forward: Option<bool>) {
        let n = self.flag_order.len();
        if n == 0 {
            return;
        }
        let i = match (self.flag_step, forward) {
            (Some(i), Some(true)) => (i + 1) % n,
            (Some(i), Some(false)) => (i + n - 1) % n,
            (None, Some(false)) => n - 1,
            _ => 0,
        };
        self.flag_step = Some(i);
        let id = self.flag_order[i].clone();
        let last = self.flag_shown.take();
        self.show_in_turn(id.clone(), last.as_ref());
        self.flag_shown = Some(id);
    }
    /// Show one of a list of people in turn. While the tree still stands on
    /// `last`, the one the list showed before, the new person replaces it
    /// in the history, so stepping leaves one step back to where it began.
    fn show_in_turn(&mut self, id: String, last: Option<&String>) {
        if last == Some(&self.selected) && self.selected != id {
            self.forward.clear();
            self.navigate(id, true);
        } else {
            self.change_person(id, true);
        }
    }
    /// The flag menu: every flag in Disgen's order under its headings, with
    /// how many people have it. The picked flag outlines its people in the tree.
    fn flag_menu(&mut self, ui: &mut Ui) {
        if self.db.flags.is_empty() {
            return;
        }
        if self.flag_counts.is_empty() {
            for p in self.db.people.values() {
                for flag in &p.flags {
                    *self.flag_counts.entry(flag.clone()).or_default() += 1;
                }
            }
        }
        let mut flag = self.marked_flag.clone();
        let selected = match flag.as_ref().and_then(|id| self.db.flags.get(id)) {
            Some(f) => {
                let label = f.label();
                let short: String = label.chars().take(26).collect();
                if short.len() < label.len() {
                    format!("{}…", short.trim_end())
                } else {
                    label
                }
            }
            None => "Flagga".into(),
        };
        let menu = button_high(ui, |ui| egui::ComboBox::from_id_salt("flagga")
            .selected_text(selected)
            .height(520.)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut flag, None, "Ingen flagga");
                let mut flags: Vec<_> = self.db.flags.iter().collect();
                flags.sort_by_cached_key(|(_, f)| f.name.to_lowercase());
                for (id, f) in flags {
                    if f.is_heading() {
                        ui.add_space(6.);
                        ui.small(f.label());
                        continue;
                    }
                    let count = self.flag_counts.get(id).copied().unwrap_or(0);
                    // Room before the text for the flag's colour, as on the card.
                    let mut text = egui::text::LayoutJob::default();
                    text.append(
                        &format!("{} ({count})", f.label()),
                        DOT_ROOM,
                        egui::TextFormat::simple(
                            egui::TextStyle::Button.resolve(ui.style()),
                            ui.visuals().text_color(),
                        ),
                    );
                    let row = ui.selectable_value(&mut flag, Some(id.clone()), text);
                    let centre = egui::pos2(
                        row.rect.left() + ui.spacing().button_padding.x + 5.,
                        row.rect.center().y,
                    );
                    ui.painter().circle_filled(centre, 4., flag_color(f));
                }
            })
            .response)
        .on_hover_text("Visa vilka som har en Disgen-flagga och gå till dem");
        // The flag menu opens where the list would be.
        if menu.clicked() {
            self.flag_list_open = false;
        }
        if flag != self.marked_flag {
            self.mark_flag(flag);
            self.step_flag(None);
            self.flag_list_open = true;
            self.flag_list_offset = 0.;
        }
        if self.marked_flag.is_none() {
            return;
        }
        // Where the tree stands in the list, if the focus has the flag.
        let current = self.flag_order.iter().position(|id| *id == self.selected);
        let n = self.flag_order.len();
        let counter = match current {
            Some(i) => format!("{} / {n}", i + 1),
            None => format!("{n} st"),
        };
        let button = ui
            .selectable_label(self.flag_list_open, counter)
            .on_hover_text("Visa alla med flaggan");
        if button.clicked() {
            self.flag_list_open = !self.flag_list_open;
        }
        if !self.flag_list_open {
            return;
        }
        let anchor = menu.rect.union(button.rect);
        let mut step = None;
        // While the list is open the arrow keys step through it instead of
        // the tree, unless a text field such as the search has the keys.
        let typing = ui.memory(|m| m.focused().is_some());
        if !typing {
            ui.input_mut(|i| {
                use egui::{Key, Modifiers};
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    step = Some(false);
                } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    step = Some(true);
                } else if i.consume_key(Modifiers::NONE, Key::Enter)
                    || i.consume_key(Modifiers::NONE, Key::Escape)
                {
                    self.flag_list_open = false;
                    self.flag_shown = None;
                }
            });
            if !self.flag_list_open {
                return;
            }
        }
        let mut pick = None;
        let follow = self.flag_follow;
        let rect = popup(ui, "flaggträffar", anchor, anchor.width().max(340.), |ui| {
            ui.horizontal(|ui| {
                if icon_button(ui, n > 1, Icon::Up, "Föregående med flaggan (↑)") {
                    step = Some(false);
                }
                if icon_button(ui, n > 1, Icon::Down, "Nästa med flaggan (↓)") {
                    step = Some(true);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let counter = match current {
                        Some(i) => format!("{} / {n} med flaggan", i + 1),
                        None => format!("{n} med flaggan"),
                    };
                    ui.label(RichText::new(counter).color(palette::MUTED));
                });
            });
            let mut offset = self.flag_list_offset;
            pick = person_rows(
                ui,
                &self.db,
                &self.flag_order,
                current,
                &mut offset,
                follow,
                "flaggträfflista",
            );
            self.flag_list_offset = offset;
        });
        self.flag_follow = step.is_some();
        if let Some(forward) = step {
            self.step_flag(Some(forward));
        }
        if let Some(i) = pick {
            self.flag_step = Some(i);
            let id = self.flag_order[i].clone();
            let last = self.flag_shown.take();
            self.show_in_turn(id.clone(), last.as_ref());
            self.flag_shown = Some(id);
        }
        if clicked_outside(ui, rect, anchor) {
            self.flag_list_open = false;
            self.flag_shown = None;
        }
    }
    fn run_search(&mut self) {
        self.find_hits();
        self.show_hit();
    }
    /// Search without moving the tree, preferring an exact name match.
    fn find_hits(&mut self) {
        self.hits = if self.query.trim().is_empty() {
            Vec::new()
        } else {
            self.db.search(&self.query)
        };
        // An exact person ID or Disgen reference number comes first, then
        // exact names, then the rest in name order. "I1144", "i1144" and
        // "@I1144@" all match @I1144@, and "2:304" matches Disgen's 2:304.
        let q = self.query.trim().to_lowercase();
        let bare = q.trim_matches('@');
        let db = &self.db;
        self.hits.sort_by_key(|id| {
            if id.trim_matches('@').to_lowercase() == bare || db.people[id].reference == q {
                0
            } else if db.people[id].name.to_lowercase() == q {
                1
            } else {
                2
            }
        });
        self.hit = 0;
    }
    /// The hits as clickable rows, ten at a time, with the current one marked.
    /// Returns the row that was clicked.
    fn hit_rows(&mut self, ui: &mut Ui, follow: bool) -> Option<usize> {
        let mut offset = self.list_offset;
        let picked = person_rows(
            ui,
            &self.db,
            &self.hits,
            Some(self.hit),
            &mut offset,
            follow,
            "sökträfflista",
        );
        self.list_offset = offset;
        picked
    }
    fn step_hit(&mut self, forward: bool) {
        let n = self.hits.len();
        if n > 0 {
            self.hit = if forward {
                (self.hit + 1) % n
            } else {
                (self.hit + n - 1) % n
            };
            self.show_hit();
        }
    }
    fn show_hit(&mut self) {
        if let Some(id) = self.hits.get(self.hit).cloned() {
            // Show the hit the same way as the Fokusera button.
            let last = self.search_shown.take();
            self.show_in_turn(id.clone(), last.as_ref());
            self.search_shown = Some(id);
        }
    }
    fn search_field(&mut self, ui: &mut Ui) {
        let field = egui::Id::new("sökfält");
        let focused = ui.memory(|m| m.has_focus(field));
        let mut step = None;
        let mut pick = None;
        let mut done = false;
        let mut clear = false;
        ui.input_mut(|i| {
            use egui::{Key, Modifiers};
            if i.consume_key(Modifiers::COMMAND, Key::F) {
                self.focus_search = true;
            }
            // Escape closes the search even after a click in the tree took the focus.
            if (focused || !self.query.is_empty()) && i.consume_key(Modifiers::NONE, Key::Escape)
            {
                clear = true;
                return;
            }
            if !focused {
                return;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                step = Some(false);
            } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                step = Some(true);
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                // The hit is already shown; Return just puts the list away.
                done = true;
            }
        });
        let mut changed = false;
        // Hela fältet flyttar till nästa rad i verktygsraden om det inte får plats.
        const WIDTH: f32 = 252.;
        if ui.available_width() < WIDTH {
            ui.end_row();
        }
        let frame = egui::Frame::NONE
            .fill(palette::SURFACE)
            .stroke(egui::Stroke::new(
                1_f32,
                if focused { palette::SAGE_EDGE } else { palette::RULE },
            ))
            .corner_radius(15)
            .inner_margin(egui::Margin::symmetric(8, 1))
            .show(ui, |ui| ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                let (r, _) = ui.allocate_exact_size(egui::vec2(18., 26.), egui::Sense::hover());
                paint_icon(ui, r, Icon::Search, palette::MUTED);
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id(field)
                        .frame(false)
                        .desired_width(190.)
                        .hint_text("Sök person"),
                );
                if std::mem::take(&mut self.focus_search) {
                    edit.request_focus();
                }
                changed = edit.changed();
                // Clicking the field shows the hits of the last search again.
                if (edit.clicked() || edit.gained_focus()) && !self.query.trim().is_empty() {
                    if self.hits.is_empty() {
                        self.find_hits();
                    }
                    self.list_open = true;
                }
                let (r, response) =
                    ui.allocate_exact_size(egui::vec2(18., 26.), egui::Sense::click());
                if !self.query.is_empty() {
                    let c = r.center();
                    let fill = if response.hovered() { INK } else { palette::MUTED };
                    ui.painter().circle_filled(c, 7.5, fill);
                    let stroke = egui::Stroke::new(1.5_f32, palette::SURFACE);
                    for d in [egui::vec2(3., 3.), egui::vec2(3., -3.)] {
                        ui.painter().line_segment([c - d, c + d], stroke);
                    }
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Rensa sökningen")
                    });
                    if response.on_hover_text("Rensa sökningen").clicked() {
                        clear = true;
                    }
                }
            }));
        let anchor = frame.response.rect;
        if changed || step.is_some() {
            self.list_open = !self.query.trim().is_empty();
        }
        if self.list_open && !self.query.trim().is_empty() {
            let rect = popup(ui, "sökträffar", anchor, anchor.width(), |ui| {
                ui.horizontal(|ui| {
                    let many = self.hits.len() > 1;
                    if icon_button(ui, many, Icon::Up, "Föregående träff (↑)") {
                        step = Some(false);
                    }
                    if icon_button(ui, many, Icon::Down, "Nästa träff (↓)") {
                        step = Some(true);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let counter = match self.hits.len() {
                            0 => "Inga träffar".into(),
                            n => format!("{} / {n} träffar", self.hit + 1),
                        };
                        ui.label(RichText::new(counter).color(palette::MUTED));
                    });
                });
                if !self.hits.is_empty() {
                    pick = pick.or(self.hit_rows(ui, step.is_some() || changed));
                }
            });
            // A click anywhere else puts the list away.
            if clicked_outside(ui, rect, anchor) {
                self.list_open = false;
                self.search_shown = None;
            }
        }
        if changed {
            self.run_search();
        }
        if let Some(forward) = step {
            self.step_hit(forward);
            // Keep typing and stepping with the keyboard after clicking an arrow.
            self.focus_search = !focused;
        }
        if let Some(i) = pick {
            self.hit = i;
            self.show_hit();
        }
        if pick.is_some() || done {
            // The next search starts a new step in the history.
            self.search_shown = None;
            self.list_open = false;
            ui.memory_mut(|m| m.surrender_focus(field));
        }
        if clear {
            self.search_shown = None;
            self.query.clear();
            self.hits.clear();
            self.list_open = false;
            ui.memory_mut(|m| m.surrender_focus(field));
        }
    }
}
#[derive(Clone, Copy)]
enum Icon {
    Search,
    Up,
    Down,
}
fn paint_icon(ui: &Ui, r: egui::Rect, icon: Icon, color: egui::Color32) {
    let c = r.center();
    let p = ui.painter();
    let stroke = egui::Stroke::new(1.6_f32, color);
    let v = egui::vec2;
    match icon {
        Icon::Search => {
            p.circle_stroke(c + v(-2., -2.), 5.5, stroke);
            p.line_segment([c + v(2., 2.), c + v(6.5, 6.5)], stroke);
        }
        Icon::Up | Icon::Down => {
            let d = if matches!(icon, Icon::Up) { 1. } else { -1. };
            let tip = c + v(0., -7. * d);
            p.line_segment([c + v(0., 7. * d), tip], stroke);
            p.line_segment([c + v(-5., -2. * d), tip], stroke);
            p.line_segment([c + v(5., -2. * d), tip], stroke);
        }
    }
}
fn icon_button(ui: &mut Ui, enabled: bool, icon: Icon, label: &str) -> bool {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("").frame(false).min_size(egui::vec2(28., 28.)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let color = if enabled { INK } else { palette::MUTED };
    paint_icon(ui, response.rect, icon, color);
    response.on_hover_text(label).clicked()
}
/// A scrolling list of people, ten rows high, with their years at the
/// right. `current` is highlighted and, with `follow`, scrolled into view.
/// Returns the row that was clicked.
fn person_rows(
    ui: &mut Ui,
    db: &Archive,
    ids: &[String],
    current: Option<usize>,
    offset: &mut f32,
    follow: bool,
    salt: &str,
) -> Option<usize> {
    const ROW: f32 = 26.;
    const SHOWN: usize = 10;
    let view = ROW * ids.len().min(SHOWN) as f32;
    if follow && current.is_some() {
        let top = ROW * current.unwrap_or(0) as f32;
        *offset = offset.clamp(top + ROW - view, top);
    }
    let mut picked = None;
    ui.add_space(2.);
    // The list's height counts the row spacing too, so rows sit edge to edge.
    ui.spacing_mut().item_spacing.y = 0.;
    let output = egui::ScrollArea::vertical()
        .id_salt(salt)
        .max_height(view)
        .auto_shrink([false, true])
        .vertical_scroll_offset(*offset)
        .show_rows(ui, ROW, ids.len(), |ui, rows| {
            for i in rows {
                let p = &db.people[&ids[i]];
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), ROW),
                    egui::Sense::click(),
                );
                if Some(i) == current || response.hovered() {
                    let fill = if Some(i) == current {
                        palette::SAGE_TINT
                    } else {
                        ui.visuals().widgets.hovered.weak_bg_fill
                    };
                    ui.painter().rect_filled(rect, 6, fill);
                }
                let years = ui.painter().layout_no_wrap(
                    p.lifespan(),
                    egui::TextStyle::Small.resolve(ui.style()),
                    palette::MUTED,
                );
                let inner = rect.shrink2(egui::vec2(6., 0.));
                let name = ui.fonts(|f| {
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        p.name.clone(),
                        egui::TextStyle::Body.resolve(ui.style()),
                        INK,
                    );
                    job.wrap = egui::text::TextWrapping::truncate_at_width(
                        (inner.width() - years.size().x - 8.).max(30.),
                    );
                    f.layout_job(job)
                });
                let painter = ui.painter();
                painter.galley(
                    egui::pos2(inner.left(), inner.center().y - name.size().y / 2.),
                    name,
                    INK,
                );
                painter.galley(
                    egui::pos2(
                        inner.right() - years.size().x,
                        inner.center().y - years.size().y / 2.,
                    ),
                    years,
                    palette::MUTED,
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &p.name)
                });
                if response.clicked() {
                    picked = Some(i);
                }
            }
        });
    *offset = output.state.offset.y;
    ui.add_space(4.);
    picked
}
/// A list that drops down below `anchor` and floats over the tree.
fn popup(ui: &Ui, id: &str, anchor: egui::Rect, width: f32, add: impl FnOnce(&mut Ui)) -> egui::Rect {
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor.left_bottom() + egui::vec2(0., 6.))
        .show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(palette::SURFACE)
                .stroke(egui::Stroke::new(1_f32, palette::RULE))
                .corner_radius(12)
                .shadow(ui.visuals().popup_shadow)
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.set_width(width - 16.);
                    add(ui);
                });
        })
        .response
        .rect
}
/// Whether a click landed outside both rectangles, which puts a list away.
fn clicked_outside(ui: &Ui, list: egui::Rect, anchor: egui::Rect) -> bool {
    ui.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !list.contains(p) && !anchor.contains(p))
    })
}
/// Lay out a ComboBox so that it lines up with the buttons beside it.
/// egui centres a box as high as `interact_size` and draws the taller
/// menu button down from its top, so it would sit lower than the buttons.
fn button_high<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let height =
            ui.text_style_height(&egui::TextStyle::Button) + 2. * ui.spacing().button_padding.y;
        ui.spacing_mut().interact_size.y = height;
        add(ui)
    })
    .inner
}
/// The space before a flag's text where its colour dot goes.
const DOT_ROOM: f32 = 16.;
/// A flag's colour in Disgen, from a Windows 0x00BBGGRR value, or a muted
/// grey for a flag without one.
fn flag_color(f: &archive::Flag) -> egui::Color32 {
    f.color.map_or(palette::MUTED, |c| {
        egui::Color32::from_rgb(c as u8, (c >> 8) as u8, (c >> 16) as u8)
    })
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
    let stroke = egui::Stroke::new(1.7_f32, if enabled { INK } else { palette::MUTED });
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

impl eframe::App for Explorer {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(path) = self.file.as_deref().and_then(Path::to_str) {
            storage.set_string(LAST_FILE, path.to_owned());
            storage.set_string(LAST_PERSON, self.selected.clone());
        }
    }
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive_disgen(ctx);
        let mut next = None;
        let mut refocus = None;
        let mut mark = None;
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
                            egui::Stroke::new(1.5_f32, palette::SELECTED),
                        );
                        ui.painter().circle_filled(c + d, 3., palette::BRASS);
                    }
                    ui.label(title("Gedcompadre", 23.).color(palette::SURFACE));
                    ui.add_space(8.);
                    ui.label(RichText::new("Släktarkiv").color(palette::SELECTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let idle = self.loading.is_none();
                        let exportable = idle && self.exportable().is_some();
                        if ui
                            .add_enabled(exportable, egui::Button::new("Exportera…"))
                            .on_hover_text("Spara som GEDCOM 7 (.gdz) med bilder och dokument")
                            .on_disabled_hover_text(
                                "Export till GEDCOM 7 finns för arkiv som öppnats från Disgen eller redan är .gdz.",
                            )
                            .clicked()
                        {
                            self.export();
                        }
                        if ui
                            .add_enabled(idle, egui::Button::new("Öppna Disgen…"))
                            .on_hover_text("Läs Disgens datamapp direkt, med radbrytningar och bilder")
                            .clicked()
                        {
                            self.choose_disgen();
                        }
                        if ui.add_enabled(idle, egui::Button::new("Öppna GEDCOM…")).clicked() {
                            self.choose_file();
                        }
                        if !idle {
                            ui.label(RichText::new("Läser Disgen…").color(palette::SELECTED));
                            ui.add(egui::Spinner::new().color(palette::SELECTED));
                        }
                    });
                });
            });
        if let Some(msg) = self.error.clone() {
            egui::TopBottomPanel::top("fel").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(palette::PLUM, msg);
                    if ui.button("Stäng").clicked() {
                        self.error = None;
                    }
                });
            });
        }
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.small(format!("Gedcompadre {}", gedcompadre::version()));
                ui.separator();
                if let Some(file) = &self.file {
                    ui.small(format!(
                        "{} personer  ·  {} familjer",
                        self.db.people.len(),
                        self.db.families.len()
                    ));
                    ui.separator();
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let name = if self.exported.is_some() {
                        format!("Disgen: {name}")
                    } else {
                        name.into_owned()
                    };
                    ui.small(name).on_hover_text(file.display().to_string());
                } else {
                    ui.small("Ingen fil öppen");
                }
                if let Some(notice) = &self.notice {
                    ui.separator();
                    let label = ui.small(notice);
                    if let Some(detail) = &self.notice_detail {
                        label.on_hover_text(detail);
                    }
                }
            });
        });
        egui::SidePanel::left("register")
            .frame(
                egui::Frame::NONE
                    .fill(palette::SURFACE)
                    .inner_margin(egui::Margin {
                        left: 14,
                        right: 4,
                        top: 14,
                        bottom: 14,
                    }),
            )
            .default_width(248.)
            // Får bli upp till halva fönstret, så att långa notiser blir läsbara.
            .width_range(210.0..=(ctx.screen_rect().width() / 2.).max(420.))
            .show(ctx, |ui| {
                if let Some(p) = self.db.people.get(&self.chosen) {
                    // Scrolling sideways when something is wider than the panel
                    // keeps the panel at the width it was dragged to.
                    let mut scroll = egui::ScrollArea::both()
                        .auto_shrink([false, true])
                        .id_salt("person");
                    // Every new person starts at the top of the card.
                    if self.card_shown != p.id {
                        self.card_shown.clone_from(&p.id);
                        scroll = scroll.scroll_offset(egui::Vec2::ZERO);
                    }
                    scroll.show(ui, |ui| {
                            ui.add_space(12.);
                            let id = p.id.trim_matches('@');
                            ui.small(format!("Personkort  ·  {id}"));
                            ui.label(title(&p.name, 25.));
                            ui.label(RichText::new(p.lifespan()).color(INK));
                            let flags: Vec<_> = p
                                .flags
                                .iter()
                                .filter_map(|id| self.db.flags.get(id).map(|f| (id, f)))
                                .filter(|(_, f)| !f.is_heading())
                                .collect();
                            if !flags.is_empty() {
                                ui.add_space(4.);
                            }
                            for (id, f) in flags {
                                ui.horizontal_wrapped(|ui| {
                                    let (dot, _) = ui.allocate_exact_size(
                                        egui::vec2(10., 10.),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(dot.center(), 4., flag_color(f));
                                    let marked = self.marked_flag.as_ref() == Some(id);
                                    let text = RichText::new(f.label()).small();
                                    let text = if marked {
                                        text.color(palette::MARK).strong()
                                    } else {
                                        text
                                    };
                                    let hint = if marked {
                                        "Sluta markera flaggan i trädet"
                                    } else {
                                        "Markera alla med flaggan i trädet"
                                    };
                                    if ui.link(text).on_hover_text(hint).clicked() {
                                        mark = Some((!marked).then(|| id.clone()));
                                    }
                                });
                            }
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
            self.chosen = id;
        }
        if let Some(flag) = mark {
            self.mark_flag(flag);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(PAPER))
            .show(ctx, |ui| {
                if self.file.is_none() {
                    egui::Frame::NONE.inner_margin(20).show(ui, |ui| {
                        if self.loading.is_some() {
                            heading(ui, "Läser Disgen…");
                            ui.label("Det tar några sekunder för en stor databas.");
                            ui.add(egui::Spinner::new());
                            return;
                        }
                        heading(ui, "Öppna ett släktarkiv");
                        ui.label("Välj en GEDCOM-fil eller en zipfil med en GEDCOM-export med Öppna GEDCOM…, eller Disgens datamapp med Öppna Disgen….");
                    });
                    return;
                }
                let mut fit = false;
                egui::Frame::NONE.inner_margin(10).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        // A fixed row height centres every control on the same
                        // line; otherwise each one makes the row a little
                        // taller and the next one sits a little lower.
                        ui.set_row_height(36.);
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
                        let previous = (self.hide_siblings, self.side_depth);
                        let counts = &self.layout.side_counts;
                        let group_label = |depth: usize| {
                            format!("{} ({})", layout::SIDE_GROUPS[depth], counts[depth])
                        };
                        let selected = if self.hide_siblings {
                            "Inga syskon".to_owned()
                        } else {
                            group_label(self.side_depth)
                        };
                        // The menu picks (hide siblings, depth) as one value.
                        let mut choice = previous;
                        button_high(ui, |ui| {
                            egui::ComboBox::from_id_salt("sidogrenar")
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut choice, (true, 0), "Inga syskon");
                                for depth in 0..layout::SIDE_GROUPS.len() {
                                    ui.selectable_value(
                                        &mut choice,
                                        (false, depth),
                                        group_label(depth),
                                    );
                                }
                            })
                        });
                        if choice != previous {
                            (self.hide_siblings, self.side_depth) = choice;
                            self.transition = None;
                            self.layout = layout::Layout::with_options(
                                &self.db,
                                &self.selected,
                                !self.hide_siblings,
                                self.side_depth,
                            );
                        }
                        self.flag_menu(ui);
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
                        let framed = self.chosen == self.selected
                            && self.transition.is_none()
                            && self.camera.is_framed();
                        if ui
                            .add_enabled(!framed, egui::Button::new("Fokusera"))
                            .on_hover_text(
                                "Gör vald person till fokusperson och centrera kortet",
                            )
                            .on_disabled_hover_text("Kortet är redan fokuserat")
                            .clicked()
                        {
                            refocus = Some(self.chosen.clone());
                        }
                        ui.add_space(6.);
                        button_high(ui, |ui| self.search_field(ui));
                    });
                });
                ui.separator();
                let ctx = ui.ctx().clone();
                self.gallery.receive_portraits(&ctx);
                // The search field and the picture viewer have their own use for the keys.
                let keys = !self.gallery.is_viewing()
                    && !ctx.memory(|m| m.has_focus(egui::Id::new("sökfält")));
                let gallery = &mut self.gallery;
                let mut portraits = |id: &str, load: bool| {
                    gallery
                        .has_portrait(id)
                        .then(|| gallery.portrait(&ctx, id, load))
                };
                match tree::show(
                    ui,
                    &self.db,
                    &self.db.people[&self.selected],
                    &self.chosen,
                    &self.layout,
                    &self.marked,
                    fit,
                    &mut self.camera,
                    &mut self.transition,
                    &mut portraits,
                    keys,
                ) {
                    Some(tree::Pick::Choose(id)) => self.chosen = id,
                    Some(tree::Pick::Focus(id)) => refocus = Some(id),
                    None => {}
                }
            });
        if let Some(id) = refocus {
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
        app.change_person("@P2@".into(), false);
        assert_eq!(app.back, ["@P1@"]);
        assert_eq!(app.selected, "@P2@");
    }

    #[test]
    fn choosing_keeps_focus_and_search_steps_through_hits() {
        let db = archive::parse("0 HEAD\n1 _HOME @A@\n0 @A@ INDI\n1 NAME Anna /And/\n1 FAMS @F@\n0 @B@ INDI\n1 NAME Bo /And/\n1 FAMC @F@\n0 @C@ INDI\n1 NAME Cia /Berg/\n0 @F@ FAM\n1 WIFE @A@\n1 CHIL @B@\n0 TRLR").unwrap();
        let mut app = Explorer {
            layout: layout::Layout::build(&db, "@A@"),
            selected: "@A@".into(),
            chosen: "@A@".into(),
            db,
            ..Default::default()
        };
        app.chosen = "@B@".into();
        assert_eq!(app.selected, "@A@");
        app.change_person(app.chosen.clone(), true);
        assert_eq!((app.selected.as_str(), app.chosen.as_str()), ("@B@", "@B@"));
        // Focusing the same card again recentres it without new history.
        app.transition = None;
        app.camera.zoom(2., egui::vec2(300., 0.));
        app.change_person("@B@".into(), true);
        assert_eq!(app.back, ["@A@"]);
        assert!(app.transition.is_some());
        app.query = "and".into();
        app.run_search();
        assert_eq!(app.hits.len(), 2);
        let first = app.selected.clone();
        app.step_hit(true);
        assert_ne!(app.selected, first);
        assert_eq!(app.chosen, app.selected);
        app.step_hit(true);
        assert_eq!(app.selected, first);
        app.step_hit(false);
        assert_eq!(app.hit, 1);
        // An exact ID is the first hit even when other names sort before it.
        app.query = "b".into();
        app.find_hits();
        assert_eq!(app.hits[0], "@B@");
        app.query = "@b@".into();
        app.find_hits();
        assert_eq!(app.hits[0], "@B@");
        app.query = "and".into();
        // Reopening the list searches again without moving the tree.
        let shown = app.selected.clone();
        app.hits.clear();
        app.find_hits();
        assert_eq!((app.hits.len(), &app.selected), (2, &shown));
        // A hit ends up framed like after Fokusera.
        let mut end = app.camera;
        if let Some(motion) = &app.transition {
            end = motion.target();
        }
        assert!(end.is_framed());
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
        app.change_person("@B@".into(), false);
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
    fn picking_a_flag_marks_everyone_who_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.ged");
        std::fs::write(
            &path,
            "0 HEAD\n1 _HOME @A@\n0 @A@ INDI\n1 _FLAG @FLAG1@\n0 @B@ INDI\n\
             0 @C@ INDI\n1 _FLAG @FLAG1@\n0 @FLAG1@ _FLAGDEF\n1 NAME Y Soldat\n",
        )
        .unwrap();
        let mut app = Explorer::new(Some(path), None);
        app.mark_flag(Some("@FLAG1@".into()));
        let mut marked: Vec<_> = app.marked.iter().map(String::as_str).collect();
        marked.sort();
        assert_eq!(marked, ["@A@", "@C@"]);
        app.mark_flag(None);
        assert!(app.marked.is_empty());
    }

    #[test]
    fn a_flag_goes_to_the_person_it_names_and_then_steps_through_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.ged");
        // I2 and I3 are I1's parents, I4 a cousin the flag names by number.
        std::fs::write(
            &path,
            "0 HEAD\n1 _HOME @I1@\n0 @I1@ INDI\n1 FAMC @F1@\n\
             0 @I2@ INDI\n1 BIRT\n2 DATE 1900\n1 FAMS @F1@\n1 _FLAG @FLAG1@\n\
             0 @I3@ INDI\n1 BIRT\n2 DATE 1880\n1 FAMC @F2@\n1 _FLAG @FLAG1@\n\
             0 @I4@ INDI\n1 BIRT\n2 DATE 1950\n1 _FLAG @FLAG1@\n1 _FLAG @FLAG2@\n\
             0 @I5@ INDI\n1 FAMS @F2@\n1 BIRT\n2 DATE 1850\n1 _FLAG @FLAG1@\n\
             0 @F1@ FAM\n1 HUSB @I2@\n1 CHIL @I1@\n0 @F2@ FAM\n1 HUSB @I5@\n1 CHIL @I3@\n\
             0 @FLAG1@ _FLAGDEF\n1 NAME X [JF] 4 Kusin\n0 @FLAG2@ _FLAGDEF\n1 NAME Y Soldat\n",
        )
        .unwrap();
        let mut app = Explorer::new(Some(path), None);
        app.mark_flag(Some("@FLAG1@".into()));
        // The named cousin, then the start of the branch, then the youngest.
        assert_eq!(app.flag_order, ["@I4@", "@I2@", "@I3@", "@I5@"]);
        app.step_flag(None);
        assert_eq!(app.selected, "@I4@");
        app.step_flag(Some(true));
        app.step_flag(Some(true));
        assert_eq!(app.selected, "@I3@");
        // Stepping leaves one step back to where it began.
        assert_eq!(app.back, ["@I1@"]);
        app.step_flag(Some(false));
        assert_eq!(app.selected, "@I2@");
        app.mark_flag(Some("@FLAG2@".into()));
        assert_eq!(app.flag_order, ["@I4@"]);
    }

    #[test]
    fn typing_a_search_leaves_one_step_back_to_where_it_began() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.ged");
        std::fs::write(
            &path,
            "0 HEAD\n1 _HOME @I1@\n0 @I1@ INDI\n1 NAME Start\n\
             0 @I6@ INDI\n1 NAME Sex\n0 @I60@ INDI\n1 NAME Sextio\n\
             0 @I607@ INDI\n1 NAME Sexhundra\n",
        )
        .unwrap();
        let mut app = Explorer::new(Some(path), None);
        for query in ["I6", "I60", "I607"] {
            app.query = query.into();
            app.run_search();
            assert_eq!(app.selected, format!("@{query}@"));
        }
        assert_eq!(app.back, ["@I1@"]);
        // A new search after the list was put away is a step of its own.
        app.search_shown = None;
        app.query = "I60".into();
        app.run_search();
        assert_eq!(app.back, ["@I1@", "@I607@"]);
    }

    #[test]
    fn keeps_the_focus_person_when_switching_to_a_similar_file() {
        let dir = tempfile::tempdir().unwrap();
        let ged = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let tree = "0 HEAD\n1 _HOME @A@\n0 @A@ INDI\n1 NAME Anna\n0 @B@ INDI\n1 NAME Bo\n";
        let newer = ged("ny.ged", &format!("{tree}0 @C@ INDI\n1 NAME Cia\n"));
        let unrelated = ged("annan.ged", "0 HEAD\n1 _HOME @A@\n0 @A@ INDI\n1 NAME Ada\n0 @B@ INDI\n1 NAME Ture\n");
        let mut app = Explorer::new(Some(ged("gammal.ged", tree)), None);
        app.change_person("@B@".into(), false);
        assert!(app.open(newer, Some(("@B@", "Bo"))));
        assert_eq!(app.selected, "@B@");
        // Another tree that reuses the id for someone else starts at its home person.
        assert!(app.open(unrelated, Some(("@B@", "Bo"))));
        assert_eq!(app.selected, "@A@");
    }

    #[test]
    fn discovers_and_reopens_a_family_archive() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("export");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("familj.ged");
        std::fs::write(
            &file,
            "0 HEAD
1 _HOME @P@
0 @P@ INDI
1 NAME Alva /Exempel/
0 @C@ INDI
1 NAME Bo /Exempel/
0 @X@ INDI
1 NAME Kim /Annan/
0 @F@ FAM
1 WIFE @P@
1 CHIL @C@
0 TRLR",
        )
        .unwrap();

        let mut app = Explorer::default();
        app.open_folder(dir.path());
        assert_eq!(app.file.as_ref(), Some(&file));
        let mut reopened = Explorer::new(app.file.clone(), None);
        assert_eq!(reopened.file, app.file);
        assert_eq!(reopened.selected, "@P@");
        assert_eq!(reopened.db.people.len(), 3);
        assert_eq!(reopened.layout.positions.len(), 2);
        assert_ne!(
            reopened.layout.positions["@P@"],
            reopened.layout.positions["@C@"]
        );
        assert_eq!(reopened.db.search("Bo Exempel"), ["@C@"]);
        reopened.change_person("@C@".into(), false);
        assert_eq!(reopened.selected, "@C@");
        assert_eq!(reopened.back, ["@P@"]);
    }
}
