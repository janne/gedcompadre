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
    /// Disgen flags (`_FLAG`), as ids into `Archive::flags`.
    pub flags: Vec<String>,
    /// Disgen's reference number (`REFN` with `TYPE Disgen`), like "2:304".
    pub reference: String,
    /// People marked in Disgen as not the same person (`_NODUP`).
    pub not_duplicates: Vec<String>,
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
    /// The place's latitude and longitude, from `MAP` or the place record.
    pub map: Option<(f64, f64)>,
    /// Disgen's place record (`_PLACE`) behind the place name.
    place_record: String,
    /// The kind of a note when it is not plain text, like "Referens".
    pub kind: String,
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
/// A Disgen flag (`_FLAGDEF`), which marks people for the researcher.
#[derive(Default)]
pub struct Flag {
    /// The text as Disgen has it, with its sort mark first.
    pub name: String,
    /// A Windows colour value (0x00BBGGRR), when Disgen has one.
    pub color: Option<u32>,
}
impl Flag {
    /// The flag text in its parts: the branch mark such as "[JF]", the
    /// person number Disgen users write after it (or first, when it has at
    /// least two digits) and the rest. A leading sort character such as
    /// "1", "X" or "Y" only orders the flags in Disgen and is dropped.
    fn parts(&self) -> (&str, Option<&str>, &str) {
        let mut rest = self.name.trim();
        if let Some((first, after)) = rest.split_once(char::is_whitespace)
            && (first.chars().count() == 1 || first.bytes().all(|b| b.is_ascii_digit()))
        {
            rest = after.trim_start();
        }
        let mut mark = "";
        if rest.starts_with('[')
            && let Some(end) = rest.find(']')
        {
            mark = &rest[..=end];
            rest = &rest[end + 1..];
        }
        let trimmed = rest.trim_start();
        let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
        let number_first = digits > 0
            && (!mark.is_empty() || digits >= 2)
            && trimmed[digits..].starts_with(char::is_whitespace);
        if number_first {
            return (mark, Some(&trimmed[..digits]), &trimmed[digits..]);
        }
        (mark, None, rest)
    }
    /// The text without the sort mark and the person number. Headings such
    /// as "----- Blandade uppgifter -----" keep only their words.
    pub fn label(&self) -> String {
        let (mark, _, rest) = self.parts();
        let text = format!("{mark} {rest}");
        let words: Vec<&str> = text
            .split_whitespace()
            .filter(|w| w.len() < 3 || !w.chars().all(|c| c == '-'))
            .collect();
        words.join(" ")
    }
    /// The person the flag names by number, as in "X [JF] 12139 Anders
    /// Lindberg", when that person is in the archive. Disgen's numbers are
    /// its person IDs, with the first nine written I01 to I09.
    pub fn person<'a>(&self, db: &'a Archive) -> Option<&'a str> {
        let n: u32 = self.parts().1?.parse().ok()?;
        [format!("@I{n}@"), format!("@I{n:02}@")]
            .into_iter()
            .find_map(|id| db.people.get_key_value(&id).map(|(k, _)| k.as_str()))
    }
    /// A flag that only heads a group in Disgen's list.
    pub fn is_heading(&self) -> bool {
        self.name.contains("---")
    }
}
#[derive(Default)]
pub struct Archive {
    /// The GEDCOM version in the header, e.g. "5.5.1" or "7.0".
    pub version: String,
    /// OBJE records, which GEDCOM 7 uses for all media.
    objects: HashMap<String, MediaRef>,
    pub sources: HashMap<String, String>,
    pub notes: HashMap<String, String>,
    pub people: HashMap<String, Person>,
    pub families: HashMap<String, Family>,
    pub flags: HashMap<String, Flag>,
    /// Coordinates of Disgen's place records (`_PLACE`).
    places: HashMap<String, (f64, f64)>,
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
    /// The page as a picture at an archive service (`_IMAGE` with `TYPE`).
    pub image: Option<ArchiveImage>,
}
/// A scanned page at ArkivDigital or Riksarkivet.
#[derive(Clone, Debug, PartialEq)]
pub struct ArchiveImage {
    pub service: String,
    pub id: String,
}
impl ArchiveImage {
    /// The page's address at the service, when it is one we know.
    pub fn url(&self) -> Option<String> {
        match self.service.as_str() {
            "ArkivDigital" => Some(format!("https://www.arkivdigital.se/aid/show/{}", self.id)),
            "Riksarkivet" => Some(format!(
                "https://sok.riksarkivet.se/bildvisning/{}",
                self.id
            )),
            _ => None,
        }
    }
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

/// A line value; GEDCOM 7 doubles a leading @ in text.
fn unescape(value: &str) -> &str {
    value
        .strip_prefix('@')
        .filter(|v| v.starts_with('@'))
        .unwrap_or(value)
}

fn text(field: &Line, children: &[Line]) -> String {
    let mut value = unescape(field.value).to_owned();
    for (line, _) in fields(children) {
        match line.tag {
            "CONT" => value.push('\n'),
            "CONC" => {}
            _ => continue,
        }
        value.push_str(unescape(line.value));
    }
    value
}

fn citation(line: &Line, children: &[Line]) -> Citation {
    let mut result = Citation {
        source: text(line, children),
        ..Default::default()
    };
    // GEDCOM 7 writes a citation without a source record as @VOID@ with PAGE.
    if result.source == "@VOID@" {
        result.source.clear();
    }
    for (field, sub) in fields(children) {
        match field.tag {
            "PAGE" => result.page = text(field, sub),
            "TEXT" => result.quote = text(field, sub),
            "_IMAGE" if !field.value.trim().is_empty() => {
                let service = fields(sub)
                    .find(|(f, _)| f.tag == "TYPE")
                    .map_or("", |(f, _)| f.value.trim());
                result.image = Some(ArchiveImage {
                    service: service.into(),
                    id: field.value.trim().into(),
                });
            }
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

/// Latitude and longitude from `LATI N58.40` and `LONG E15.61`.
fn map(children: &[Line]) -> Option<(f64, f64)> {
    let coordinate = |tag, positive, negative| {
        let (f, _) = fields(children).find(|(f, _)| f.tag == tag)?;
        let v = f.value.trim();
        let sign = match v.chars().next()? {
            c if c == positive => 1.,
            c if c == negative => -1.,
            _ => return None,
        };
        Some(sign * v[1..].trim().parse::<f64>().ok()?)
    };
    Some((coordinate("LATI", 'N', 'S')?, coordinate("LONG", 'E', 'W')?))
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
        "NOTE" | "SNOTE" => "Textnotis",
        "CONF" => "Konfirmation",
        "ENGA" => "Förlovning",
        _ => return None,
    };
    let mut e = Event {
        label,
        detail: text(line, children),
        ..Default::default()
    };
    if e.detail == "Y" && !line.tag.ends_with("NOTE") {
        e.detail.clear();
    }
    for (field, sub) in fields(children) {
        match field.tag {
            "DATE" => {
                e.date = swedish_date(field.value);
                // GEDCOM 7 keeps free text about a date in PHRASE.
                if let Some((phrase, sub)) = fields(sub).find(|(f, _)| f.tag == "PHRASE") {
                    let phrase = text(phrase, sub);
                    e.date = if e.date.is_empty() {
                        phrase
                    } else {
                        format!("{} ({phrase})", e.date)
                    };
                }
            }
            "CAUS" => {
                if !e.detail.is_empty() {
                    e.detail.push('\n');
                }
                e.detail.push_str(&text(field, sub));
            }
            "PLAC" => {
                e.place = text(field, sub);
                for (part, sub) in fields(sub) {
                    match part.tag {
                        "MAP" => e.map = e.map.or_else(|| map(sub)),
                        "_PLACE" => e.place_record = part.value.trim().into(),
                        _ => {}
                    }
                }
            }
            "_TYPE" => e.kind = field.value.trim().into(),
            "TYPE" => {
                if !e.detail.is_empty() {
                    e.detail.push('\n');
                }
                e.detail.push_str(field.value);
            }
            "NOTE" | "SNOTE" => e.notes.push(text(field, sub)),
            "SOUR" => e.sources.push(citation(field, sub)),
            _ => {}
        }
    }
    Some(e)
}

/// Media inline (GEDCOM 5.5) or as a link to an OBJE record (GEDCOM 7),
/// which `parse` resolves at the end.
fn media(line: &Line, children: &[Line]) -> MediaRef {
    let mut item = MediaRef::default();
    if line.value.starts_with('@') {
        item.file = line.value.into();
    }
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
                    "OBJE" => p.media.push(media(field, sub)),
                    "_FLAG" => add(&mut p.flags, field.value),
                    "_NODUP" => add(&mut p.not_duplicates, field.value),
                    "REFN" => {
                        let disgen =
                            fields(sub).any(|(f, _)| f.tag == "TYPE" && f.value.trim() == "Disgen");
                        if disgen && p.reference.is_empty() {
                            p.reference = field.value.trim().into();
                        }
                    }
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
                    "OBJE" => f.media.push(media(field, sub)),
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
        "OBJE" => {
            db.objects.insert(id.into(), media(head, body));
        }
        "_PLACE" => {
            if let Some((_, sub)) = fields(body).find(|(f, _)| f.tag == "MAP")
                && let Some(point) = map(sub)
            {
                db.places.insert(id.into(), point);
            }
        }
        "_FLAGDEF" => {
            let value = |tag| {
                fields(body)
                    .find(|(f, _)| f.tag == tag)
                    .map(|(f, _)| f.value.trim())
            };
            db.flags.insert(
                id.into(),
                Flag {
                    name: value("NAME").unwrap_or_default().into(),
                    color: value("_COLOR").and_then(|c| c.parse().ok()),
                },
            );
        }
        "NOTE" | "SNOTE" => {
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
            if let Some((_, sub)) = fields(body).find(|(f, _)| f.tag == "GEDC")
                && let Some((version, _)) = fields(sub).find(|(f, _)| f.tag == "VERS")
            {
                db.version = version.value.trim().into();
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
    resolve_media(&mut db);
    // Events without their own coordinates take their place record's.
    let places = std::mem::take(&mut db.places);
    let events = db
        .people
        .values_mut()
        .flat_map(|p| &mut p.events)
        .chain(db.families.values_mut().flat_map(|f| &mut f.events));
    for e in events.filter(|e| e.map.is_none()) {
        e.map = places.get(&e.place_record).copied();
    }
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
        let suffix = format!("{} {} {}", p.id, p.reference, p.years());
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
/// Replace links to OBJE records with the files they hold. GEDCOM 7 file
/// paths are URIs, so percent-escapes such as `%20` are decoded.
fn resolve_media(db: &mut Archive) {
    let uri = db.version.starts_with('7');
    let objects = std::mem::take(&mut db.objects);
    let resolve = |item: &mut MediaRef| {
        if let Some(object) = objects.get(&item.file) {
            item.file.clone_from(&object.file);
            if item.title.is_empty() {
                item.title.clone_from(&object.title);
            }
            item.primary |= object.primary;
        }
        if uri {
            item.file = percent_decode(&item.file);
        }
    };
    for p in db.people.values_mut() {
        p.media.iter_mut().for_each(resolve);
        p.media.retain(|m| !m.file.starts_with('@'));
    }
    for f in db.families.values_mut() {
        f.media.iter_mut().for_each(resolve);
        f.media.retain(|m| !m.file.starts_with('@'));
    }
}
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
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
        parse(&decode(bytes)?)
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
    let mut bytes = Vec::new();
    const MAX_GED: u64 = 512 << 20;
    zip.by_name(&name)
        .map_err(|e| e.to_string())?
        .take(MAX_GED + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("GEDCOM-filen kunde inte läsas. {e}"))?;
    if bytes.len() as u64 > MAX_GED {
        return Err("GEDCOM-filen är för stor.".into());
    }
    Ok((zip, name, decode(bytes)?))
}

/// Read a GEDCOM file as text. Besides UTF-8, Disgen can export ANSEL (the
/// GEDCOM 5.5 standard) and ANSI (Windows-1252). Those are converted to
/// UTF-8 and the header's `CHAR` line says so, so that saved files stay
/// consistent.
pub fn decode(bytes: Vec<u8>) -> Result<String, String> {
    let head = &bytes[..bytes.len().min(8192)];
    let charset = String::from_utf8_lossy(head)
        .lines()
        .take_while(|l| !l.trim_start().starts_with("0 @"))
        .find_map(|l| {
            l.trim()
                .strip_prefix("1 CHAR ")
                .map(|c| c.trim().to_uppercase())
        })
        .unwrap_or_default();
    let text = match charset.as_str() {
        "ANSEL" => from_ansel(&bytes),
        "ANSI" | "WINDOWS-1252" | "CP1252" | "ISO-8859-1" | "LATIN1" => {
            bytes.iter().map(|&b| cp1252(b)).collect()
        }
        _ => {
            return String::from_utf8(bytes).map_err(|_| {
                "GEDCOM-filen kunde inte läsas. Exportera den i UTF-8, ANSEL eller ANSI.".into()
            });
        }
    };
    Ok(text.replacen(&format!("1 CHAR {charset}"), "1 CHAR UTF-8", 1))
}

/// ANSEL puts diacritics before the letter they belong to; Unicode after it.
fn from_ansel(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut marks = Vec::new();
    for &b in bytes {
        if let Some(mark) = ansel_mark(b) {
            marks.push(mark);
            continue;
        }
        let c = match b {
            0x00..=0x7f => b as char,
            // A dotless i carrying an accent is how some programs write "í".
            0xb8 if !marks.is_empty() => 'i',
            _ => ansel_char(b),
        };
        out.push(c);
        out.extend(marks.drain(..));
    }
    out.extend(marks);
    icu_normalizer::ComposingNormalizer::new_nfc()
        .normalize(&out)
        .into_owned()
}
fn ansel_mark(b: u8) -> Option<char> {
    let c = match b {
        0xe0 => '\u{309}',
        0xe1 => '\u{300}',
        0xe2 => '\u{301}',
        0xe3 => '\u{302}',
        0xe4 => '\u{303}',
        0xe5 => '\u{304}',
        0xe6 => '\u{306}',
        0xe7 => '\u{307}',
        0xe8 => '\u{308}',
        0xe9 => '\u{30c}',
        0xea => '\u{30a}',
        0xeb => '\u{fe20}',
        0xec => '\u{fe21}',
        0xed => '\u{315}',
        0xee => '\u{30b}',
        0xef => '\u{310}',
        0xf0 => '\u{327}',
        0xf1 => '\u{328}',
        0xf2 => '\u{323}',
        0xf3 => '\u{324}',
        0xf4 => '\u{325}',
        0xf5 => '\u{333}',
        0xf6 => '\u{332}',
        0xf7 => '\u{326}',
        0xf8 => '\u{31c}',
        0xf9 => '\u{32e}',
        0xfa => '\u{fe22}',
        0xfb => '\u{fe23}',
        0xfe => '\u{313}',
        _ => return None,
    };
    Some(c)
}
fn ansel_char(b: u8) -> char {
    match b {
        0xa1 => 'Ł',
        0xa2 => 'Ø',
        0xa3 => 'Đ',
        0xa4 => 'Þ',
        0xa5 => 'Æ',
        0xa6 => 'Œ',
        0xa7 => 'ʹ',
        0xa8 => '·',
        0xa9 => '♭',
        0xaa => '®',
        0xab => '±',
        0xac => 'Ơ',
        0xad => 'Ư',
        0xae => 'ʼ',
        0xb0 => 'ʻ',
        0xb1 => 'ł',
        0xb2 => 'ø',
        0xb3 => 'đ',
        0xb4 => 'þ',
        0xb5 => 'æ',
        0xb6 => 'œ',
        0xb7 => 'ʺ',
        0xb8 => 'ı',
        0xb9 => '£',
        0xba => 'ð',
        0xbc => 'ơ',
        0xbd => 'ư',
        0xbe => '□',
        0xbf => '■',
        0xc0 => '°',
        0xc1 => 'ℓ',
        0xc2 => '℗',
        0xc3 => '©',
        0xc4 => '♯',
        0xc5 => '¿',
        0xc6 => '¡',
        0xc7 | 0xcf => 'ß',
        0xc8 => '€',
        0xcd => 'e',
        0xce => 'o',
        _ => '\u{fffd}',
    }
}
fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}
/// Zip archives with a GEDCOM file: `.zip`, or `.gdz` (GEDZIP from GEDCOM 7).
pub fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("gdz"))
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
                && (is_zip(&p) || p.extension().is_some_and(|s| s.eq_ignore_ascii_case("ged")))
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
#[cfg(test)]
mod charset_tests {
    use super::*;

    #[test]
    fn reads_ansel_and_ansi_exports_as_utf8() {
        let mut ansel = b"0 HEAD\r\n1 CHAR ANSEL\r\n0 @I1@ INDI\r\n1 NAME ".to_vec();
        // "Åsa Öhrström" with "Ås" from ring + A, "ö" from diaeresis + o,
        // plus ß, ø and an accented dotless i.
        ansel.extend(
            b"\xeaAsa /\xe8Ohrstr\xe8om/\r\n1 NOTE Stra\xcfe, K\xb2ge, Mar\xe2\xb8a\r\n0 TRLR",
        );
        let text = decode(ansel).unwrap();
        assert!(text.contains("1 CHAR UTF-8"));
        let db = parse(&text).unwrap();
        assert_eq!(db.people["@I1@"].name, "Åsa Öhrström");
        assert!(text.contains("Straße, Køge, María"));

        let ansi =
            b"0 HEAD\n1 CHAR ANSI\n0 @I1@ INDI\n1 NAME \xc5sa /\xd6hrstr\xf6m/ \x96 \x80\n0 TRLR"
                .to_vec();
        let text = decode(ansi).unwrap();
        assert!(text.contains("1 CHAR UTF-8") && text.contains("Åsa /Öhrström/ – €"));

        assert!(decode(b"0 HEAD\n1 CHAR UTF-8\n\xff".to_vec()).is_err());
    }
}
#[cfg(test)]
mod gedcom7_tests {
    use super::*;

    #[test]
    fn reads_gedcom_7_records_and_escapes() {
        let db = parse(
            "0 HEAD
1 GEDC
2 VERS 7.0
1 _HOME @I02@
0 @I02@ INDI
1 NAME Rut /Andersson/
1 BIRT
2 DATE 1736
3 PHRASE om hösten
2 SOUR @VOID@
3 PAGE Dopbok C:8
1 DEAT
2 DATE
3 PHRASE (ung)
2 CAUS Lungsot
1 SNOTE @N1@
1 NOTE @@hemma
2 CONT andra raden
1 OBJE @O1@
2 _PRIM Y
0 @N1@ SNOTE Delad
1 CONT text
0 @O1@ OBJE
1 FILE bilder/Ingeborg%2090%20%C3%A5r.jpg
2 FORM image/jpeg
2 TITL Porträtt
0 TRLR",
        )
        .unwrap();
        assert_eq!((db.version.as_str(), db.home.as_str()), ("7.0", "@I02@"));
        let p = &db.people["@I02@"];
        let birth = &p.events[0];
        assert_eq!(birth.date, "1736 (om hösten)");
        assert_eq!(
            (
                birth.sources[0].source.as_str(),
                birth.sources[0].page.as_str()
            ),
            ("", "Dopbok C:8")
        );
        assert_eq!(
            (p.events[1].date.as_str(), p.events[1].detail.as_str()),
            ("(ung)", "Lungsot")
        );
        assert_eq!(db.notes[&p.events[2].detail], "Delad\ntext");
        assert_eq!(p.events[3].detail, "@hemma\nandra raden");
        let picture = &p.media[0];
        assert_eq!(picture.file, "bilder/Ingeborg 90 år.jpg");
        assert_eq!(picture.title, "Porträtt");
        assert!(picture.primary);
        assert!(is_zip(Path::new("Disgen.gdz")) && is_zip(Path::new("a.ZIP")));
    }
}

#[cfg(test)]
mod flag_tests {
    use super::*;
    #[test]
    fn reads_disgen_flags_and_cleans_their_text() {
        let db = parse(
            "0 @I1@ INDI\n1 NAME Ada\n1 _FLAG @FLAG1@\n1 _FLAG @FLAG2@\n\
             0 @FLAG1@ _FLAGDEF\n1 NAME Y [JF] 4471 Hasse Alfredsson - humorist\n1 _COLOR 255\n\
             0 @FLAG2@ _FLAGDEF\n1 NAME X 000  Anbyte\n\
             0 @FLAG3@ _FLAGDEF\n1 NAME Z ----- Mera sökuppgifter -----\n\
             0 @FLAG4@ _FLAGDEF\n1 NAME Z PRIO 1 Vidare forskning\n",
        )
        .unwrap();
        assert_eq!(db.people["@I1@"].flags, ["@FLAG1@", "@FLAG2@"]);
        let label = |id: &str| db.flags[id].label();
        assert_eq!(label("@FLAG1@"), "[JF] Hasse Alfredsson - humorist");
        assert_eq!(db.flags["@FLAG1@"].color, Some(255));
        assert_eq!(label("@FLAG2@"), "Anbyte");
        assert_eq!(label("@FLAG3@"), "Mera sökuppgifter");
        assert!(db.flags["@FLAG3@"].is_heading());
        assert_eq!(label("@FLAG4@"), "PRIO 1 Vidare forskning");
        assert_eq!(db.flags["@FLAG2@"].person(&db), None);
        let named = parse(
            "0 @I4471@ INDI\n0 @I07@ INDI\n\
             0 @FLAG1@ _FLAGDEF\n1 NAME Y [JF] 4471 Hasse\n\
             0 @FLAG2@ _FLAGDEF\n1 NAME X [JM]7 Moster\n\
             0 @FLAG3@ _FLAGDEF\n1 NAME 1 JF Johnnys Farsanor\n",
        )
        .unwrap();
        let person = |id: &str| named.flags[id].person(&named);
        assert_eq!(person("@FLAG1@"), Some("@I4471@"));
        assert_eq!(person("@FLAG2@"), Some("@I07@"));
        assert_eq!(person("@FLAG3@"), None);
    }
}
