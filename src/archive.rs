use chrono::{Datelike, NaiveDate};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

pub const MONTHS: [&str; 12] = [
    "jan", "feb", "mars", "apr", "maj", "juni", "juli", "aug", "sep", "okt", "nov", "dec",
];
#[derive(Default)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub sex: Option<char>,
    pub death_recorded: bool,
    pub burial_recorded: bool,
    pub events: Vec<Event>,
    pub media: Vec<MediaRef>,
    pub origins: Vec<String>,
    pub households: Vec<String>,
    search_names: Vec<(String, String)>,
    pedigrees: HashMap<String, String>,
}
#[derive(Default)]
pub struct MediaRef {
    pub file: String,
    pub title: String,
    /// Marked as the person's main picture (`_PRIM Y`).
    pub primary: bool,
}
#[derive(Default)]
pub struct Event {
    pub label: &'static str,
    pub date: String,
    pub place: String,
    pub detail: String,
    pub notes: Vec<String>,
    pub sources: Vec<Citation>,
}
impl Person {
    pub fn pedigree(&self, family: &str) -> &str {
        self.pedigrees
            .get(family)
            .map(String::as_str)
            .unwrap_or("unspecified")
    }
    pub fn lifespan(&self) -> String {
        let years = self.years();
        let event = |label| self.events.iter().find(|e| e.label == label);
        let Some(birth) = event("Födelse").and_then(|e| DateSpan::parse(&e.date)) else {
            return years;
        };
        let Some(end) = event("Död").and_then(|e| DateSpan::parse(&e.date)) else {
            return years;
        };
        if end.last < birth.first {
            return years;
        }
        let completed = |b: NaiveDate, d: NaiveDate| {
            let n = d.year() - b.year();
            // Clamp 29 February to the end of February for a non-leap anniversary.
            let birthday = b
                .with_year(d.year())
                .unwrap_or_else(|| NaiveDate::from_ymd_opt(d.year(), 2, 28).unwrap());
            (n - i32::from(d < birthday)).max(0)
        };
        let low = completed(birth.last, end.first);
        let high = completed(birth.first, end.last);
        let age = match (low, high) {
            (0, 0) => "under 1 år".to_owned(),
            (l, h) if l == h => format!("{l} år"),
            (l, h) => format!("{l}–{h} år"),
        };
        let qualifier = if birth.approx || end.approx {
            "ca "
        } else {
            ""
        };
        format!("{years} · {qualifier}{age}")
    }
    pub fn years(&self) -> String {
        let year = |label| {
            self.events
                .iter()
                .find(|e| e.label == label)
                .and_then(|e| {
                    e.date
                        .split_whitespace()
                        .find(|w| w.len() == 4 && w.bytes().all(|c| c.is_ascii_digit()))
                })
                .unwrap_or("")
        };
        match (year("Födelse"), year("Död")) {
            ("", "") => String::new(),
            (b, "") => format!("{b}-"),
            ("", d) => format!("d. {d}"),
            (b, d) => format!("{b}–{d}"),
        }
    }
}
struct DateSpan {
    first: NaiveDate,
    last: NaiveDate,
    approx: bool,
}
impl DateSpan {
    fn parse(date: &str) -> Option<Self> {
        let (date, approx) = ["cirka ", "beräknat ", "uppskattat "]
            .iter()
            .find_map(|p| date.strip_prefix(p).map(|d| (d, true)))
            .unwrap_or((date, false));
        let words: Vec<_> = date.split_whitespace().collect();
        let (day, month, year) = match words.as_slice() {
            [y] => (None, None, *y),
            [m, y] => (None, Some(*m), *y),
            [d, m, y] => (Some(*d), Some(*m), *y),
            _ => return None,
        };
        if year.len() != 4 {
            return None;
        }
        let year = year.parse::<i32>().ok()?;
        let m = match month {
            Some(s) if s != "??" => Some(MONTHS.iter().position(|v| *v == s)? as u32 + 1),
            _ => None,
        };
        let d = match day {
            Some(s) if s != "??" => Some(s.parse::<u32>().ok()?),
            _ => None,
        };
        if d.is_some() && m.is_none() {
            return None;
        }
        let first = NaiveDate::from_ymd_opt(year, m.unwrap_or(1), d.unwrap_or(1))?;
        let last = if d.is_some() {
            first
        } else {
            let month = m.unwrap_or(12);
            NaiveDate::from_ymd_opt(year + i32::from(month == 12), month % 12 + 1, 1)?.pred_opt()?
        };
        Some(Self {
            first,
            last,
            approx,
        })
    }
}
#[derive(Default)]
pub struct Family {
    pub events: Vec<Event>,
    pub media: Vec<MediaRef>,
    pub adults: Vec<String>,
    pub children: Vec<String>,
}
#[derive(Default)]
pub struct Archive {
    pub sources: HashMap<String, String>,
    pub notes: HashMap<String, String>,
    pub people: HashMap<String, Person>,
    pub families: HashMap<String, Family>,
    pub order: Vec<String>,
    pub home: String,
}
fn add(list: &mut Vec<String>, id: &str) {
    if !id.is_empty() && !list.iter().any(|s| s == id) {
        list.push(id.to_owned());
    }
}
#[derive(Default)]
pub struct Citation {
    pub source: String,
    pub page: String,
    pub quote: String,
}

struct Line<'a> {
    level: usize,
    tag: &'a str,
    value: &'a str,
}

// A field owns all following lines up to the next sibling.
fn fields<'a, 'b>(
    mut lines: &'b [Line<'a>],
) -> impl Iterator<Item = (&'b Line<'a>, &'b [Line<'a>])> {
    std::iter::from_fn(move || {
        let (field, rest) = lines.split_first()?;
        let end = rest
            .iter()
            .position(|l| l.level <= field.level)
            .unwrap_or(rest.len());
        let (children, next) = rest.split_at(end);
        lines = next;
        Some((field, children))
    })
}

fn text(field: &Line, children: &[Line]) -> String {
    let mut value = field.value.to_owned();
    for (line, _) in fields(children) {
        match line.tag {
            "CONT" => value.push('\n'),
            "CONC" => {}
            _ => continue,
        }
        value.push_str(line.value);
    }
    value
}

fn citation(line: &Line, children: &[Line]) -> Citation {
    let mut result = Citation {
        source: text(line, children),
        ..Default::default()
    };
    for (field, sub) in fields(children) {
        match field.tag {
            "PAGE" => result.page = text(field, sub),
            "TEXT" => result.quote = text(field, sub),
            "DATA" => {
                for (quote, sub) in fields(sub).filter(|(l, _)| l.tag == "TEXT") {
                    result.quote = text(quote, sub);
                }
            }
            _ => {}
        }
    }
    result
}

fn event(line: &Line, children: &[Line]) -> Option<Event> {
    let label = match line.tag {
        "BIRT" => "Födelse",
        "DEAT" => "Död",
        "CHR" | "BAPM" => "Dop",
        "BURI" => "Begravning",
        "ADOP" => "Adoption",
        "RESI" => "Bosättning",
        "OCCU" => "Yrke",
        "EVEN" => "Händelse",
        "MARR" => "Vigsel",
        "DIV" => "Skilsmässa",
        "EMIG" => "Utflyttning",
        "IMMI" => "Inflyttning",
        "NOTE" => "Textnotis",
        "ENGA" => "Förlovning",
        _ => return None,
    };
    let mut e = Event {
        label,
        detail: text(line, children),
        ..Default::default()
    };
    if e.detail == "Y" && line.tag != "NOTE" {
        e.detail.clear();
    }
    for (field, sub) in fields(children) {
        match field.tag {
            "DATE" => e.date = swedish_date(field.value),
            "PLAC" => e.place = text(field, sub),
            "TYPE" => {
                if !e.detail.is_empty() {
                    e.detail.push('\n');
                }
                e.detail.push_str(field.value);
            }
            "NOTE" => e.notes.push(text(field, sub)),
            "SOUR" => e.sources.push(citation(field, sub)),
            _ => {}
        }
    }
    Some(e)
}

fn media(children: &[Line]) -> MediaRef {
    let mut item = MediaRef::default();
    for (field, sub) in fields(children) {
        match field.tag {
            "FILE" => {
                item.file = field.value.into();
                if let Some((title, sub)) = fields(sub).find(|(f, _)| f.tag == "TITL") {
                    item.title = text(title, sub);
                }
            }
            "TITL" => item.title = text(field, sub),
            "_PRIM" => item.primary = field.value.trim().eq_ignore_ascii_case("Y"),
            _ => {}
        }
    }
    item
}

fn read_record(db: &mut Archive, record: &[Line]) -> Result<(), String> {
    let Some((head, body)) = record.split_first() else {
        return Ok(());
    };
    let id = head.tag;
    let (kind, initial) = head.value.split_once(' ').unwrap_or((head.value, ""));
    match kind {
        "INDI" => {
            let mut p = Person {
                id: id.into(),
                ..Default::default()
            };
            for (field, sub) in fields(body) {
                match field.tag {
                    "NAME" => {
                        let name = field
                            .value
                            .replace('/', " ")
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        if !name.is_empty() && !p.search_names.iter().any(|(n, _)| n == &name) {
                            if p.name.is_empty() {
                                p.name.clone_from(&name);
                            }
                            p.search_names.push((name, String::new()));
                        }
                        for (note, sub) in fields(sub).filter(|(n, _)| n.tag == "NOTE") {
                            p.events.extend(event(note, sub));
                        }
                    }
                    "DEAT" => {
                        p.death_recorded |= !field.value.eq_ignore_ascii_case("N");
                        p.events.extend(event(field, sub));
                    }
                    "BURI" => {
                        p.burial_recorded |= !field.value.eq_ignore_ascii_case("N");
                        p.events.extend(event(field, sub));
                    }
                    "SEX" => {
                        p.sex = field
                            .value
                            .chars()
                            .next()
                            .filter(|s| matches!(s, 'F' | 'M'))
                    }
                    "FAMC" => {
                        add(&mut p.origins, field.value);
                        if let Some((kind, _)) =
                            fields(sub).find(|(f, _)| f.tag == "PEDI" && !f.value.is_empty())
                        {
                            p.pedigrees
                                .insert(field.value.into(), kind.value.to_lowercase());
                        }
                    }
                    "FAMS" => add(&mut p.households, field.value),
                    "OBJE" => p.media.push(media(sub)),
                    _ => p.events.extend(event(field, sub)),
                }
            }
            if db.people.insert(id.into(), p).is_some() {
                return Err("Filen innehåller dubbla person-ID:n.".into());
            }
            db.order.push(id.into());
        }
        "FAM" => {
            let f = db.families.entry(id.into()).or_default();
            for (field, sub) in fields(body) {
                match field.tag {
                    "HUSB" | "WIFE" => add(&mut f.adults, field.value),
                    "CHIL" => add(&mut f.children, field.value),
                    "OBJE" => f.media.push(media(sub)),
                    _ => f.events.extend(event(field, sub)),
                }
            }
        }
        "SOUR" => {
            let title = ["TITL", "ABBR", "AUTH"]
                .iter()
                .find_map(|tag| fields(body).find(|(f, _)| f.tag == *tag && !f.value.is_empty()));
            if let Some((f, sub)) = title {
                db.sources.insert(id.into(), text(f, sub));
            }
        }
        "NOTE" => {
            db.notes.insert(
                id.into(),
                text(
                    &Line {
                        level: 0,
                        tag: "NOTE",
                        value: initial,
                    },
                    body,
                ),
            );
        }
        _ if id == "HEAD" => {
            if let Some((home, _)) = fields(body).find(|(f, _)| f.tag == "_HOME") {
                db.home = home.value.into();
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn parse(input: &str) -> Result<Archive, String> {
    let mut db = Archive::default();
    let mut record = Vec::new();
    for raw in input.trim_start_matches('\u{feff}').lines() {
        let Some((level, rest)) = raw.trim_start().split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(level) = level.parse::<usize>() else {
            continue;
        };
        let (tag, value) = rest
            .trim_start()
            .split_once(char::is_whitespace)
            .unwrap_or((rest.trim(), ""));
        if level == 0 {
            read_record(&mut db, &record)?;
            record.clear();
        }
        record.push(Line { level, tag, value });
    }
    read_record(&mut db, &record)?;
    if db.order.is_empty() {
        return Err("Filen innehåller inga läsbara GEDCOM-personposter.".into());
    }
    for id in &db.order {
        let p = db.people.get_mut(id).unwrap();
        if p.name.is_empty() {
            p.name = "Okänt namn".into();
        }
        if p.search_names.is_empty() {
            p.search_names.push((p.name.clone(), String::new()));
        }
        let suffix = format!("{} {}", p.id, p.years());
        for (name, key) in &mut p.search_names {
            *key = search_key(&format!("{name} {suffix}"));
        }
        for f in &p.origins {
            add(&mut db.families.entry(f.clone()).or_default().children, id);
        }
        for f in &p.households {
            add(&mut db.families.entry(f.clone()).or_default().adults, id);
        }
    }
    for (id, f) in &db.families {
        for child in &f.children {
            if let Some(p) = db.people.get_mut(child) {
                add(&mut p.origins, id);
            }
        }
        for adult in &f.adults {
            if let Some(p) = db.people.get_mut(adult) {
                add(&mut p.households, id);
            }
        }
    }
    db.order
        .sort_by_cached_key(|id| (db.people[id].name.to_lowercase(), id.clone()));
    if !db.people.contains_key(&db.home) {
        db.home = db.order[0].clone();
    }
    Ok(db)
}
fn swedish_date(date: &str) -> String {
    date.split_whitespace()
        .map(|w| match w {
            "JAN" => "jan",
            "FEB" => "feb",
            "MAR" => "mars",
            "APR" => "apr",
            "MAY" => "maj",
            "JUN" => "juni",
            "JUL" => "juli",
            "AUG" => "aug",
            "SEP" => "sep",
            "OCT" => "okt",
            "NOV" => "nov",
            "DEC" => "dec",
            "ABT" => "cirka",
            "BEF" => "före",
            "AFT" => "efter",
            "BET" => "mellan",
            "AND" => "och",
            "FROM" => "från",
            "TO" => "till",
            "CAL" => "beräknat",
            "EST" => "uppskattat",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn search_key(text: &str) -> String {
    icu_normalizer::DecomposingNormalizer::new_nfd()
        .normalize_iter(text.chars().flat_map(char::to_lowercase))
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c))
        .collect()
}
impl Archive {
    pub fn search(&self, query: &str) -> Vec<String> {
        self.search_matches(query)
            .map(|(p, _)| p.id.clone())
            .collect()
    }
    pub fn search_matches(&self, query: &str) -> impl Iterator<Item = (&Person, &str)> {
        let q = search_key(query);
        let words: Vec<String> = q.split_whitespace().map(str::to_owned).collect();
        self.order.iter().filter_map(move |id| {
            let p = &self.people[id];
            let (name, _) = p
                .search_names
                .iter()
                .find(|(_, key)| words.iter().all(|w| key.contains(w)))?;
            Some((p, name.as_str()))
        })
    }
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|_| {
            "Filen kunde inte läsas. Kontrollera sökväg och behörighet.".to_string()
        })?;
        let input = std::str::from_utf8(&bytes)
            .map_err(|_| "Filen behöver vara en GEDCOM-export i UTF-8.".to_string())?;
        parse(input)
    }
}
pub fn open_zip(path: &Path) -> Result<(zip::ZipArchive<fs::File>, String, Archive), String> {
    let (zip, name, input) = read_zip_document(path)?;
    Ok((zip, name, parse(&input)?))
}

pub fn read_zip_document(
    path: &Path,
) -> Result<(zip::ZipArchive<fs::File>, String, String), String> {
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
    Ok((zip, name, input))
}
pub fn discover(dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let p = entry.path();
            if kind.is_dir() {
                paths.extend(discover(&p));
            } else if kind.is_file()
                && p.extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("ged") || s.eq_ignore_ascii_case("zip"))
            {
                paths.push(p);
            }
        }
    }
    paths.sort_by_cached_key(|p| {
        (
            std::cmp::Reverse(fs::metadata(p).map_or(0, |m| m.len())),
            p.clone(),
        )
    });
    paths
}

#[cfg(test)]
mod age_tests {
    use super::*;
    fn label(birth: &str, death: &str) -> String {
        let archive = parse(&format!(
            "0 @I@ INDI\n1 BIRT\n2 DATE {birth}\n{death}\n0 TRLR"
        ))
        .unwrap();
        archive.people["@I@"].lifespan()
    }
    #[test]
    fn age_honors_birthday_and_precision() {
        assert_eq!(
            label("9 DEC 1946", "1 DEAT\n2 DATE 8 DEC 2020"),
            "1946–2020 · 73 år"
        );
        assert_eq!(
            label("9 DEC 1946", "1 DEAT\n2 DATE 9 DEC 2020"),
            "1946–2020 · 74 år"
        );
        assert_eq!(label("1946", "1 DEAT\n2 DATE 2020"), "1946–2020 · 73–74 år");
        assert_eq!(label("9 DEC 1946", ""), "1946-");
        assert_eq!(label("DEC 1946", ""), "1946-");
        assert_eq!(label("1946", "1 DEAT Y"), "1946-");
        assert_eq!(label("1946", "1 BURI"), "1946-");
        assert_eq!(label("10 JAN 1871", ""), "1871-");
        assert_eq!(
            label("10 JAN 1871", "1 DEAT\n2 DATE 18 JAN 1921"),
            "1871–1921 · 50 år"
        );
    }
}
