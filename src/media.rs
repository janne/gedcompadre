use crate::disgen::Disgen;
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
    selected: String,
    index: usize,
    preview: Option<Result<egui::TextureHandle, String>>,
    enlarged: bool,
    loading: Option<LoadingImage>,
}
impl Gallery {
    pub fn load(data: &Disgen) -> rusqlite::Result<Self> {
        let mut gallery = Self::default();
        let dir = data.root.join("DgPic");
        let files: HashMap<_, _> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path()))
            .collect();
        let mut q=data.db.prepare("SELECT n.OwnerId,m.Path,COALESCE(NULLIF(m.Caption,''),m.AltText,'') FROM Notes n JOIN Multimedia m ON m.NoteId=n.NoteId WHERE m.LocalFile=1 ORDER BY n.OwnerId,m.Preferred DESC,n.SortOrder,n.NoteId")?;
        let mut rows = q.query([])?;
        while let Some(row) = rows.next()? {
            let Some(person_id) = data.people.get(&row.get::<_, i64>(0)?) else {
                continue;
            };
            let name: String = row.get(1)?;
            let Some(path) = files.get(&name.to_lowercase()) else {
                continue;
            };
            if !matches!(extension(path).as_str(), "jpg" | "jpeg" | "png" | "wav") {
                continue;
            }
            gallery
                .by_person
                .entry(person_id.clone())
                .or_default()
                .push(Item {
                    path: path.clone(),
                    caption: row.get(2)?,
                });
        }
        Ok(gallery)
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
    #[ignore = "kräver det lokala Disgen-arkivet med bilder"]
    fn reads_disgen_photos() {
        let path = crate::archive::discover(Path::new("data"))
            .into_iter()
            .next()
            .unwrap();
        let db = crate::archive::Archive::read(&path).unwrap();
        let gallery = Gallery::load(&Disgen::open(&path, &db).unwrap().unwrap()).unwrap();
        let home = &gallery.by_person[&db.home];
        let first = home
            .iter()
            .find(|item| extension(&item.path) == "jpg")
            .unwrap();
        let preview = load_texture(&egui::Context::default(), &first.path).unwrap();
        assert!(preview.size()[0] > 0 && preview.size()[1] > 0);
    }
}
