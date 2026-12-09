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
    pub events: Vec<Event>,
    pub origins: Vec<String>,
    pub households: Vec<String>,
    search: String,
}
#[derive(Default)]
pub struct Event {
    pub label: &'static str,
    pub date: String,
    pub place: String,
    pub detail: String,
}
impl Person {
    pub fn lifespan(&self, today: NaiveDate) -> String {
        let years = self.years();
        let event = |label| self.events.iter().find(|e| e.label == label);
        let Some(birth) = event("Födelse").and_then(|e| DateSpan::parse(&e.date)) else {
            return years;
        };
        let death = event("Död");
        let end = match death {
            Some(e) => DateSpan::parse(&e.date),
            None if event("Begravning").is_none() => Some(DateSpan {
                first: today,
                last: today,
                approx: false,
            }),
            None => None,
        };
        let Some(end) = end else { return years };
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
            (b, "") => format!("f. {b}"),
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
    pub adults: Vec<String>,
    pub children: Vec<String>,
}
#[derive(Default)]
pub struct Archive {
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
fn split(s: &str) -> (&str, &str) {
    s.split_once(char::is_whitespace)
        .map_or((s, ""), |(a, b)| (a, b.trim_start()))
}
enum Record {
    Header,
    Person(String),
    Family(String),
    Other,
}
pub fn parse(input: &str) -> Result<Archive, String> {
    let mut db = Archive::default();
    let mut record = Record::Other;
    let mut event = None;
    for line in input.trim_start_matches('\u{feff}').lines() {
        let (level, rest) = split(line.trim());
        let (tag, value) = split(rest);
        if level == "0" {
            event = None;
            record = match (tag, value) {
                ("HEAD", _) => Record::Header,
                (id, "INDI") => {
                    if db
                        .people
                        .insert(
                            id.into(),
                            Person {
                                id: id.into(),
                                ..Default::default()
                            },
                        )
                        .is_some()
                    {
                        return Err("Filen innehåller dubbla person-ID:n.".into());
                    }
                    db.order.push(id.into());
                    Record::Person(id.into())
                }
                (id, "FAM") => {
                    db.families.entry(id.to_owned()).or_default();
                    Record::Family(id.into())
                }
                _ => Record::Other,
            };
            continue;
        }
        match &record {
            Record::Header if (level, tag) == ("1", "_HOME") => db.home = value.into(),
            Record::Person(id) => {
                let p = db.people.get_mut(id).unwrap();
                if level == "1" {
                    event = None;
                    match tag {
                        "NAME" if p.name.is_empty() => {
                            p.name = value
                                .replace('/', " ")
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ")
                        }
                        "SEX" => {
                            p.sex = match value {
                                "M" => Some('M'),
                                "F" => Some('F'),
                                _ => None,
                            }
                        }
                        "FAMC" => add(&mut p.origins, value),
                        "FAMS" => add(&mut p.households, value),
                        _ => {
                            let label = match tag {
                                "BIRT" => "Födelse",
                                "DEAT" => "Död",
                                "CHR" | "BAPM" => "Dop",
                                "BURI" => "Begravning",
                                "ADOP" => "Adoption",
                                "RESI" => "Bosättning",
                                "OCCU" => "Yrke",
                                "EVEN" => "Händelse",
                                _ => continue,
                            };
                            event = Some(p.events.len());
                            p.events.push(Event {
                                label,
                                detail: if value == "Y" {
                                    String::new()
                                } else {
                                    value.into()
                                },
                                ..Default::default()
                            });
                        }
                    }
                } else if level == "2"
                    && let Some(i) = event
                {
                    let e = &mut p.events[i];
                    match tag {
                        "DATE" => e.date = swedish_date(value),
                        "PLAC" => e.place = value.into(),
                        "TYPE" => e.detail = value.into(),
                        _ => {}
                    }
                }
            }
            Record::Family(id) if level == "1" => {
                let f = db.families.get_mut(id).unwrap();
                match tag {
                    "HUSB" | "WIFE" => add(&mut f.adults, value),
                    "CHIL" => add(&mut f.children, value),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if db.order.is_empty() {
        return Err("Filen innehåller inga läsbara GEDCOM-personposter.".into());
    }
    for id in &db.order {
        let p = db.people.get_mut(id).unwrap();
        if p.name.is_empty() {
            p.name = "Okänt namn".into();
        }
        p.search = format!("{} {} {}", p.name, p.id, p.years()).to_lowercase();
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
impl Archive {
    pub fn search(&self, query: &str) -> Vec<String> {
        let q = query.to_lowercase();
        let words: Vec<_> = q.split_whitespace().collect();
        self.order
            .iter()
            .filter(|id| words.iter().all(|w| self.people[*id].search.contains(w)))
            .cloned()
            .collect()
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
            } else if kind.is_file() && p.extension().is_some_and(|s| s.eq_ignore_ascii_case("ged"))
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
        archive.people["@I@"].lifespan(NaiveDate::from_ymd_opt(2026, 12, 8).unwrap())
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
        assert_eq!(label("9 DEC 1946", ""), "f. 1946 · 79 år");
        assert_eq!(label("DEC 1946", ""), "f. 1946 · 79–80 år");
        assert_eq!(label("1946", "1 DEAT Y"), "f. 1946");
        assert_eq!(label("1946", "1 BURI"), "f. 1946");
    }
}
