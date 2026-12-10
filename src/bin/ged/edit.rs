use super::document::{Document, Result, blocks, fields, header, rewrite};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub struct Edit {
    pub preview: Value,
    pub media: BTreeMap<String, Vec<u8>>,
}
pub fn id(s: &str) -> Result<String> {
    let s = s
        .strip_prefix('@')
        .and_then(|s| s.strip_suffix('@'))
        .unwrap_or(s);
    if s.is_empty() || s.contains('@') || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Ogiltigt GEDCOM-ID.".into());
    }
    Ok(format!("@{s}@"))
}
fn person(doc: &Document, id: &str) -> Result<usize> {
    let i = doc.index(id)?;
    if header(&doc.records[i]).1 != "INDI" {
        return Err(format!("{id} är ingen person."));
    }
    Ok(i)
}
fn add_fields(record: &mut String, groups: impl IntoIterator<Item = String>) {
    let mut existing: BTreeSet<_> = blocks(record).into_iter().collect();
    for group in groups {
        if existing.insert(group.clone()) {
            record.push_str(&group);
        }
    }
}
/// Copy fields into an existing person. RIN and CHAN describe the record they came from,
/// and SEX and RESN occur at most once, so those are kept from the existing person.
fn add_person_fields(
    record: &mut String,
    groups: impl IntoIterator<Item = String>,
    not_copied: &mut Vec<String>,
) {
    let tag = |group: &str| fields(group.lines().next().unwrap_or("")).1.to_owned();
    let present: BTreeSet<_> = blocks(record).iter().skip(1).map(|g| tag(g)).collect();
    let kept: Vec<_> = groups
        .into_iter()
        .filter(|group| {
            let t = tag(group);
            let skip = matches!(t.as_str(), "RIN" | "CHAN")
                || matches!(t.as_str(), "SEX" | "RESN") && present.contains(&t);
            if skip && !blocks(record).contains(group) {
                not_copied.push(group.lines().next().unwrap().trim().to_owned());
            }
            !skip
        })
        .collect();
    add_fields(record, kept);
}
/// The record's content without its own ID, used to recognize identical sources and notes.
fn content_key(record: &str) -> String {
    let (_, value) = header(record);
    let rest = record.split_once('\n').map_or("", |(_, rest)| rest);
    format!("{value}\n{rest}")
}
fn collapse_links(record: &str) -> String {
    let mut out = Vec::<String>::new();
    let mut links = HashMap::<String, usize>::new();
    for group in blocks(record) {
        let line = group.lines().next().unwrap();
        let (_, tag, _) = fields(line);
        if matches!(tag, "CHIL" | "WIFE" | "HUSB" | "FAMC" | "FAMS") {
            if let Some(&i) = links.get(line) {
                let sub = group.split_once('\n').unwrap().1;
                if !out[i].ends_with(sub) {
                    out[i].push_str(sub);
                }
                continue;
            }
            links.insert(line.to_owned(), out.len());
        }
        out.push(group);
    }
    out.concat()
}
fn fresh(used: &mut BTreeSet<String>, stem: &str) -> String {
    for i in 1.. {
        let candidate = format!("@{stem}{i}@");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}
fn attach(doc: &mut Document, p: &str, family: &str, role: &str) -> Result<()> {
    let (parent_tag, person_tag) = match role {
        "child" => ("CHIL", "FAMC"),
        "husband" => ("HUSB", "FAMS"),
        "wife" => ("WIFE", "FAMS"),
        _ => return Err("Familjerollen ska vara child, husband eller wife.".into()),
    };
    let f = doc.index(family)?;
    if header(&doc.records[f]).1 != "FAM" {
        return Err(format!("{family} är ingen familj."));
    }
    for line in doc.records[f].lines() {
        let (level, t, v) = fields(line);
        if level != "1" {
            continue;
        }
        if (parent_tag != "CHIL" && t == parent_tag && v != p)
            || (matches!(t, "CHIL" | "HUSB" | "WIFE") && t != parent_tag && v == p)
        {
            return Err(format!("Familjerollen krockar i {family}."));
        }
    }
    let i = person(doc, p)?;
    add_fields(&mut doc.records[f], [format!("1 {parent_tag} {p}\n")]);
    add_fields(&mut doc.records[i], [format!("1 {person_tag} {family}\n")]);
    Ok(())
}

pub fn perform(
    doc: &mut Document,
    mut donor: Option<&mut Document>,
    op: &str,
    args: &[String],
    family: Option<(&str, &str)>,
    into: Option<&str>,
    selected: Option<&str>,
) -> Result<Edit> {
    if selected.is_some() && (op != "import" || into.is_none()) {
        return Err("--fields används med import --into.".into());
    }
    let mut requested: BTreeSet<_> = selected.into_iter().flat_map(|s| s.split(',')).collect();
    let allowed = requested.clone();
    let before = doc.records.clone();
    let mut extras = BTreeMap::new();
    let mut omitted = Vec::new();
    let mut not_copied = Vec::new();
    let mut reused = BTreeMap::new();
    let mut used = doc.ids();
    let target = match (op, args) {
        ("add-person", [name]) => {
            if name.trim().is_empty() || name.chars().any(char::is_control) {
                return Err("Ange ett namn på en rad.".into());
            }
            let p = fresh(&mut used, "GEDI");
            doc.insert(format!("0 {p} INDI\n1 NAME {name}\n"));
            p
        }
        ("merge-person", [keep, remove]) => {
            let keep = id(keep)?;
            let remove = id(remove)?;
            if keep == remove {
                return Err("Välj två olika personer.".into());
            }
            let k = person(doc, &keep)?;
            let r = person(doc, &remove)?;
            let groups = blocks(&doc.records[r]);
            add_person_fields(
                &mut doc.records[k],
                groups.into_iter().skip(1),
                &mut not_copied,
            );
            doc.records.remove(r);
            for rec in &mut doc.records {
                if rec.contains(&remove) {
                    *rec = collapse_links(&rewrite(rec, |level, _, v| {
                        (level != "0" && v == remove).then(|| keep.clone())
                    }));
                }
            }
            keep
        }
        ("import", [source]) => {
            let donor = donor.as_mut().ok_or("Import kräver --other.")?;
            let src = id(source)?;
            let i = person(donor, &src)?;
            let target = if let Some(into) = into {
                let p = id(into)?;
                person(doc, &p)?;
                p
            } else if used.insert(src.clone()) {
                src.clone()
            } else {
                fresh(&mut used, "GEDI")
            };
            let mut queue = VecDeque::from([src.clone()]);
            let mut map = HashMap::from([(src.clone(), target.clone())]);
            let mut media = HashMap::new();
            let mut inserted = Vec::new();
            while let Some(old) = queue.pop_front() {
                let idx = if old == src { i } else { donor.index(&old)? };
                let raw = &donor.records[idx];
                let kind = header(raw).1.to_owned();
                let mut body = String::new();
                for group in blocks(raw).into_iter().skip(1) {
                    let (_, t, v) = fields(group.lines().next().unwrap());
                    if old == src && matches!(t, "FAMC" | "FAMS") {
                        omitted.push(v.to_owned());
                        continue;
                    }
                    if old == src && selected.is_some() {
                        if !allowed.contains(t) {
                            continue;
                        }
                        requested.remove(t);
                    }
                    body.push_str(&group);
                }
                for line in body.lines() {
                    let (_, t, v) = fields(line);
                    if t == "FILE" && !v.is_empty() && !media.contains_key(v) {
                        let bytes = donor.read_media(v)?;
                        let name = v.rsplit(['/', '\\']).next().unwrap();
                        let new = format!(
                            "ged-import/{}/{}/{}",
                            donor.fingerprint,
                            media.len() + 1,
                            name
                        );
                        extras.insert(new.clone(), bytes);
                        media.insert(v.to_owned(), new);
                    } else if v.len() > 2
                        && v != "@VOID@"
                        && v.starts_with('@')
                        && v.ends_with('@')
                        && !v.starts_with("@@")
                        && !v.contains(char::is_whitespace)
                        && !map.contains_key(v)
                    {
                        let dep = donor.index(v)?;
                        if matches!(header(&donor.records[dep]).1, "INDI" | "FAM") {
                            return Err(format!(
                                "Posten hänvisar även till {v}. Den länken behöver granskas separat."
                            ));
                        }
                        let new = if used.insert(v.to_owned()) {
                            v.to_owned()
                        } else {
                            fresh(&mut used, "GEDR")
                        };
                        map.insert(v.to_owned(), new);
                        queue.push_back(v.to_owned());
                    }
                }
                let body = rewrite(&body, |_, t, v| {
                    if t == "FILE" {
                        media.get(v).cloned()
                    } else {
                        map.get(v).cloned()
                    }
                });
                if old == src && into.is_some() {
                    let index = person(doc, &target)?;
                    add_person_fields(&mut doc.records[index], blocks(&body), &mut not_copied);
                } else {
                    if old != src {
                        inserted.push(map[&old].clone());
                    }
                    doc.insert(format!("0 {} {kind}\n{body}", map[&old]));
                }
            }
            // Point to an identical source, note or media record in the base instead of copying it.
            // Repeat, since a record becomes identical once the records it cites are reused.
            let mut existing = HashMap::new();
            for r in &before {
                if !matches!(header(r).1.split_whitespace().next(), Some("INDI" | "FAM")) {
                    existing
                        .entry(content_key(r))
                        .or_insert_with(|| header(r).0.to_owned());
                }
            }
            loop {
                let found = inserted.iter().find_map(|new| {
                    let i = doc.index(new).ok()?;
                    Some((
                        i,
                        new.clone(),
                        existing.get(&content_key(&doc.records[i]))?.clone(),
                    ))
                });
                let Some((i, new, old)) = found else { break };
                doc.records.remove(i);
                for rec in &mut doc.records {
                    if rec.contains(&new) {
                        *rec = rewrite(rec, |level, _, v| {
                            (level != "0" && v == new).then(|| old.clone())
                        });
                    }
                }
                inserted.retain(|id| *id != new);
                reused.insert(new, old);
            }
            target
        }
        _ => return Err("Ogiltiga argument för ändringen. Se ged --help.".into()),
    };
    if !requested.is_empty() {
        return Err(format!("Hittade inte dessa personfält: {requested:?}"));
    }
    if let Some((family, role)) = family {
        attach(doc, &target, &id(family)?, role)?;
    }
    // Catch ancestry cycles, dangling links and duplicate family members introduced by an edit.
    let after = doc.records.concat();
    let db = gedcompadre::archive::parse(&after)?;
    let old_text = before.concat();
    let old_db = gedcompadre::archive::parse(&old_text)?;
    let old_check = super::research::check(&old_text, &old_db);
    let new_check = super::research::check(&after, &db);
    let old_issues = old_check["issues"].as_array().unwrap();
    let introduced: Vec<_> = new_check["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| !old_issues.contains(v))
        .collect();
    if !introduced.is_empty() {
        return Err(format!(
            "Ändringen skulle införa fel: {}",
            json!(introduced)
        ));
    }
    if db.families.values().any(|f| {
        f.adults.contains(&target) && f.children.contains(&target)
            || f.adults.iter().filter(|a| **a == target).count() > 1
    }) {
        return Err("Personen får oförenliga roller i samma familj.".into());
    }
    let old: BTreeMap<_, _> = before.iter().map(|r| (header(r).0, r)).collect();
    let new: BTreeMap<_, _> = doc.records.iter().map(|r| (header(r).0, r)).collect();
    let mut changes = Vec::new();
    for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        if old.get(key) != new.get(key) {
            changes.push(json!({"id":key,"before":old.get(key),"after":new.get(key)}));
        }
    }
    Ok(Edit {
        preview: json!({"target":target,"changes":changes,"source_families":omitted,"fields_not_copied":not_copied,"reused_records":reused,"media_added":extras.iter().map(|(name,data)|(name,format!("{:x}",Sha1::digest(data)))).collect::<BTreeMap<_,_>>()}),
        media: extras,
    })
}
