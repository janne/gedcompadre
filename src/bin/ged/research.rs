use super::{person_json, relatives};
use gedcompadre::archive::{Archive, Person};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

pub struct Ancestor<'a> {
    pub person: &'a Person,
    pub pedigrees: Vec<&'a str>,
    pub path: Vec<&'a str>,
}

pub fn ancestors<'a>(
    db: &'a Archive,
    root: &'a Person,
    depth: usize,
    filter: Option<&str>,
) -> Vec<Ancestor<'a>> {
    let mut result = Vec::new();
    let mut seen = HashSet::from([root.id.as_str()]);
    let mut queue = VecDeque::from([(root, vec![root.id.trim_matches('@')], Vec::new())]);
    while let Some((child, path, kinds)) = queue.pop_front() {
        let generation = path.len();
        if generation > depth {
            continue;
        }
        let mut parents: Vec<_> = child
            .origins
            .iter()
            .filter(|fid| filter.is_none_or(|k| child.pedigree(fid) == k))
            .flat_map(|fid| {
                db.families[fid]
                    .adults
                    .iter()
                    .filter_map(move |id| db.people.get(id).map(|p| (p, child.pedigree(fid))))
            })
            .collect();
        parents.sort_by_key(|(p, kind)| (&p.id, *kind));
        for (parent, kind) in parents {
            if !seen.insert(&parent.id) {
                continue;
            }
            let mut lineage = path.clone();
            lineage.push(parent.id.trim_matches('@'));
            let mut pedigrees = kinds.clone();
            pedigrees.push(kind);
            if generation < depth {
                queue.push_back((parent, lineage.clone(), pedigrees.clone()));
            }
            result.push(Ancestor {
                person: parent,
                pedigrees,
                path: lineage,
            });
        }
    }
    result
}

pub fn descendants<'a>(
    db: &'a Archive,
    args: &[String],
    partners: bool,
    without_death: bool,
    without_burial: bool,
    filter: Option<&str>,
) -> Result<Vec<(&'a Person, &'static str)>, String> {
    let get = |s: &str| {
        db.people
            .get(&super::edit::id(s)?)
            .ok_or_else(|| format!("Okänt person-ID {s}"))
    };
    let root = get(&args[0])?;
    let partner = args.get(1).map(|s| get(s)).transpose()?;
    if partner.is_some_and(|p| p.id == root.id) {
        return Err("Ange två olika personer.".into());
    }
    let mut visited = HashSet::from([root.id.as_str()]);
    if let Some(p) = partner {
        visited.insert(&p.id);
    }
    let families: Vec<_> = root
        .households
        .iter()
        .filter(|fid| partner.is_none_or(|p| db.families[*fid].adults.contains(&p.id)))
        .collect();
    if partner.is_some() && families.is_empty() {
        return Err("Personerna saknar en gemensam registrerad familj.".into());
    }
    let mut queue: VecDeque<_> = families
        .into_iter()
        .flat_map(|fid| db.families[fid].children.iter().map(move |id| (fid, id)))
        .collect();
    let mut roles = HashMap::new();
    while let Some((fid, id)) = queue.pop_front() {
        let Some(p) = db.people.get(id) else {
            continue;
        };
        if !filter.is_none_or(|k| p.pedigree(fid) == k) || !visited.insert(id) {
            continue;
        }
        roles.insert(id, "ättling");
        for fid in &p.households {
            let f = &db.families[fid];
            queue.extend(f.children.iter().map(|id| (fid, id)));
            if partners {
                for adult in &f.adults {
                    if adult != &root.id && partner.is_none_or(|p| adult != &p.id) {
                        roles.entry(adult).or_insert("partner");
                    }
                }
            }
        }
    }
    Ok(db
        .order
        .iter()
        .filter_map(|id| {
            let p = &db.people[id];
            let role = *roles.get(id)?;
            ((!without_death || !p.death_recorded) && (!without_burial || !p.burial_recorded))
                .then_some((p, role))
        })
        .collect())
}

pub fn relation(db: &Archive, start: &Person, end: &Person) -> Value {
    let path = shortest_path(db, start, |id| id == end.id).map(|(_, steps)| steps);
    let label = path.as_deref().map(|steps| relationship_label(db, steps));
    json!({"from":person_json(start),"to":person_json(end),"relationship":label,"steps":path})
}

// Describe the reported path, including any partner links it passes through.
fn relationship_label(db: &Archive, steps: &[Value]) -> String {
    let roles: Vec<_> = steps.iter().map(|s| s["role"].as_str().unwrap()).collect();
    let terms: Vec<_> = steps
        .iter()
        .zip(&roles)
        .map(|(step, role)| {
            let id = step["person"]["id"].as_str().unwrap();
            let sex = db.people[&format!("@{id}@")].sex;
            match (*role, sex) {
                ("Förälder", Some('F')) => "mor",
                ("Förälder", Some('M')) => "far",
                ("Syskon", Some('F')) => "syster",
                ("Syskon", Some('M')) => "bror",
                ("Barn", Some('F')) => "dotter",
                ("Barn", Some('M')) => "son",
                ("Förälder", _) => "förälder",
                ("Syskon", _) => "syskon",
                ("Barn", _) => "barn",
                _ => "partner",
            }
        })
        .collect();
    match roles.as_slice() {
        [] => "samma person".into(),
        ["Förälder", "Syskon", "Barn"] => "kusin".into(),
        ["Förälder", "Förälder", "Syskon", "Barn", "Barn"] => "syssling".into(),
        ["Förälder", "Förälder"] if terms.iter().all(|t| matches!(*t, "mor" | "far")) => {
            terms.concat()
        }
        ["Förälder", "Syskon"] => match terms.as_slice() {
            ["mor", "bror"] => "morbror".into(),
            ["mor", "syster"] => "moster".into(),
            ["far", "bror"] => "farbror".into(),
            ["far", "syster"] => "faster".into(),
            _ => terms.join("s "),
        },
        _ => terms.join("s "),
    }
}

pub fn shortest_path<'a>(
    db: &'a Archive,
    start: &'a Person,
    goal: impl Fn(&str) -> bool,
) -> Option<(&'a str, Vec<Value>)> {
    let mut previous = HashMap::new();
    let mut seen = HashSet::from([start.id.as_str()]);
    let mut queue = VecDeque::from([start.id.as_str()]);
    while let Some(id) = queue.pop_front() {
        if goal(id) {
            let mut steps = Vec::new();
            let mut current = id;
            while let Some(&(parent, family, role)) = previous.get(current) {
                steps.push(super::relative_json(
                    &db.people[parent],
                    family,
                    role,
                    &db.people[current],
                ));
                current = parent;
            }
            steps.reverse();
            return Some((id, steps));
        }
        let mut neighbors: Vec<_> = relatives(db, &db.people[id]).collect();
        neighbors.sort_by_key(|(f, role, r)| (*f, *role, r.id.as_str()));
        for (f, role, r) in neighbors {
            if seen.insert(&r.id) {
                previous.insert(r.id.as_str(), (id, f, role));
                queue.push_back(&r.id);
            }
        }
    }
    None
}

pub fn duplicates(db: &Archive) -> Value {
    let mut buckets: BTreeMap<(String, String), Vec<&str>> = BTreeMap::new();
    for id in &db.order {
        let p = &db.people[id];
        let name = p.name.to_lowercase().replace('*', "");
        let parts: Vec<_> = name.split_whitespace().collect();
        if parts.len() < 2 || name == "okänt namn" || name.contains("<privat>") {
            continue;
        }
        let key = format!("{} {}", parts[0], parts.last().unwrap());
        let mut clues = BTreeSet::new();
        if let Some(b) = p
            .events
            .iter()
            .find(|e| e.label == "Födelse" && !e.date.is_empty())
        {
            clues.insert(format!("Födelsedatum {}", b.date));
        }
        for (_, role, r) in relatives(db, p).filter(|(_, role, _)| *role != "Syskon") {
            clues.insert(format!("{role} {}", r.id.trim_matches('@')));
        }
        for clue in clues {
            buckets.entry((key.clone(), clue)).or_default().push(id);
        }
    }
    let mut pairs = BTreeMap::<(&str, &str), Vec<String>>::new();
    // Pairs marked in Disgen as different people (_NODUP) are left out.
    let marked = |a: &str, b: &str| {
        db.people[a].not_duplicates.iter().any(|x| x == b)
            || db.people[b].not_duplicates.iter().any(|x| x == a)
    };
    let mut not_duplicates = BTreeSet::new();
    for ((_, clue), ids) in buckets {
        for (i, &a) in ids.iter().enumerate() {
            for &b in &ids[i + 1..] {
                if marked(a, b) {
                    not_duplicates.insert((a, b));
                    continue;
                }
                pairs.entry((a, b)).or_default().push(clue.clone());
            }
        }
    }
    let candidates:Vec<_>=pairs.into_iter().map(|((a,b),evidence)| {
        let a=&db.people[a]; let b=&db.people[b];
        let mut differences=Vec::new();
        for field in ["Födelse","Död"] {
            let dates=|p:&Person|p.events.iter().filter(|e|e.label==field && !e.date.is_empty()).map(|e|e.date.clone()).collect::<BTreeSet<_>>();
            let left=dates(a); let right=dates(b);
            if !left.is_empty() && !right.is_empty() && left!=right { differences.push(json!({"field":field,"left":left,"right":right})); }
        }
        if a.sex.is_some() && b.sex.is_some() && a.sex!=b.sex {differences.push(json!({"field":"Kön","left":a.sex,"right":b.sex}));}
        json!({"left":person_json(a),"right":person_json(b),"evidence":evidence,"differences":differences})
    }).collect();
    json!({"count":candidates.len(),"candidates":candidates,"marked_not_duplicates":not_duplicates.len()})
}

// Inspect links before the display parser normalizes missing and repeated family links.
pub fn check(raw: &str, db: &Archive) -> Value {
    let mut records = HashMap::new();
    let mut current = "";
    let mut links = Vec::new();
    let mut issues = BTreeSet::new();
    for line in raw.trim_start_matches('\u{feff}').lines() {
        let mut words = line.split_whitespace();
        let (Some(level), Some(tag), Some(value)) = (words.next(), words.next(), words.next())
        else {
            if line.starts_with("0 ") {
                current = "";
            }
            continue;
        };
        if level == "0" {
            current = tag;
            if tag.starts_with('@') && records.insert(tag, value).is_some() {
                issues.insert(format!("Dubbelt post-ID {tag}"));
            }
        } else if level == "1" && matches!(tag, "FAMC" | "FAMS" | "HUSB" | "WIFE" | "CHIL") {
            links.push((current, tag, value));
        }
    }
    let mut seen = HashSet::new();
    for (from, tag, to) in links {
        let expected = if matches!(tag, "FAMC" | "FAMS") {
            "FAM"
        } else {
            "INDI"
        };
        if records.get(to) != Some(&expected) {
            issues.insert(format!("{from} {tag} {to}: saknad eller felaktig målpost"));
        }
        if !seen.insert((from, tag, to)) {
            issues.insert(format!("{from} {tag} {to}: upprepad länk"));
        }
    }
    for &(from, tag, to) in &seen {
        if tag == "HUSB" && seen.contains(&(from, "WIFE", to)) {
            issues.insert(format!("{from}: {to} står som båda partnerna"));
        }
    }
    let mut states = HashMap::new();
    for root in &db.order {
        let mut stack = vec![(root.as_str(), false)];
        while let Some((id, exit)) = stack.pop() {
            if exit {
                states.insert(id, 2);
                continue;
            }
            if states.contains_key(id) {
                continue;
            }
            states.insert(id, 1);
            stack.push((id, true));
            for fid in &db.people[id].households {
                for child in &db.families[fid].children {
                    match states.get(child.as_str()) {
                        Some(1) => {
                            issues.insert(format!("Ancykel: {id} → {child} ({fid})"));
                        }
                        None if db.people.contains_key(child) => stack.push((child, false)),
                        _ => (),
                    }
                }
            }
        }
    }
    let mut visited = HashSet::new();
    let mut visited_families = HashSet::new();
    let mut components = Vec::new();
    for root in &db.order {
        if !visited.insert(root) {
            continue;
        }
        let mut todo = vec![root];
        let mut count = 0;
        let mut examples = Vec::new();
        while let Some(id) = todo.pop() {
            count += 1;
            if examples.len() < 3 {
                examples.push(id.trim_matches('@'));
            }
            let p = &db.people[id];
            for fid in p.households.iter().chain(&p.origins) {
                if !visited_families.insert(fid) {
                    continue;
                }
                let f = &db.families[fid];
                for member in f.adults.iter().chain(&f.children) {
                    if db.people.contains_key(member) && visited.insert(member) {
                        todo.push(member);
                    }
                }
            }
        }
        components.push(json!({"people":count,"examples":examples}));
    }
    components.sort_by_key(|v| std::cmp::Reverse(v["people"].as_u64()));
    json!({"issues":issues,"components":components})
}

pub fn print(command: &str, value: &Value) {
    let label = |p: &Value| {
        format!(
            "{} {}",
            p["id"].as_str().unwrap(),
            p["name"].as_str().unwrap()
        )
    };
    match command {
        "relation" => {
            println!("{}", label(&value["from"]));
            if let Some(term) = value["relationship"].as_str() {
                println!("Relation: {term}");
            }
            if let Some(steps) = value["steps"].as_array() {
                for step in steps {
                    println!(
                        "  → {}: {} ({}){}",
                        step["role"].as_str().unwrap(),
                        label(&step["person"]),
                        step["family"].as_str().unwrap(),
                        super::pedigree_suffix(step)
                    );
                }
            } else {
                println!("Ingen känd väg till {}.", label(&value["to"]));
            }
        }
        "duplicates" => {
            println!("{} kandidatpar", value["count"]);
            let marked = value["marked_not_duplicates"].as_u64().unwrap_or(0);
            if marked > 0 {
                println!("{marked} par som Disgen markerat som olika personer är borttagna");
            }
            for pair in value["candidates"].as_array().unwrap() {
                println!("{} ↔ {}", label(&pair["left"]), label(&pair["right"]));
                println!("  Gemensamt: {}", pair["evidence"]);
                if pair["differences"]
                    .as_array()
                    .is_some_and(|v| !v.is_empty())
                {
                    println!("  Avvikelser: {}", pair["differences"]);
                }
            }
        }
        _ => {
            println!("{} anmärkningar", value["issues"].as_array().unwrap().len());
            for issue in value["issues"].as_array().unwrap() {
                println!("{}", issue.as_str().unwrap());
            }
            for c in value["components"].as_array().unwrap() {
                println!(
                    "Grupp med {} personer, exempel {}",
                    c["people"], c["examples"]
                );
            }
        }
    }
}
