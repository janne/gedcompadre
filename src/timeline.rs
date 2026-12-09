use crate::{archive::Person, disgen::Disgen};
use eframe::egui;
use rusqlite::{Connection, params};

use crate::archive::MONTHS;
#[derive(Default)]
struct Entry {
    title: String,
    date: String,
    order: Option<u32>,
    lines: Vec<String>,
    sources: Vec<String>,
    kind: String,
}
#[derive(Default)]
struct Card {
    events: Vec<Entry>,
    notes: Vec<Entry>,
}
#[derive(Default)]
pub struct Timeline {
    person: String,
    card: Card,
    warning: bool,
}

fn parts_date(raw: &str) -> String {
    if raw == "00000000" {
        return String::new();
    }
    let year = &raw[..4];
    let year = if year == "????" {
        "okänt år".to_owned()
    } else if year.contains('?') {
        format!("{}–{}", year.replace('?', "0"), year.replace('?', "9"))
    } else {
        year.parse::<u32>().unwrap().to_string()
    };
    let month = &raw[4..6];
    let day = &raw[6..8];
    match month
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| MONTHS.get(i))
    {
        Some(m) if day == "00" || day == "??" => format!("{m} {year}"),
        Some(m) => format!("{} {m} {year}", day.trim_start_matches('0')),
        None => year,
    }
}
fn disgen_date(raw: &str) -> (String, Option<u32>) {
    // Disgen stores two search bounds followed by two dates with the original precision.
    let Some(prefix) = raw
        .get(..32)
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit() || b == b'?'))
    else {
        return (raw.into(), None);
    };
    let start = &prefix[16..24];
    let end = &prefix[24..32];
    let order = [start, end]
        .iter()
        .filter(|s| &s[..4] != "????")
        .find_map(|s| s.replace('?', "0").parse::<u32>().ok().filter(|n| *n > 0));
    let a = parts_date(start);
    let b = parts_date(end);
    let kind = &raw[32..];
    let date = match kind {
        "Exact" => a,
        "About" => format!("cirka {a}"),
        "Calculated" => format!("beräknat {a}"),
        "Estimated" => format!("uppskattat {a}"),
        "Before" => format!("före {b}"),
        "After" => format!("efter {a}"),
        "From" => format!("från {a}"),
        "To" => format!("till {b}"),
        "FromTo" => format!("{a} – {b}"),
        "Between" => format!("mellan {a} och {b}"),
        s if s.starts_with("Phrase") => s[6..].to_string(),
        s if s.starts_with("Interpreted") => format!("{a} ({})", &s[11..]),
        _ => raw.to_owned(),
    };
    (date, order)
}
fn ged_order(date: &str) -> Option<u32> {
    let words: Vec<_> = date.split_whitespace().collect();
    let i = words
        .iter()
        .position(|w| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()))?;
    let month = i
        .checked_sub(1)
        .and_then(|j| MONTHS.iter().position(|m| *m == words[j]))
        .map_or(0, |m| m as u32 + 1);
    let day = i
        .checked_sub(2)
        .and_then(|j| words[j].parse::<u32>().ok())
        .filter(|n| *n <= 31 && month > 0)
        .unwrap_or(0);
    Some(words[i].parse::<u32>().ok()? * 10000 + month * 100 + day)
}
fn add(lines: &mut Vec<String>, s: &str) {
    if !s.trim().is_empty() && !lines.iter().any(|v| v == s.trim()) {
        lines.push(s.trim().to_owned());
    }
}
fn sources(db: &Connection, note: i64) -> rusqlite::Result<Vec<String>> {
    let mut q=db.prepare_cached("SELECT COALESCE(NULLIF(s.FullTitle,''),s.ShortTitle,''), COALESCE(c.Reference,''), COALESCE(r.ReferenceText,''), COALESCE(c.Quote,''), COALESCE((SELECT group_concat(cp.Identity, ', ') FROM CitationPages cp WHERE cp.CitationId=c.CitationId),'')
        FROM SourceReferences r LEFT JOIN Citations c ON c.CitationId=r.CitationId
        LEFT JOIN Sources s ON s.SourceId=COALESCE(c.SourceId,r.SourceId)
        WHERE r.ReferringId=? ORDER BY r.SortOrder")?;
    let mut refs = Vec::new();
    let mut rows = q.query([note])?;
    while let Some(row) = rows.next()? {
        let mut lines = Vec::new();
        for i in [0, 1, 2, 4, 3] {
            add(&mut lines, &row.get::<_, String>(i)?);
        }
        if !lines.is_empty() {
            refs.push(lines.join("\n"));
        }
    }
    Ok(refs)
}
fn load_card(data: &Disgen, key: i64) -> rusqlite::Result<Card> {
    let db = &data.db;
    let mut card = Card::default();
    let mut q=db.prepare_cached("SELECT n.NoteId,t.LanguageKey,t.Name,CASE WHEN n.ReplaceNoteName=1 THEN COALESCE(n.NoteName,'') ELSE '' END, COALESCE(n.Date,''), COALESCE(n.NoteText,''), COALESCE(n.Comment,''), n.OwnerId
        FROM Notes n JOIN NoteTypes t ON n.NoteType=t.NoteTypeId
        WHERE (n.OwnerId=?1 OR n.OwnerId IN (SELECT FamilyId FROM Partners WHERE PersonId=?1))
          AND t.LanguageKey NOT IN ('Picture','Multimedia')
        ORDER BY n.SortOrder,n.NoteId")?;
    let mut rows = q.query([key])?;
    while let Some(row) = rows.next()? {
        let note: i64 = row.get(0)?;
        let kind: String = row.get(1)?;
        let name: String = row.get(2)?;
        let custom: String = row.get(3)?;
        let (date, order) = disgen_date(&row.get::<_, String>(4)?);
        let mut entry = Entry {
            title: if custom.is_empty() { name } else { custom },
            date,
            order,
            sources: sources(db, note)?,
            kind,
            ..Entry::default()
        };
        let owner: i64 = row.get(7)?;
        if owner != key {
            let mut partners=db.prepare_cached("SELECT n.Name FROM Partners p JOIN Names n ON p.PersonId=n.PersonId WHERE p.FamilyId=? AND p.PersonId<>? ORDER BY p.PersonId,n.SortOrder,n.NameId")?;
            let names = partners
                .query_map(params![owner, key], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if !names.is_empty() {
                add(&mut entry.lines, &format!("Med {}", names.join(" ")));
            }
        }
        let mut places=db.prepare_cached("SELECT COALESCE(NULLIF(r.PlaceText,''),NULLIF(p.FullName,''),p.ShortName,'') FROM PlaceReferences r LEFT JOIN Places p ON r.PlaceId=p.PlaceId WHERE r.NoteId=? ORDER BY r.SortOrder")?;
        for p in places.query_map([note], |r| r.get::<_, String>(0))? {
            add(&mut entry.lines, &p?);
        }
        add(&mut entry.lines, &row.get::<_, String>(5)?);
        add(&mut entry.lines, &row.get::<_, String>(6)?);
        if matches!(entry.kind.as_str(), "Text" | "ExtraText" | "BookText") {
            card.notes.push(entry);
        } else {
            card.events.push(entry);
        }
    }
    Ok(card)
}
impl Card {
    fn include_gedcom(&mut self, person: &Person) {
        // Pair each exported vital event at most once with its Disgen note.
        let mut used = std::collections::HashSet::new();
        for e in &person.events {
            let kind = match e.label {
                "Födelse" => "Born",
                "Dop" => "Baptized",
                "Död" => "Died",
                "Begravning" => "Buried",
                "Yrke" => "Profession",
                "Bosättning" => "Lived",
                _ => "",
            };
            let matches: Vec<_> = self
                .events
                .iter()
                .enumerate()
                .filter(|(i, n)| !kind.is_empty() && n.kind == kind && !used.contains(i))
                .map(|(i, _)| i)
                .collect();
            let index = matches
                .iter()
                .copied()
                .find(|i| !e.date.is_empty() && self.events[*i].date == e.date)
                .or_else(|| {
                    if matches.len() == 1 {
                        Some(matches[0])
                    } else {
                        None
                    }
                });
            if let Some(i) = index {
                used.insert(i);
                let n = &mut self.events[i];
                if n.date.is_empty() {
                    n.date = e.date.clone();
                    n.order = ged_order(&e.date);
                } else if !e.date.is_empty() && n.date != e.date {
                    add(&mut n.lines, &format!("GEDCOM-datum: {}", e.date));
                }
                add(&mut n.lines, &e.place);
                add(&mut n.lines, &e.detail);
            } else {
                let mut n = Entry {
                    title: e.label.into(),
                    date: e.date.clone(),
                    order: ged_order(&e.date),
                    ..Entry::default()
                };
                add(&mut n.lines, &e.place);
                add(&mut n.lines, &e.detail);
                self.events.push(n);
            }
        }
        self.events.sort_by_key(|e| e.order.unwrap_or(u32::MAX));
    }
}
fn entry_ui(ui: &mut egui::Ui, e: &Entry) {
    if !e.date.is_empty() {
        ui.label(&e.date);
    }
    for line in &e.lines {
        ui.label(line);
    }
    if !e.sources.is_empty() {
        ui.collapsing(format!("Källhänvisningar ({})", e.sources.len()), |ui| {
            for (i, s) in e.sources.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                ui.label(s);
            }
        });
    }
}
impl Timeline {
    pub fn show(&mut self, ui: &mut egui::Ui, data: Option<&Disgen>, p: &Person) {
        if self.person != p.id {
            let result = data
                .and_then(|d| d.keys.get(&p.id).map(|key| load_card(d, *key)))
                .transpose();
            self.warning = result.is_err();
            self.card = result.ok().flatten().unwrap_or_default();
            self.card.include_gedcom(p);
            self.person.clone_from(&p.id);
        }
        crate::heading(ui, "Tidslinje");
        if self.warning {
            ui.label("Disgen-notiserna kunde inte läsas. Visar GEDCOM-uppgifter.");
        }
        if self.card.events.is_empty() {
            ui.small("Inga registrerade livshändelser.");
        }
        let mut undated = false;
        for (i, e) in self.card.events.iter().enumerate() {
            if e.order.is_none() && !undated {
                ui.small("Utan känt sorteringsdatum");
                undated = true;
            }
            ui.push_id((&p.id, "event", i), |ui| {
                ui.add_space(4.);
                ui.label(egui::RichText::new(&e.title).strong().color(crate::INK));
                entry_ui(ui, e);
            });
        }
        if !self.card.notes.is_empty() {
            ui.add_space(8.);
            ui.push_id((&p.id, "notes"), |ui| {
                ui.collapsing(format!("Textnotiser ({})", self.card.notes.len()), |ui| {
                    for (i, n) in self.card.notes.iter().enumerate() {
                        let preview = n
                            .lines
                            .iter()
                            .find(|s| !s.is_empty())
                            .map(|s| s.lines().next().unwrap_or(""))
                            .unwrap_or("");
                        let mut label: String = preview.chars().take(46).collect();
                        if preview.chars().count() > 46 {
                            label.push('…');
                        }
                        if label.is_empty() {
                            label = n.title.clone();
                        }
                        ui.push_id(i, |ui| {
                            ui.collapsing(label, |ui| {
                                ui.small(&n.title);
                                entry_ui(ui, n);
                            })
                        });
                    }
                })
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disgen_dates_with_unknown_digits_use_the_recorded_precision() {
        for (raw, text, key) in [
            (
                "1933010119331231193312??00000000Exact",
                "dec 1933",
                19331200,
            ),
            (
                "1938120?19381231193812??00000000Exact",
                "dec 1938",
                19381200,
            ),
            (
                "160001011699123116??000000000000Exact",
                "1600–1699",
                16000000,
            ),
            (
                "185801019999123118580000????0000Between",
                "mellan 1858 och okänt år",
                18580000,
            ),
        ] {
            assert_eq!(disgen_date(raw), (text.into(), Some(key)));
        }
    }
    #[test]
    fn disgen_dates_keep_precision_and_qualifiers() {
        assert_eq!(
            disgen_date("19460101196812311946000019680000FromTo"),
            ("1946 – 1968".into(), Some(19460000))
        );
        assert_eq!(
            disgen_date("00000000129012310000000012900000Before"),
            ("före 1290".into(), Some(12900000))
        );
        assert_eq!(
            disgen_date("00000000999999990000000000000000Phrasevintertid"),
            ("vintertid".into(), None)
        );
    }
    #[test]
    #[ignore = "kräver det lokala Disgen-arkivet"]
    fn local_timeline_preserves_events_notes_and_references() {
        let path = crate::archive::discover(std::path::Path::new("data"))
            .into_iter()
            .next()
            .unwrap();
        let db = crate::archive::Archive::read(&path).unwrap();
        let data = Disgen::open(&path, &db).unwrap().unwrap();
        let person = &db.people[&db.home];
        let key = data.keys[&person.id];
        let mut card = load_card(&data, key).unwrap();
        let direct_refs:usize=data.db.query_row("SELECT count(*) FROM SourceReferences r JOIN Notes n ON n.NoteId=r.ReferringId JOIN NoteTypes t ON t.NoteTypeId=n.NoteType WHERE n.OwnerId=? AND t.LanguageKey NOT IN ('Picture','Multimedia')",[key],|r|r.get(0)).unwrap();
        assert!(direct_refs > 0);
        assert!(
            card.events
                .iter()
                .chain(&card.notes)
                .map(|e| e.sources.len())
                .sum::<usize>()
                >= direct_refs
        );
        assert!(card.notes.iter().any(|e| !e.lines.is_empty()));
        for kind in ["Married", "Profession", "Lived"] {
            assert!(card.events.iter().any(|e| e.kind == kind));
        }
        card.include_gedcom(person);
        assert_eq!(
            card.events
                .iter()
                .filter(|e| e.kind == "Born" || e.title == "Födelse")
                .count(),
            1
        );
        assert!(
            card.events
                .windows(2)
                .all(|p| p[0].order.unwrap_or(u32::MAX) <= p[1].order.unwrap_or(u32::MAX))
        );
    }
}
