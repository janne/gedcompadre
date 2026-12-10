use eframe::egui;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

/// Side of the square portrait thumbnails, in pixels.
const THUMB: u32 = 128;

pub struct Item {
    path: PathBuf,
    caption: String,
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
#[derive(Default)]
pub struct Gallery {
    by_person: HashMap<String, Vec<Item>>,
    portraits: HashMap<String, PathBuf>,
    thumbs: HashMap<String, Thumb>,
    workers: Option<ThumbWorkers>,
    temporary_files: Option<tempfile::TempDir>,
    selected: String,
    index: usize,
    preview: Option<Result<egui::TextureHandle, String>>,
    enlarged: bool,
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
                }) || !matches!(extension(relative).as_str(), "jpg" | "jpeg" | "png" | "wav")
                {
                    continue;
                }
                if let Some(path) = resolve(relative) {
                    let items = self.by_person.entry(person.id.clone()).or_default();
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
                        items.push(Item { path, caption });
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
            if !wanted.contains(&key) || !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "wav") {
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
        }
        let Some(items) = self.by_person.get(id) else {
            return;
        };
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.label(crate::title("Bilder och ljud", 18.));
            if items.len() > 1 {
                if ui.small_button("‹").on_hover_text("Föregående").clicked() {
                    self.index = (self.index + items.len() - 1) % items.len();
                    self.preview = None;
                }
                ui.small(format!("{}/{}", self.index + 1, items.len()));
                if ui.small_button("›").on_hover_text("Nästa").clicked() {
                    self.index = (self.index + 1) % items.len();
                    self.preview = None;
                }
            }
        });
        let item = &items[self.index];
        if extension(&item.path) == "wav" {
            if ui.button("Spela ljud").clicked()
                && let Err(e) = open_audio(&item.path)
            {
                self.preview = Some(Err(e.to_string()));
            }
        } else {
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
                }
                if self.enlarged {
                    egui::Window::new("Bildvisning")
                        .open(&mut self.enlarged)
                        .show(ui.ctx(), |ui| {
                            ui.add(
                                egui::Image::new(texture)
                                    .max_size(ui.ctx().screen_rect().size() * 0.8),
                            );
                        });
                }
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
fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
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
// Crop to a square, slightly above the middle where faces usually are.
fn load_thumbnail(path: &Path) -> Option<egui::ColorImage> {
    let img = image::ImageReader::open(path).ok()?.decode().ok()?;
    let side = img.width().min(img.height());
    let x = (img.width() - side) / 2;
    let y = (img.height() - side) / 4;
    let img = img.crop_imm(x, y, side, side).thumbnail(THUMB, THUMB).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}
fn load_texture(ctx: &egui::Context, path: &Path) -> Result<egui::TextureHandle, String> {
    let img = image::ImageReader::open(path)
        .map_err(|_| "Bilden kunde inte öppnas.")?
        .decode()
        .map_err(|_| "Bilden kunde inte läsas.")?
        .thumbnail(1400, 1400)
        .to_rgba8();
    let data = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    Ok(ctx.load_texture("personbild", data, egui::TextureOptions::LINEAR))
}
#[cfg(windows)]
fn open_audio(path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
    let filename: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // PlaySound reads a wave file and copies the filename before returning.
    let ok = unsafe {
        PlaySoundW(
            filename.as_ptr(),
            std::ptr::null_mut(),
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::other("Ljudfilen kunde inte spelas upp."));
    }
    Ok(())
}
#[cfg(not(windows))]
fn open_audio(path: &Path) -> std::io::Result<()> {
    let player = if cfg!(target_os = "macos") {
        "/usr/bin/afplay"
    } else {
        "aplay"
    };
    std::process::Command::new(player)
        .arg(path)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].caption, "Testportratt");
        let texture = load_texture(&egui::Context::default(), &items[0].path).unwrap();
        assert!(texture.size().iter().all(|&dimension| dimension > 0));
        let partner_items = &gallery.by_person["@B@"];
        assert_eq!(partner_items.len(), 1);
        assert_eq!(partner_items[0].path, items[1].path);
        assert_eq!(std::fs::read(&items[1].path).unwrap(), wav);
    }
}
