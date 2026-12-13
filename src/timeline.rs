use crate::archive::MONTHS;
use crate::archive::{Archive, Event, Person};
use eframe::egui;
#[derive(Default, Debug)]
struct Entry {
    title: String,
    date: String,
    order: Option<u32>,
    /// The place, with a map link when its coordinates are known.
    place: Option<(String, Option<String>)>,
    lines: Vec<String>,
    /// Each citation's text and a link to the page at an archive service.
    sources: Vec<(String, Option<String>)>,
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
impl Card {
    fn from_gedcom(db: &Archive, person: &Person) -> Self {
        let mut card = Card::default();
        for event in &person.events {
            card.include(db, event, None);
        }
        for family in person
            .households
            .iter()
            .filter_map(|id| db.families.get(id))
        {
            let partners = family
                .adults
                .iter()
                .filter(|id| *id != &person.id)
                .filter_map(|id| db.people.get(id))
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            for event in &family.events {
                card.include(db, event, Some(&partners));
            }
        }
        card.events.sort_by_key(|e| e.order.unwrap_or(u32::MAX));
        card
    }
    fn include(&mut self, db: &Archive, event: &Event, partners: Option<&str>) {
        let is_note = event.label == "Textnotis";
        let mut entry = Entry {
            title: if !event.kind.is_empty() {
                event.kind.clone()
            } else if is_note && partners.is_some() {
                "Familjenotis".into()
            } else {
                event.label.into()
            },
            date: event.date.clone(),
            order: ged_order(&event.date),
            ..Default::default()
        };
        if !event.place.trim().is_empty() {
            let link = event.map.map(|(lat, lon)| {
                format!("https://www.google.com/maps/search/?api=1&query={lat},{lon}")
            });
            entry.place = Some((event.place.trim().to_owned(), link));
        }
        let detail = if is_note {
            db.notes.get(&event.detail).unwrap_or(&event.detail)
        } else {
            &event.detail
        };
        add(&mut entry.lines, detail);
        for note in &event.notes {
            add(&mut entry.lines, db.notes.get(note).unwrap_or(note));
        }
        if let Some(name) = partners.filter(|s| !s.is_empty()) {
            add(&mut entry.lines, &format!("Med {name}"));
        }
        for c in &event.sources {
            let mut lines = Vec::new();
            add(&mut lines, db.sources.get(&c.source).unwrap_or(&c.source));
            add(&mut lines, &c.page);
            add(&mut lines, &c.quote);
            let link = c.image.as_ref().and_then(|i| i.url());
            if !lines.is_empty() || link.is_some() {
                entry.sources.push((lines.join("\n"), link));
            }
        }
        if is_note {
            self.notes.push(entry);
        } else {
            self.events.push(entry);
        }
    }
}
fn entry_ui(ui: &mut egui::Ui, e: &Entry) {
    if !e.date.is_empty() {
        ui.label(&e.date);
    }
    match &e.place {
        Some((place, Some(link))) => {
            ui.hyperlink_to(place, link)
                .on_hover_text("Visa platsen i Google Maps");
        }
        Some((place, None)) => {
            ui.label(place);
        }
        None => {}
    }
    for line in &e.lines {
        ui.label(line);
    }
    if !e.sources.is_empty() {
        ui.collapsing(format!("Källhänvisningar ({})", e.sources.len()), |ui| {
            for (i, (s, link)) in e.sources.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                if !s.is_empty() {
                    ui.label(s);
                }
                if let Some(link) = link {
                    let service = if link.contains("arkivdigital") {
                        "ArkivDigital"
                    } else {
                        "Riksarkivet"
                    };
                    ui.hyperlink_to(format!("Visa bilden hos {service}"), link)
                        .on_hover_text(link);
                }
            }
        });
    }
}
/// A header that is cut with "…" to fit the panel. Collapsing headers never
/// wrap, so a long one would make the side panel wider than it was dragged.
fn one_line(ui: &egui::Ui, text: &str) -> egui::WidgetText {
    let width = ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x;
    egui::WidgetText::from(text)
        .into_galley_impl(
            ui.ctx(),
            ui.style(),
            egui::text::TextWrapping::truncate_at_width(width.max(40.)),
            egui::TextStyle::Button.into(),
            egui::Align::Center,
        )
        .into()
}
impl Timeline {
    pub fn show(&mut self, ui: &mut egui::Ui, db: &Archive, p: &Person) {
        if self.person != p.id {
            self.card = Card::from_gedcom(db, p);
            self.person.clone_from(&p.id);
        }
        // The card opens short: the main facts, then the whole timeline
        // folded away with the notes. Baptism and burial stand in for a
        // missing birth or death.
        let has = |label: &str| self.card.events.iter().any(|e| e.title == label);
        let mut main = vec!["Födelse", "Vigsel", "Död", "Yrke"];
        if !has("Födelse") {
            main.push("Dop");
        }
        if !has("Död") {
            main.push("Begravning");
        }
        let facts: Vec<_> = self
            .card
            .events
            .iter()
            .enumerate()
            .filter(|(_, e)| main.contains(&e.title.as_str()))
            .collect();
        ui.add_space(6.);
        for (i, e) in &facts {
            ui.push_id((&p.id, "fact", i), |ui| {
                ui.add_space(4.);
                ui.label(egui::RichText::new(&e.title).strong().color(crate::INK));
                entry_ui(ui, e);
            });
        }
        if self.card.events.is_empty() {
            ui.small("Inga registrerade livshändelser.");
        } else {
            ui.add_space(8.);
            // A fixed id keeps the timeline open or closed from person to person.
            egui::CollapsingHeader::new(format!("Tidslinje ({})", self.card.events.len()))
                .id_salt("tidslinje")
                .show(ui, |ui| {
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
                        // Disgen's note types other than plain text lead the line.
                        let typed = !matches!(n.title.as_str(), "Textnotis" | "Familjenotis");
                        let label = match (preview.is_empty(), typed) {
                            (true, _) => n.title.clone(),
                            (false, true) => format!("{}: {preview}", n.title),
                            (false, false) => preview.to_owned(),
                        };
                        let label = one_line(ui, &label);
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
    fn both_partners_see_the_marriage_and_its_own_citation() {
        let input = "0 @A@ INDI\n1 NAME Ada\n1 NOTE Första\n2 CONC  raden.\n2 CONT\n2 CONT Nytt stycke.\n2 SOUR Bok\n3 CONC en\n0 @B@ INDI\n1 NAME Bo\n0 @F@ FAM\n1 HUSB @B@\n1 WIFE @A@\n1 NOTE @N@\n1 MARR\n2 DATE 8 JUN 1900\n2 PLAC Lund\n2 SOUR @S@\n3 PAGE s. 8\n3 DATA\n4 TEXT Citat\n0 @S@ SOUR\n1 ABBR Kyrkbok\n0 @N@ NOTE Delad text";
        let db = crate::archive::parse(input).unwrap();
        for (id, partner) in [("@A@", "Bo"), ("@B@", "Ada")] {
            let card = Card::from_gedcom(&db, &db.people[id]);
            assert_eq!(card.events.len(), 1);
            let e = &card.events[0];
            assert_eq!((&e.title[..], &e.date[..]), ("Vigsel", "8 juni 1900"));
            assert!(e.lines.contains(&format!("Med {partner}")));
            assert_eq!(e.place, Some(("Lund".into(), None)));
            assert_eq!(e.sources, [("Kyrkbok\ns. 8\nCitat".into(), None)]);
            assert!(
                card.notes
                    .iter()
                    .any(|n| n.title == "Familjenotis" && n.lines[0] == "Delad text")
            );
            if id == "@A@" {
                assert_eq!(card.notes[0].lines[0], "Första raden.\n\nNytt stycke.");
                assert_eq!(card.notes[0].sources, [("Boken".into(), None)]);
            }
        }
    }
    #[test]
    fn links_places_to_the_map_and_citations_to_archive_pictures() {
        let input = "0 @A@ INDI\n1 NAME Ada\n1 BIRT\n2 PLAC Möklinta (U)\n3 _PLACE @P1@\n\
            2 SOUR @S@\n3 PAGE Bild 24\n3 _IMAGE v94676.b24.s20\n4 TYPE ArkivDigital\n\
            1 DEAT\n2 PLAC Malmö\n3 MAP\n4 LATI N55.6\n4 LONG E13.0\n\
            1 NOTE Denna gren från Dis\n2 _TYPE Referens\n\
            0 @S@ SOUR\n1 TITL Dopbok\n0 @P1@ _PLACE\n1 NAME Möklinta\n1 MAP\n2 LATI N60.08\n2 LONG E16.54\n";
        let db = crate::archive::parse(input).unwrap();
        let card = Card::from_gedcom(&db, &db.people["@A@"]);
        let place = |i: usize| card.events[i].place.clone().unwrap();
        assert_eq!(
            place(0),
            (
                "Möklinta (U)".into(),
                Some("https://www.google.com/maps/search/?api=1&query=60.08,16.54".into())
            )
        );
        assert_eq!(
            place(1).1.as_deref(),
            Some("https://www.google.com/maps/search/?api=1&query=55.6,13")
        );
        assert_eq!(
            card.events[0].sources,
            [(
                "Dopbok\nBild 24".into(),
                Some("https://www.arkivdigital.se/aid/show/v94676.b24.s20".into())
            )]
        );
        assert_eq!(card.notes[0].title, "Referens");
    }
}
