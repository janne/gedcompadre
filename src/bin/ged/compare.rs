use super::{person_json, relatives};
use gedcompadre::archive::{Archive, Person};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

fn name(p: &Person) -> String {
    p.name
        .replace('*', "")
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn birth(p: &Person) -> Option<&str> {
    let mut dates = p.events.iter().filter(|e| e.label == "Födelse");
    let date = dates.next()?.date.as_str();
    let parts: Vec<_> = date.split_whitespace().collect();
    (dates.next().is_none()
        && parts.len() == 3
        && parts[0].parse::<u8>().is_ok()
        && gedcompadre::archive::MONTHS.contains(&parts[1])
        && parts[2].parse::<u16>().is_ok())
    .then_some(date)
}

type Facts = BTreeMap<String, BTreeSet<String>>;

fn facts(p: &Person, db: &Archive) -> Facts {
    let mut out = Facts::new();
    let mut add = |field: String, value: &str| {
        if !value.is_empty() {
            out.entry(field).or_default().insert(value.to_owned());
        }
    };
    add("Namn".into(), &p.name);
    if let Some(sex) = p.sex {
        add("Kön".into(), &sex.to_string());
    }
    for e in &p.events {
        add("Händelsetyper".into(), e.label);
        for (field, value) in [
            ("datum", &e.date),
            ("plats", &e.place),
            ("uppgift", &e.detail),
        ] {
            add(
                format!("{} · {field}", e.label),
                db.notes.get(value).unwrap_or(value),
            );
        }
        for note in &e.notes {
            add(
                format!("{} · notis", e.label),
                db.notes.get(note).unwrap_or(note),
            );
        }
        for c in &e.sources {
            let source = db.sources.get(&c.source).unwrap_or(&c.source);
            let citation = [source.as_str(), &c.page, &c.quote]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            add(format!("{} · källa", e.label), &citation);
        }
    }
    out
}

// A breadth-first search stops at the first person also present in the base.
fn nearest_connection(
    other: &Archive,
    start: &Person,
    matched: &HashMap<&str, &str>,
    base: &Archive,
) -> Option<Value> {
    let (id, steps) = super::research::shortest_path(other, start, |id| matched.contains_key(id))?;
    Some(json!({"base_person":person_json(&base.people[matched[id]]),"steps":steps}))
}

pub fn compare(base: &Archive, other: &Archive) -> Value {
    let mut names: HashMap<String, Vec<&str>> = HashMap::new();
    for id in &base.order {
        names.entry(name(&base.people[id])).or_default().push(id);
    }
    let mut other_names = HashMap::new();
    for id in &other.order {
        *other_names.entry(name(&other.people[id])).or_insert(0usize) += 1;
    }
    // Reserve ID + name pairs first, so a renumbered record cannot claim their counterpart.
    let mut matched = HashMap::new();
    for id in &other.order {
        let n = name(&other.people[id]);
        if n != "okänt namn" && base.people.get(id).is_some_and(|p| name(p) == n) {
            matched.insert(id.as_str(), id.as_str());
        }
    }
    let mut used: HashSet<_> = matched.values().copied().collect();
    let mut possible = HashSet::new();
    let mut uncertain = Vec::new();
    let mut new_ids = Vec::new();
    for id in &other.order {
        if matched.contains_key(id.as_str()) {
            continue;
        }
        let p = &other.people[id];
        let n = name(p);
        let mut candidates = names
            .get(&n)
            .filter(|_| n != "okänt namn")
            .cloned()
            .unwrap_or_default();
        if let [candidate] = candidates.as_slice()
            && other_names[&n] == 1
            && !used.contains(candidate)
            && !base.people.contains_key(id)
            && birth(p).is_some()
            && birth(p) == birth(&base.people[*candidate])
        {
            used.insert(*candidate);
            matched.insert(id, *candidate);
            continue;
        }
        if base.people.contains_key(id) && !candidates.contains(&id.as_str()) {
            candidates.push(id);
        }
        if candidates.is_empty() {
            new_ids.push(id);
        } else {
            possible.extend(candidates.iter().copied());
            uncertain.push(json!({"person": person_json(p), "base_candidates": candidates.iter().map(|c| person_json(&base.people[*c])).collect::<Vec<_>>()}));
        }
    }
    let added: Vec<_> = new_ids.iter().map(|id| {
        let p = &other.people[*id];
        let connections: Vec<_> = relatives(other, p).filter_map(|(family, role, relative)| {
            Some(json!({"family":family.trim_matches('@'), "role":role, "base_person":person_json(&base.people[*matched.get(relative.id.as_str())?])}))
        }).collect();
        json!({"person":person_json(p), "connections":connections, "nearest_connection":nearest_connection(other,p,&matched,base)})
    }).collect();
    let only_base: Vec<_> = base
        .order
        .iter()
        .filter(|id| !used.contains(id.as_str()) && !possible.contains(id.as_str()))
        .map(|id| person_json(&base.people[id]))
        .collect();
    let mut changes = Vec::new();
    for id in &other.order {
        let Some(old_id) = matched.get(id.as_str()) else {
            continue;
        };
        let p = &other.people[id];
        let old = &base.people[*old_id];
        let before = facts(old, base);
        let after = facts(p, other);
        let empty = BTreeSet::new();
        let mut fields = Vec::new();
        for key in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
            let left = before.get(key).unwrap_or(&empty);
            let right = after.get(key).unwrap_or(&empty);
            if left == right {
                continue;
            }
            let status = if left.is_subset(right) {
                "complement"
            } else if right.is_subset(left) {
                "missing_in_other"
            } else if [
                "Födelse · datum",
                "Födelse · plats",
                "Död · datum",
                "Död · plats",
                "Kön",
            ]
            .contains(&key.as_str())
                && left.is_disjoint(right)
            {
                "conflict"
            } else {
                "different"
            };
            fields.push(json!({"field":key,"status":status,"base":left,"other":right}));
        }
        let before_links: BTreeSet<_> = relatives(base, old)
            .map(|(_, role, r)| (role, r.id.as_str()))
            .collect();
        let after_links: BTreeSet<_> = relatives(other, p)
            .filter_map(|(_, role, r)| Some((role, *matched.get(r.id.as_str())?)))
            .collect();
        let added_links: Vec<_> = after_links
            .difference(&before_links)
            .map(|(role, id)| json!({"role":role,"base_person":person_json(&base.people[*id])}))
            .collect();
        let missing_links: Vec<_> = before_links
            .difference(&after_links)
            .filter(|(_, id)| used.contains(id))
            .map(|(role, id)| json!({"role":role,"base_person":person_json(&base.people[*id])}))
            .collect();
        if !fields.is_empty() || !added_links.is_empty() || !missing_links.is_empty() {
            changes.push(json!({"person":person_json(p),"base_id":old.id.trim_matches('@'),"fields":fields,"added_links":added_links,"missing_links":missing_links}));
        }
    }
    json!({"base_people":base.people.len(),"other_people":other.people.len(),"matched":matched.len(),"only_other":added,"only_base":only_base,"uncertain":uncertain,"changes":changes})
}

pub fn print(report: &Value) {
    let list = |key: &str| report[key].as_array().unwrap();
    let label = |p: &Value| {
        format!(
            "{} {}",
            p["id"].as_str().unwrap(),
            p["name"].as_str().unwrap()
        )
    };
    println!(
        "Personer: {} → {}. Matchade: {}.",
        report["base_people"], report["other_people"], report["matched"]
    );
    for (key, heading) in [
        ("only_other", "Bara i andra arkivet"),
        ("only_base", "Bara i basarkivet"),
        ("uncertain", "Osäkra matchningar"),
        ("changes", "Ändrade matchade personer"),
    ] {
        println!("\n{heading} ({})", list(key).len());
        for item in list(key) {
            if key == "only_base" {
                println!("{}", label(item));
                continue;
            }
            println!("{}", label(&item["person"]));
            if let Some(steps) = item["nearest_connection"]["steps"].as_array()
                && steps.len() > 1
            {
                let route = steps
                    .iter()
                    .map(|s| format!("{} {}", s["role"].as_str().unwrap(), label(&s["person"])))
                    .collect::<Vec<_>>()
                    .join(" → ");
                println!("  Väg till basträdet: {route}");
            }
            if let Some(candidates) = item["base_candidates"].as_array() {
                for c in candidates {
                    println!("  Möjlig motsvarighet: {}", label(c));
                }
            }
            for (field, title) in [
                ("connections", "Koppling"),
                ("added_links", "Tillkommen relation"),
                ("missing_links", "Saknad relation"),
            ] {
                if let Some(links) = item[field].as_array() {
                    for link in links {
                        println!(
                            "  {title}: {} {}",
                            link["role"].as_str().unwrap(),
                            label(&link["base_person"])
                        );
                    }
                }
            }
            if let Some(fields) = item["fields"].as_array() {
                for f in fields {
                    let status = match f["status"].as_str() {
                        Some("conflict") => "Konflikt",
                        Some("complement") => "Komplettering",
                        Some("missing_in_other") => "Saknas helt eller delvis",
                        _ => "Skillnad",
                    };
                    println!(
                        "  {status}: {} · {} → {}",
                        f["field"].as_str().unwrap(),
                        f["base"],
                        f["other"]
                    );
                }
            }
        }
    }
}
