use gedcompadre::archive::read_zip_document;
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
pub type Result<T> = std::result::Result<T, String>;
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub struct Document {
    pub records: Vec<String>,
    pub fingerprint: String,
    name: String,
    path: PathBuf,
    zip: Option<ZipArchive<File>>,
    newline: &'static str,
    bom: bool,
}
pub fn fields(line: &str) -> (&str, &str, &str) {
    let (level, rest) = line
        .trim_start()
        .split_once(char::is_whitespace)
        .unwrap_or((line, ""));
    let (tag, value) = rest
        .trim_start()
        .split_once(char::is_whitespace)
        .unwrap_or((rest.trim(), ""));
    (level, tag, value.trim_start())
}
pub fn header(record: &str) -> (&str, &str) {
    let (_, tag, value) = fields(record.lines().next().unwrap_or(""));
    (tag, value)
}
pub fn blocks(record: &str) -> Vec<String> {
    let mut groups = Vec::<String>::new();
    for line in record.lines() {
        if matches!(fields(line).0, "0" | "1") || groups.is_empty() {
            groups.push(String::new());
        }
        let group = groups.last_mut().unwrap();
        group.push_str(line);
        group.push('\n');
    }
    groups
}
pub fn rewrite(record: &str, mut change: impl FnMut(&str, &str, &str) -> Option<String>) -> String {
    let mut out = String::new();
    for line in record.lines() {
        let (level, tag, value) = fields(line);
        if let Some(new) = change(level, tag, value) {
            out.push_str(&format!("{level} {tag} {new}"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}
fn safe_relative(name: &str) -> Result<PathBuf> {
    let s = name.replace('\\', "/");
    let p = PathBuf::from(&s);
    if p.as_os_str().is_empty()
        || s.contains(':')
        || !p
            .components()
            .all(|c| matches!(c, Component::CurDir | Component::Normal(_)))
    {
        return Err(format!("Mediesökvägen måste vara relativ: {name}"));
    }
    Ok(p.components().collect())
}
impl Document {
    pub fn load(path: &Path) -> Result<Self> {
        let (mut zip, name, text) = if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
        {
            let (z, n, t) = read_zip_document(path)?;
            (Some(z), n, t)
        } else {
            (
                None,
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                gedcompadre::archive::decode(fs::read(path).map_err(err)?)?,
            )
        };
        let mut hash = Sha1::new();
        hash.update(text.as_bytes());
        if let Some(z) = zip.as_mut() {
            for i in 0..z.len() {
                let f = z.by_index_raw(i).map_err(err)?;
                hash.update(f.name().as_bytes());
                hash.update([0]);
                hash.update(f.crc32().to_le_bytes());
                hash.update(f.size().to_le_bytes());
            }
        }
        let mut records = Vec::<String>::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            if fields(line).0 == "0" {
                records.push(String::new());
            }
            if let Some(record) = records.last_mut() {
                record.push_str(line);
                record.push('\n');
            } else if !line.trim().is_empty() {
                return Err("Ogiltig inledning i GEDCOM-filen.".into());
            }
        }
        Ok(Self {
            records,
            fingerprint: format!("{:x}", hash.finalize()),
            name,
            path: path.into(),
            zip,
            newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
            bom: text.starts_with('\u{feff}'),
        })
    }
    pub fn index(&self, id: &str) -> Result<usize> {
        let mut matches = self
            .records
            .iter()
            .enumerate()
            .filter(|(_, r)| header(r).0 == id);
        let (index, _) = matches.next().ok_or_else(|| format!("Saknad post {id}"))?;
        if matches.next().is_some() {
            return Err(format!("Dubbelt post-ID {id}"));
        }
        Ok(index)
    }
    /// Include the person's families and the supporting records they cite, while
    /// leaving pointers to other people as IDs rather than expanding the tree.
    pub fn supporting_records(&self, person: &str, families: &[&String]) -> BTreeMap<&str, &str> {
        let index: BTreeMap<_, _> = self
            .records
            .iter()
            .map(|r| (header(r).0, r.as_str()))
            .collect();
        let mut result = BTreeMap::new();
        let mut pending = vec![person];
        for id in families {
            if let Some(&r) = index.get(id.as_str()) {
                result.insert(header(r).0, r);
                pending.push(r);
            }
        }
        while let Some(record) = pending.pop() {
            for (_, _, value) in record.lines().skip(1).map(fields) {
                if !value.starts_with('@') || !value.ends_with('@') {
                    continue;
                }
                let Some(&r) = index.get(value) else {
                    continue;
                };
                let (id, kind) = header(r);
                if matches!(kind.split_whitespace().next(), Some("INDI" | "FAM")) {
                    continue;
                }
                if result.insert(id, r).is_none() {
                    pending.push(r);
                }
            }
        }
        result
    }
    pub fn ids(&self) -> BTreeSet<String> {
        self.records
            .iter()
            .map(|r| header(r).0.to_owned())
            .collect()
    }
    pub fn insert(&mut self, record: String) {
        let index = self
            .records
            .iter()
            .position(|r| header(r).0 == "TRLR")
            .unwrap_or(self.records.len());
        self.records.insert(index, record);
    }
    fn local_media(&self, name: &str) -> Result<PathBuf> {
        let relative = safe_relative(name)?;
        let root = self.path.canonicalize().map_err(err)?;
        let root = root.parent().unwrap();
        let src = root
            .join(relative)
            .canonicalize()
            .map_err(|e| format!("{name}: {e}"))?;
        if !src.starts_with(root) {
            return Err(format!("Mediefilen ligger utanför exportmappen: {name}"));
        }
        Ok(src)
    }
    pub fn read_media(&mut self, name: &str) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let limit = 256 << 20;
        if let Some(zip) = self.zip.as_mut() {
            let key = Path::new(&self.name)
                .parent()
                .unwrap_or(Path::new(""))
                .join(safe_relative(name)?)
                .to_string_lossy()
                .replace('\\', "/");
            let entry = zip.by_name(&key).map_err(|e| format!("{key}: {e}"))?;
            entry.take(limit + 1).read_to_end(&mut bytes).map_err(err)?;
        } else {
            File::open(self.local_media(name)?)
                .map_err(err)?
                .take(limit + 1)
                .read_to_end(&mut bytes)
                .map_err(err)?;
        }
        if bytes.len() as u64 > limit {
            return Err(format!("Mediefilen är för stor: {name}"));
        }
        Ok(bytes)
    }
    /// Media a loose GEDCOM file refers to, which `save_zip` copies into the new archive.
    fn referenced_media(&self, extras: &BTreeMap<String, Vec<u8>>) -> BTreeSet<String> {
        if self.zip.is_some() {
            return BTreeSet::new();
        }
        self.records
            .iter()
            .filter(|r| header(r).0 != "HEAD")
            .flat_map(|r| r.lines())
            .map(fields)
            .filter(|(_, t, v)| *t == "FILE" && !v.is_empty() && !extras.contains_key(*v))
            .map(|(_, _, v)| v.to_owned())
            .collect()
    }
    /// Referenced media that cannot be copied; the new archive keeps the reference without the file.
    pub fn unavailable_media(&self, extras: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
        self.referenced_media(extras)
            .into_iter()
            .filter_map(|name| self.local_media(&name).err())
            .collect()
    }
    /// Returns the referenced media that could not be copied into the new archive.
    pub fn save_zip(
        &mut self,
        out: &Path,
        extras: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Vec<String>> {
        if !out
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            return Err("--out ska vara en ny .zip-fil.".into());
        }
        let parent = output_dir(out)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(err)?;
        let mut writer = ZipWriter::new(temp.as_file_mut());
        let opts = SimpleFileOptions::default();
        let mut occupied = BTreeSet::new();
        let mut skipped = Vec::new();
        if let Some(zip) = self.zip.as_mut() {
            for i in 0..zip.len() {
                let entry = zip.by_index_raw(i).map_err(err)?;
                if entry.name() == self.name {
                    continue;
                }
                occupied.insert(entry.name().to_lowercase());
                writer.raw_copy_file(entry).map_err(err)?;
            }
        } else {
            for name in self.referenced_media(extras) {
                let copied = safe_relative(&name).and_then(|key| {
                    let key = key.to_string_lossy().replace('\\', "/");
                    if occupied.contains(&key.to_lowercase()) {
                        return Err(format!("Kolliderande mediesökväg {key}"));
                    }
                    Ok((key, self.read_media(&name)?))
                });
                match copied {
                    Ok((key, bytes)) => {
                        occupied.insert(key.to_lowercase());
                        writer.start_file(key, opts).map_err(err)?;
                        writer.write_all(&bytes).map_err(err)?;
                    }
                    Err(e) => skipped.push(e),
                }
            }
        }
        for (name, bytes) in extras {
            let key = Path::new(&self.name)
                .parent()
                .unwrap_or(Path::new(""))
                .join(name)
                .to_string_lossy()
                .replace('\\', "/");
            if !occupied.insert(key.to_lowercase()) {
                return Err(format!("Medienamnet finns redan: {key}"));
            }
            writer.start_file(key, opts).map_err(err)?;
            writer.write_all(bytes).map_err(err)?;
        }
        writer.start_file(&*self.name, opts).map_err(err)?;
        if self.bom {
            writer.write_all("\u{feff}".as_bytes()).map_err(err)?;
        }
        for r in &self.records {
            writer
                .write_all(r.replace('\n', self.newline).as_bytes())
                .map_err(err)?;
        }
        writer.finish().map_err(err)?;
        temp.persist_noclobber(out).map_err(err)?;
        Ok(skipped)
    }
}
pub fn output_dir(out: &Path) -> Result<PathBuf> {
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(err)?;
    if out.exists() {
        return Err(format!("Utfilen finns redan: {}", out.display()));
    }
    if parent.ancestors().any(|p| {
        p.file_name().is_some_and(|s| {
            s.eq_ignore_ascii_case("data")
                || s.to_string_lossy().to_lowercase().starts_with("dgdata")
        }) || p.join("DgCommon").is_dir()
            || p.join("DgPic").is_dir()
    }) {
        return Err("Välj en utmapp utanför data/ och Disgen-mappar.".into());
    }
    Ok(parent)
}
