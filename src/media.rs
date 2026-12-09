use eframe::egui;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub struct Item {
    path: PathBuf,
    caption: String,
}
struct LoadingImage {
    path: PathBuf,
    result: std::sync::mpsc::Receiver<Result<egui::TextureHandle, String>>,
}
#[derive(Default)]
pub struct Gallery {
    by_person: HashMap<String, Vec<Item>>,
    temporary_files: Option<tempfile::TempDir>,
    selected: String,
    index: usize,
    preview: Option<Result<egui::TextureHandle, String>>,
    enlarged: bool,
    loading: Option<LoadingImage>,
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
        let mut zip = zip::ZipArchive::new(File::open(path).map_err(fail)?)
            .map_err(|e| format!("Ogiltig zipfil. {e}"))?;
        let mut documents = zip
            .file_names()
            .filter(|n| !n.starts_with("__MACOSX/") && n.to_lowercase().ends_with(".ged"));
        let name = documents
            .next()
            .ok_or("Zipfilen saknar en GEDCOM-fil.")?
            .to_owned();
        if documents.next().is_some() {
            return Err(
                "Zipfilen innehåller flera GEDCOM-filer. Packa upp den och välj en av dem.".into(),
            );
        }
        drop(documents);
        let mut input = String::new();
        const MAX_GED: u64 = 512 << 20;
        zip.by_name(&name)
            .map_err(|e| e.to_string())?
            .take(MAX_GED + 1)
            .read_to_string(&mut input)
            .map_err(|_| "GEDCOM-filen kunde inte läsas som UTF-8.")?;
        if input.len() as u64 > MAX_GED {
            return Err("GEDCOM-filen är för stor.".into());
        }
        let db = crate::archive::parse(&input)?;
        drop(input);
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
            if self.preview.is_none() {
                ui.spinner();
            }
            if let Some(Ok(texture)) = &self.preview {
                let image = egui::Image::new(texture)
                    .max_size(egui::vec2(ui.available_width(), 205.))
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
    #[ignore = "kräver den lokala GEDCOM-exporten med mediefiler"]
    fn opens_local_gedcom_zip_with_media() {
        let path = Path::new("data/GEDCOM 2026-12-09.zip");
        let (db, gallery) = Gallery::from_zip(path).unwrap();
        let events = db
            .people
            .values()
            .flat_map(|p| &p.events)
            .chain(db.families.values().flat_map(|f| &f.events));
        assert_eq!(events.clone().filter(|e| e.label == "Vigsel").count(), 9485);
        assert_eq!(
            events.clone().map(|e| e.sources.len()).sum::<usize>(),
            107486
        );
        assert_eq!(db.sources.len(), 302);
        let files: std::collections::HashSet<_> = gallery
            .by_person
            .values()
            .flatten()
            .map(|item| &item.path)
            .collect();
        assert_eq!(files.iter().filter(|p| extension(p) == "jpg").count(), 345);
        assert_eq!(files.iter().filter(|p| extension(p) == "wav").count(), 2);
        let first = db
            .order
            .iter()
            .filter_map(|id| gallery.by_person.get(id))
            .flatten()
            .find(|item| extension(&item.path) == "jpg")
            .unwrap();
        let texture = load_texture(&egui::Context::default(), &first.path).unwrap();
        assert!(texture.size()[0] > 0);
    }
}
