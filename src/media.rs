use eframe::egui;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

/// Side of the square portrait thumbnails, in pixels.
const THUMB: u32 = 128;
/// How many full pictures to keep for quick browsing.
const RECENT: usize = 16;

pub struct Item {
    path: PathBuf,
    caption: String,
    /// The file name in the export, used when saving a copy.
    name: String,
}
struct LoadingImage {
    path: PathBuf,
    result: std::sync::mpsc::Receiver<Result<egui::TextureHandle, String>>,
}
enum Thumb {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}
struct ThumbWorkers {
    jobs: mpsc::Sender<(String, PathBuf)>,
    done: mpsc::Receiver<(String, Option<egui::ColorImage>)>,
}
/// Zoom relative to fitting the whole picture, and pan in screen points.
#[derive(Clone, Copy)]
struct ImageView {
    zoom: f32,
    pan: egui::Vec2,
}
impl Default for ImageView {
    fn default() -> Self {
        Self {
            zoom: 1.,
            pan: egui::Vec2::ZERO,
        }
    }
}
#[derive(Default)]
pub struct Gallery {
    by_person: HashMap<String, Vec<Item>>,
    /// Documents such as PDF and Word files, opened in the computer's own program.
    documents: HashMap<String, Vec<Item>>,
    /// Copies of documents under their own names, made when they are opened.
    opened: Option<tempfile::TempDir>,
    document_note: Option<String>,
    /// Sound files, played in the app with a small player.
    sounds: HashMap<String, Vec<Item>>,
    player: Option<Player>,
    sound_lengths: HashMap<PathBuf, Option<std::time::Duration>>,
    sound_note: Option<String>,
    portraits: HashMap<String, PathBuf>,
    thumbs: HashMap<String, Thumb>,
    workers: Option<ThumbWorkers>,
    temporary_files: Option<tempfile::TempDir>,
    selected: String,
    index: usize,
    preview: Option<Result<egui::TextureHandle, String>>,
    /// Recently shown pictures, oldest first, so going back is instant.
    recent: Vec<(PathBuf, egui::TextureHandle)>,
    enlarged: bool,
    view: ImageView,
    export_note: Option<String>,
    loading: Option<LoadingImage>,
    /// Pixel sizes read from the file headers, to reserve space while loading.
    sizes: HashMap<PathBuf, Option<egui::Vec2>>,
}
impl Gallery {
    pub fn add_gedcom(
        &mut self,
        db: &crate::archive::Archive,
        mut resolve: impl FnMut(&Path) -> Option<PathBuf>,
    ) {
        for person in db.people.values() {
            let family_media = person
                .households
                .iter()
                .filter_map(|id| db.families.get(id))
                .flat_map(|f| &f.media);
            // Only the person's own pictures are portraits, a marked main picture first.
            let own = person.media.iter().filter(|r| r.primary);
            for reference in own.chain(person.media.iter().filter(|r| !r.primary)) {
                if self.portraits.contains_key(&person.id) {
                    break;
                }
                let name = reference.file.replace('\\', "/");
                let relative = Path::new(&name);
                let safe = relative.components().all(|c| {
                    matches!(
                        c,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )
                });
                if safe
                    && matches!(extension(relative).as_str(), "jpg" | "jpeg" | "png")
                    && let Some(path) = resolve(relative)
                {
                    self.portraits.insert(person.id.clone(), path);
                }
            }
            for reference in person.media.iter().chain(family_media) {
                let name = reference.file.replace('\\', "/");
                let relative = Path::new(&name);
                if !relative.components().all(|c| {
                    matches!(
                        c,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )
                }) {
                    continue;
                }
                let ext = extension(relative);
                let shelf = if matches!(ext.as_str(), "jpg" | "jpeg" | "png") {
                    &mut self.by_person
                } else if ext == "wav" {
                    &mut self.sounds
                } else if DOCUMENTS.contains(&ext.as_str()) {
                    &mut self.documents
                } else {
                    continue;
                };
                if let Some(path) = resolve(relative) {
                    let items = shelf.entry(person.id.clone()).or_default();
                    if !items.iter().any(|i| {
                        i.path == path
                            && (reference.title.is_empty() || i.caption == reference.title)
                    }) {
                        let caption = if reference.title.is_empty() {
                            relative
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        } else {
                            reference.title.clone()
                        };
                        let name = relative
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        items.push(Item {
                            path,
                            caption,
                            name,
                        });
                    }
                }
            }
        }
    }

    pub fn from_zip(path: &Path) -> Result<(crate::archive::Archive, Self), String> {
        use std::{fs::File, io::Read};
        let fail = |e: std::io::Error| format!("Zipfilen kunde inte läsas. {e}");
        let (mut zip, name, db) = crate::archive::open_zip(path)?;
        let root = Path::new(&name).parent().unwrap_or(Path::new(""));
        let dir = tempfile::tempdir().map_err(fail)?;
        let mut files = HashMap::new();
        let key_for = |relative: &Path| {
            root.join(relative)
                .components()
                .collect::<PathBuf>()
                .to_string_lossy()
                .replace('\\', "/")
                .to_lowercase()
        };
        let wanted: std::collections::HashSet<_> = db
            .people
            .values()
            .flat_map(|p| &p.media)
            .chain(db.families.values().flat_map(|f| &f.media))
            .map(|r| key_for(Path::new(&r.file.replace('\\', "/"))))
            .collect();
        let mut remaining = 2_u64 << 30;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let key = entry.name().to_lowercase();
            let ext = extension(Path::new(&key));
            if !wanted.contains(&key)
                || !(matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "wav")
                    || DOCUMENTS.contains(&ext.as_str()))
            {
                continue;
            }
            // Only our own numeric filenames are ever written to disk.
            let dest = dir.path().join(format!("{i}.{ext}"));
            let limit = remaining.min(256 << 20);
            if entry.size() > limit {
                return Err("Mediefilerna i zipfilen är för stora.".into());
            }
            let size = std::io::copy(
                &mut (&mut entry).take(limit + 1),
                &mut File::create(&dest).map_err(fail)?,
            )
            .map_err(fail)?;
            if size > limit {
                return Err("Mediefilerna i zipfilen är för stora.".into());
            }
            remaining -= size;
            files.insert(key, dest);
        }
        let mut gallery = Self::default();
        gallery.add_gedcom(&db, |relative| files.get(&key_for(relative)).cloned());
        gallery.temporary_files = Some(dir);
        Ok((db, gallery))
    }

    /// Whether the picture viewer window is open.
    pub fn is_viewing(&self) -> bool {
        self.enlarged
    }
    pub fn has_portrait(&self, id: &str) -> bool {
        self.portraits.contains_key(id)
    }

    /// The person's portrait thumbnail. With `load` it is read in the background
    /// on first request. Returns `None` until it is ready or if it cannot be read.
    pub fn portrait(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        load: bool,
    ) -> Option<egui::TextureId> {
        let path = self.portraits.get(id)?;
        if let Some(thumb) = self.thumbs.get(id) {
            return match thumb {
                Thumb::Ready(texture) => Some(texture.id()),
                _ => None,
            };
        }
        if !load {
            return None;
        }
        let workers = self.workers.get_or_insert_with(|| spawn_workers(ctx));
        if workers.jobs.send((id.to_owned(), path.clone())).is_ok() {
            self.thumbs.insert(id.to_owned(), Thumb::Loading);
        }
        None
    }

    /// Turn finished thumbnails into textures. Call once per frame.
    pub fn receive_portraits(&mut self, ctx: &egui::Context) {
        let Some(workers) = &self.workers else {
            return;
        };
        while let Ok((id, image)) = workers.done.try_recv() {
            let thumb = match image {
                Some(image) => Thumb::Ready(ctx.load_texture(
                    format!("porträtt {id}"),
                    image,
                    egui::TextureOptions::LINEAR,
                )),
                None => Thumb::Failed,
            };
            self.thumbs.insert(id, thumb);
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, id: &str) {
        if self.selected != id {
            self.selected = id.to_owned();
            self.index = 0;
            self.preview = None;
            self.enlarged = false;
            self.document_note = None;
            self.sound_note = None;
            self.player = None;
        }
        self.show_pictures(ui, id);
        self.show_sounds(ui, id);
        self.show_documents(ui, id);
    }

    /// One small player per sound: play and pause, stop, ten seconds back
    /// and a slider to move in the recording.
    fn show_sounds(&mut self, ui: &mut egui::Ui, id: &str) {
        use std::time::Duration;
        let Some(items) = self.sounds.get(id) else {
            return;
        };
        ui.add_space(8.);
        ui.label(crate::title("Ljud", 18.));
        let mut action = None;
        let mut playing_any = false;
        for (i, item) in items.iter().enumerate() {
            let active = self.player.as_ref().filter(|p| p.path == item.path);
            let finished = active.is_some_and(|p| p.sink.empty());
            let playing = active.is_some_and(|p| !p.sink.is_paused()) && !finished;
            playing_any |= playing;
            let position = match active {
                Some(p) if !finished => p.sink.get_pos(),
                _ => Duration::ZERO,
            };
            let length = *self
                .sound_lengths
                .entry(item.path.clone())
                .or_insert_with(|| sound_length(&item.path));
            ui.push_id(("ljud", i), |ui| {
                ui.horizontal(|ui| {
                    let (icon, label) = if playing {
                        (Sound::Pause, "Pausa")
                    } else {
                        (Sound::Play, "Spela")
                    };
                    if sound_button(ui, true, icon, label) {
                        action = Some((i, if playing { Sound::Pause } else { Sound::Play }, 0.));
                    }
                    if sound_button(ui, active.is_some(), Sound::Stop, "Stoppa") {
                        action = Some((i, Sound::Stop, 0.));
                    }
                    if ui
                        .add_enabled(active.is_some(), egui::Button::new("−10 s").small())
                        .on_hover_text("Tio sekunder bakåt")
                        .clicked()
                    {
                        let back = position.as_secs_f32() - 10.;
                        action = Some((i, Sound::Seek, back.max(0.)));
                    }
                    let total = length.map_or(0., |l| l.as_secs_f32());
                    let mut at = position.as_secs_f32().min(total);
                    let time =
                        format!("{} / {}", clock(position), length.map_or("–".into(), clock));
                    ui.spacing_mut().slider_width = (ui.available_width() - 90.).max(40.);
                    let slider = ui.add_enabled(
                        total > 0.,
                        egui::Slider::new(&mut at, 0.0..=total.max(0.01)).show_value(false),
                    );
                    if slider.changed() {
                        action = Some((i, Sound::Seek, at));
                    }
                    ui.small(time);
                });
                if item.caption != item.name {
                    ui.small(&item.caption);
                }
                ui.small(&item.name);
            });
        }
        if playing_any {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let Some((i, what, seconds)) = action else {
            if let Some(note) = &self.sound_note {
                ui.small(note);
            }
            return;
        };
        let path = items[i].path.clone();
        let same = self
            .player
            .as_ref()
            .is_some_and(|p| p.path == path && !p.sink.empty());
        let result = match what {
            Sound::Pause => {
                if let Some(p) = &self.player {
                    p.sink.pause();
                }
                Ok(())
            }
            Sound::Stop => {
                self.player = None;
                Ok(())
            }
            Sound::Play if same => {
                if let Some(p) = &self.player {
                    p.sink.play();
                }
                Ok(())
            }
            Sound::Play => Player::start(&path).map(|p| self.player = Some(p)),
            Sound::Seek => {
                let start = if same {
                    Ok(())
                } else {
                    Player::start(&path).map(|p| {
                        p.sink.pause();
                        self.player = Some(p);
                    })
                };
                start.and_then(|()| {
                    let p = self.player.as_ref().unwrap();
                    p.sink
                        .try_seek(Duration::from_secs_f32(seconds))
                        .map_err(|e| format!("Det gick inte att spola. {e}"))
                })
            }
        };
        self.sound_note = result.err();
        if let Some(note) = &self.sound_note {
            ui.small(note);
        }
        ui.ctx().request_repaint();
    }

    /// The person's documents as links that open in the computer's own program.
    fn show_documents(&mut self, ui: &mut egui::Ui, id: &str) {
        let Some(items) = self.documents.get(id) else {
            return;
        };
        ui.add_space(8.);
        ui.label(crate::title("Dokument", 18.));
        let mut open = None;
        let mut save = None;
        for (i, item) in items.iter().enumerate() {
            ui.push_id(("dokument", i), |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .link(&item.caption)
                        .on_hover_text(format!("Öppna {}", item.name))
                        .clicked()
                    {
                        open = Some(i);
                    }
                    if ui.small_button("Spara…").clicked() {
                        save = Some(i);
                    }
                });
                if item.caption != item.name {
                    ui.small(&item.name);
                }
            });
        }
        if let Some(i) = open {
            let (path, name) = (items[i].path.clone(), items[i].name.clone());
            let result = self
                .readable_copy(&path, &name)
                .and_then(|p| open_document(&p));
            self.document_note = result
                .err()
                .map(|e| format!("{name} kunde inte öppnas. {e}"));
        }
        if let Some(i) = save {
            let item = &self.documents[id][i];
            let ext = extension(&item.path);
            if let Some(dest) = rfd::FileDialog::new()
                .set_title("Spara dokument")
                .set_file_name(&item.name)
                .add_filter("Dokument", &[ext.as_str()])
                .save_file()
            {
                self.document_note = Some(match std::fs::copy(&item.path, &dest) {
                    Ok(_) => format!(
                        "Sparad som {}",
                        dest.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    Err(e) => format!("Dokumentet kunde inte sparas. {e}"),
                });
            }
        }
        if let Some(note) = &self.document_note {
            ui.small(note);
        }
    }

    /// Files from a zip archive are unpacked under numbered names. Programs
    /// show the file name as the title, so open a copy with the real name.
    fn readable_copy(&mut self, path: &Path, name: &str) -> std::io::Result<PathBuf> {
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy() == name)
        {
            return Ok(path.to_owned());
        }
        if self.opened.is_none() {
            self.opened = Some(tempfile::tempdir()?);
        }
        let root = self.opened.as_ref().unwrap().path();
        let name: String = name
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':') {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let dir = root.join(
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref(),
        );
        std::fs::create_dir_all(&dir)?;
        let copy = dir.join(name);
        if !copy.exists() {
            std::fs::copy(path, &copy)?;
        }
        Ok(copy)
    }

    fn show_pictures(&mut self, ui: &mut egui::Ui, id: &str) {
        let mut export = false;
        let mut copy = false;
        let Some(items) = self.by_person.get(id) else {
            return;
        };
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.label(crate::title("Bilder", 18.));
            if items.len() > 1 {
                if ui.small_button("‹").on_hover_text("Föregående").clicked() {
                    self.index = (self.index + items.len() - 1) % items.len();
                    self.preview = None;
                    self.view = ImageView::default();
                    self.export_note = None;
                }
                ui.small(format!("{}/{}", self.index + 1, items.len()));
                if ui.small_button("›").on_hover_text("Nästa").clicked() {
                    self.index = (self.index + 1) % items.len();
                    self.preview = None;
                    self.view = ImageView::default();
                    self.export_note = None;
                }
            }
        });
        let item = &items[self.index];
        {
            if self.preview.is_none()
                && let Some(i) = self.recent.iter().position(|(p, _)| *p == item.path)
            {
                let entry = self.recent.remove(i);
                self.preview = Some(Ok(entry.1.clone()));
                self.recent.push(entry);
            }
            if self.preview.is_none() {
                if let Some(job) = &self.loading {
                    use std::sync::mpsc::TryRecvError;
                    let result = match job.result.try_recv() {
                        Ok(result) => Some(result),
                        Err(TryRecvError::Empty) => None,
                        Err(TryRecvError::Disconnected) => {
                            Some(Err("Bilden kunde inte läsas.".into()))
                        }
                    };
                    if let Some(result) = result {
                        // Keep a picture that finished after the user moved on.
                        if let Ok(texture) = &result {
                            if self.recent.len() >= RECENT {
                                drop(self.recent.remove(0));
                            }
                            self.recent.push((job.path.clone(), texture.clone()));
                        }
                        if job.path == item.path {
                            self.preview = Some(result);
                        }
                        self.loading = None;
                    }
                }
                if self.preview.is_none() && self.loading.is_none() {
                    let (send, result) = std::sync::mpsc::channel();
                    let ctx = ui.ctx().clone();
                    let path = item.path.clone();
                    self.loading = Some(LoadingImage {
                        path: path.clone(),
                        result,
                    });
                    std::thread::spawn(move || {
                        let _ = send.send(load_texture(&ctx, &path));
                        ctx.request_repaint();
                    });
                }
            }
            let max_size = egui::vec2(ui.available_width(), 205.);
            if self.preview.is_none() {
                // Reserve the space the picture will take so the panel does not jump.
                let original = self
                    .sizes
                    .entry(item.path.clone())
                    .or_insert_with(|| {
                        image::image_dimensions(&item.path)
                            .ok()
                            .map(|(w, h)| egui::vec2(w as f32, h as f32))
                    })
                    .unwrap_or(egui::vec2(4., 3.));
                let size = egui::Image::new(egui::load::SizedTexture::new(
                    egui::TextureId::default(),
                    original,
                ))
                .max_size(max_size)
                .calc_size(ui.available_size(), Some(original));
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 4., egui::Color32::from_black_alpha(10));
                // Paint rather than add the spinner so the layout continues below the box.
                egui::Spinner::new().paint_at(
                    ui,
                    egui::Rect::from_center_size(rect.center(), egui::vec2(24., 24.)),
                );
                ui.ctx().request_repaint();
            }
            if let Some(Ok(texture)) = &self.preview {
                let image = egui::Image::new(texture)
                    .max_size(max_size)
                    .sense(egui::Sense::click());
                if ui.add(image).on_hover_text("Visa större bild").clicked() {
                    self.enlarged = true;
                    self.view = ImageView::default();
                    self.export_note = None;
                }
                if self.enlarged
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    self.enlarged = false;
                }
                if self.enlarged {
                    let picture = texture.size_vec2();
                    let fit = (ui.ctx().screen_rect().size() * 0.8 / picture)
                        .min_elem()
                        .min(1.);
                    let title = if item.caption.is_empty() {
                        "Bildvisning"
                    } else {
                        item.caption.as_str()
                    };
                    let mut close = false;
                    egui::Window::new(title)
                        .id(egui::Id::new("bildvisning"))
                        .open(&mut self.enlarged)
                        .collapsible(false)
                        .resizable(true)
                        .default_size(picture * fit + egui::vec2(0., 36.))
                        .min_size(egui::vec2(260., 200.))
                        .show(ui.ctx(), |ui| {
                            ui.horizontal_wrapped(|ui| {
                                close = ui
                                    .button("Stäng")
                                    .on_hover_text("Stäng bilden (Esc)")
                                    .clicked();
                                export = ui.button("Exportera…").clicked();
                                copy = ui
                                    .button("Kopiera")
                                    .on_hover_text("Kopiera bilden till urklipp")
                                    .clicked();
                                if ui
                                    .button("Anpassa")
                                    .on_hover_text("Visa hela bilden")
                                    .clicked()
                                {
                                    self.view = ImageView::default();
                                }
                                if let Some(note) = &self.export_note {
                                    ui.small(note);
                                }
                            });
                            view_image(ui, texture, &mut self.view);
                        });
                    if close {
                        self.enlarged = false;
                    }
                }
            }
        }
        if copy {
            self.export_note = Some(match read_full_image(&item.path) {
                Some(image) => {
                    ui.ctx().copy_image(image);
                    "Kopierad".into()
                }
                None => "Bilden kunde inte kopieras.".into(),
            });
        }
        if export {
            let ext = extension(&item.path);
            if let Some(dest) = rfd::FileDialog::new()
                .set_title("Exportera bild")
                .set_file_name(&item.name)
                .add_filter("Bild", &[ext.as_str()])
                .save_file()
            {
                self.export_note = Some(match std::fs::copy(&item.path, &dest) {
                    Ok(_) => format!(
                        "Sparad som {}",
                        dest.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    Err(e) => format!("Bilden kunde inte sparas. {e}"),
                });
            }
        }
        if let Some(Err(message)) = &self.preview {
            ui.label(message);
        }
        ui.small(if item.caption.is_empty() {
            item.path.file_name().unwrap_or_default().to_string_lossy()
        } else {
            item.caption.as_str().into()
        });
    }
}
/// Document types that may be opened in the computer's own program. Programs
/// and scripts are left out on purpose, since the archive could come from anyone.
const DOCUMENTS: &[&str] = &[
    "pdf", "doc", "docx", "odt", "rtf", "txt", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "gif",
    "bmp", "tif", "tiff", "webp", "heic", "mp3", "m4a", "mp4", "mov",
];
fn open_document(path: &Path) -> std::io::Result<()> {
    let ext = extension(path);
    if !DOCUMENTS.contains(&ext.as_str()) {
        return Err(std::io::Error::other("Filtypen öppnas inte."));
    }
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("/usr/bin/open")
    } else if cfg!(windows) {
        std::process::Command::new("explorer.exe")
    } else {
        std::process::Command::new("xdg-open")
    };
    command.arg(path).spawn().map(|_| ())
}
fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
/// Show the picture filling the available space. Drag to pan, scroll or pinch
/// to zoom around the pointer and double-click to see the whole picture again.
fn view_image(ui: &mut egui::Ui, texture: &egui::TextureHandle, view: &mut ImageView) {
    let (area, response) =
        ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
    let picture = texture.size_vec2();
    let fit = (area.size() / picture).min_elem();
    if response.double_clicked() {
        *view = ImageView::default();
    }
    if response.dragged() {
        view.pan += response.drag_delta();
    }
    if response.hovered()
        && let Some(mouse) = response.hover_pos()
    {
        let factor = ui.input(|i| {
            let pinch = i.zoom_delta();
            if pinch != 1. {
                pinch
            } else {
                (i.smooth_scroll_delta.y * 0.006).exp()
            }
        });
        if factor != 1. {
            let zoom = (view.zoom * factor).clamp(0.2, 40.);
            let anchor = mouse - area.center();
            view.pan = anchor + (view.pan - anchor) * (zoom / view.zoom);
            view.zoom = zoom;
        }
    }
    let rect = egui::Rect::from_center_size(area.center() + view.pan, picture * fit * view.zoom);
    ui.painter_at(area).image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        egui::Color32::WHITE,
    );
    let cursor = if response.dragged() {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::Grab
    };
    response.on_hover_cursor(cursor);
}
fn spawn_workers(ctx: &egui::Context) -> ThumbWorkers {
    let (jobs, queue) = mpsc::channel::<(String, PathBuf)>();
    let (send, done) = mpsc::channel();
    let queue = Arc::new(Mutex::new(queue));
    for _ in 0..3 {
        let queue = Arc::clone(&queue);
        let send = send.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            loop {
                let job = queue.lock().map(|q| q.recv());
                let Ok(Ok((id, path))) = job else {
                    break;
                };
                if send.send((id, load_thumbnail(&path))).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
    }
    ThumbWorkers { jobs, done }
}
fn read_full_image(path: &Path) -> Option<egui::ColorImage> {
    let img = image::ImageReader::open(path)
        .ok()?
        .decode()
        .ok()?
        .to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}
// Crop to a square, slightly above the middle where faces usually are.
fn load_thumbnail(path: &Path) -> Option<egui::ColorImage> {
    let img = image::ImageReader::open(path).ok()?.decode().ok()?;
    let side = img.width().min(img.height());
    let x = (img.width() - side) / 2;
    let y = (img.height() - side) / 4;
    let img = img
        .crop_imm(x, y, side, side)
        .thumbnail(THUMB, THUMB)
        .to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}
fn load_texture(ctx: &egui::Context, path: &Path) -> Result<egui::TextureHandle, String> {
    // Large enough to stay sharp when zoomed in the picture viewer.
    let side = ctx.input(|i| i.max_texture_side).min(4096) as u32;
    let mut img = image::ImageReader::open(path)
        .map_err(|_| "Bilden kunde inte öppnas.")?
        .decode()
        .map_err(|_| "Bilden kunde inte läsas.")?;
    // Only shrink: thumbnail() also enlarges, which is slow and gains nothing.
    if img.width() > side || img.height() > side {
        img = img.thumbnail(side, side);
    }
    let img = img.to_rgba8();
    let data = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    // Mipmaps keep the large texture smooth when shown small in the side panel.
    let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    Ok(ctx.load_texture("personbild", data, options))
}
/// A sound playing in the app.
struct Player {
    path: PathBuf,
    sink: rodio::Sink,
    // The sink plays only as long as its output stream lives.
    _stream: rodio::OutputStream,
}
impl Player {
    fn start(path: &Path) -> Result<Self, String> {
        let (stream, handle) = rodio::OutputStream::try_default()
            .map_err(|e| format!("Datorn har ingen ljudutgång. {e}"))?;
        let sink = rodio::Sink::try_new(&handle).map_err(|e| e.to_string())?;
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let source = rodio::Decoder::new(std::io::BufReader::new(file))
            .map_err(|e| format!("Ljudfilen kunde inte läsas. {e}"))?;
        sink.append(source);
        Ok(Self {
            path: path.to_owned(),
            sink,
            _stream: stream,
        })
    }
}
fn sound_length(path: &Path) -> Option<std::time::Duration> {
    use rodio::Source;
    let file = std::fs::File::open(path).ok()?;
    rodio::Decoder::new(std::io::BufReader::new(file))
        .ok()?
        .total_duration()
}
/// `75 s` → `1:15`.
fn clock(time: std::time::Duration) -> String {
    let s = time.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}
#[derive(Clone, Copy, PartialEq)]
enum Sound {
    Play,
    Pause,
    Stop,
    Seek,
}
fn sound_button(ui: &mut egui::Ui, enabled: bool, icon: Sound, label: &str) -> bool {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("").min_size(egui::vec2(28., 24.)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let color = if enabled {
        crate::INK
    } else {
        crate::palette::MUTED
    };
    let c = response.rect.center();
    let p = ui.painter();
    match icon {
        Sound::Play => {
            let points = vec![
                c + egui::vec2(-4., -6.),
                c + egui::vec2(6., 0.),
                c + egui::vec2(-4., 6.),
            ];
            p.add(egui::Shape::convex_polygon(
                points,
                color,
                egui::Stroke::NONE,
            ));
        }
        Sound::Pause => {
            for dx in [-3.5, 3.5] {
                let bar =
                    egui::Rect::from_center_size(c + egui::vec2(dx, 0.), egui::vec2(3.5, 12.));
                p.rect_filled(bar, 1., color);
            }
        }
        _ => {
            p.rect_filled(
                egui::Rect::from_center_size(c, egui::vec2(10., 10.)),
                1.5,
                color,
            );
        }
    }
    response.on_hover_text(label).clicked()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn documents_are_listed_apart_and_open_under_their_own_name() {
        let db = crate::archive::parse("0 @A@ INDI\n1 OBJE\n2 FILE bild.jpg\n1 OBJE\n2 FILE Artikel om Sara.docx\n2 TITL Artikeln\n1 OBJE\n2 FILE skript.bat").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let numbered = dir.path().join("7.docx");
        std::fs::write(&numbered, "text").unwrap();
        let mut gallery = Gallery::default();
        gallery.add_gedcom(&db, |relative| {
            Some(if relative.ends_with("Artikel om Sara.docx") {
                numbered.clone()
            } else {
                dir.path().join(relative)
            })
        });
        assert_eq!(gallery.by_person["@A@"].len(), 1);
        // Programs and scripts are never offered.
        let docs = &gallery.documents["@A@"];
        assert_eq!(docs.len(), 1);
        assert_eq!(
            (docs[0].caption.as_str(), docs[0].name.as_str()),
            ("Artikeln", "Artikel om Sara.docx")
        );
        let (path, name) = (docs[0].path.clone(), docs[0].name.clone());
        let copy = gallery.readable_copy(&path, &name).unwrap();
        assert_eq!(copy.file_name().unwrap(), "Artikel om Sara.docx");
        assert_eq!(std::fs::read_to_string(copy).unwrap(), "text");
        assert!(open_document(&dir.path().join("skript.bat")).is_err());
    }
    #[test]
    fn portraits_prefer_marked_own_pictures_and_are_square() {
        let db = crate::archive::parse("0 @A@ INDI\n1 OBJE\n2 FILE ljud.wav\n1 OBJE\n2 FILE forsta.jpg\n1 OBJE\n2 FILE bast.png\n2 _PRIM Y\n1 FAMS @F@\n0 @B@ INDI\n1 FAMS @F@\n0 @C@ INDI\n1 OBJE\n2 FILE ../utanfor.jpg\n0 @F@ FAM\n1 HUSB @A@\n1 WIFE @B@\n1 OBJE\n2 FILE brollop.jpg").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let wide = dir.path().join("bast.png");
        image::RgbImage::new(300, 200).save(&wide).unwrap();
        let mut gallery = Gallery::default();
        gallery.add_gedcom(&db, |relative| Some(dir.path().join(relative)));
        assert_eq!(gallery.portraits["@A@"], wide);
        // Family pictures and paths outside the archive are never portraits.
        assert!(!gallery.has_portrait("@B@"));
        assert!(!gallery.has_portrait("@C@"));
        let thumb = load_thumbnail(&wide).unwrap();
        assert_eq!(thumb.size, [THUMB as usize, THUMB as usize]);
    }

    #[test]
    fn opens_zipped_family_events_sources_and_media() {
        use std::{fs::File, io::Write};
        use zip::{ZipWriter, write::SimpleFileOptions};

        let ged = b"0 HEAD
0 @A@ INDI
1 OBJE
2 FILE media/portrait.jpg
2 TITL Testportratt
0 @B@ INDI
0 @F@ FAM
1 HUSB @A@
1 WIFE @B@
1 MARR
2 SOUR @S@
1 OBJE
2 FILE media/sound.wav
0 @S@ SOUR
1 TITL Testregister
0 TRLR";
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&[10, 20, 30], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        // One silent 16-bit mono sample at 8000 Hz.
        let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\0";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("familj.zip");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for (name, bytes) in [
            ("export/familj.ged", ged.as_slice()),
            ("export/media/portrait.jpg", jpeg.as_slice()),
            ("export/media/sound.wav", wav.as_slice()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        drop(zip.finish().unwrap());

        let (db, gallery) = Gallery::from_zip(&path).unwrap();
        let marriage = &db.families["@F@"].events[0];
        assert_eq!(marriage.label, "Vigsel");
        assert_eq!(marriage.sources.len(), 1);
        assert_eq!(db.sources["@S@"], "Testregister");
        let items = &gallery.by_person["@A@"];
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].caption, "Testportratt");
        let texture = load_texture(&egui::Context::default(), &items[0].path).unwrap();
        // Small pictures keep their size instead of being enlarged.
        assert_eq!(texture.size(), [1, 1]);
        // Sounds are kept apart from the pictures, and family sounds reach both partners.
        let sounds = &gallery.sounds["@A@"];
        assert_eq!(gallery.sounds["@B@"][0].path, sounds[0].path);
        assert_eq!(std::fs::read(&sounds[0].path).unwrap(), wav);
        assert!(sound_length(&sounds[0].path).is_some());
        assert_eq!(clock(std::time::Duration::from_secs(75)), "1:15");
    }
}
