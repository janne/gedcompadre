#[path = "ged/compare.rs"]
mod compare;
#[path = "ged/document.rs"]
mod document;
#[path = "ged/edit.rs"]
mod edit;
#[path = "ged/research.rs"]
mod research;
use gedcompadre::archive::{Archive, Person, open_zip};
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    process::ExitCode,
};

const HELP: &str = r#"ged – läs ett släktarkiv (.zip eller .ged)

  ged [--file FIL_ELLER_MAPP] info
  ged [--file FIL_ELLER_MAPP] search SÖKORD ...
  ged [--file FIL_ELLER_MAPP] person ID [--full]
  ged [--file FIL_ELLER_MAPP] family ID

  ged [--file BASARKIV] compare --other ANNAT_ARKIV

  ged ancestors ID [--generations ANTAL] [--pedigree TYP]
  ged descendants ID [PARTNER_ID] [--partners] [--without-recorded-death | --without-death-or-burial] [--pedigree TYP]
  ged relation FRÅN TILL
  ged duplicates
  ged check
  ged merge-person BEHÅLL TA_BORT
  ged add-person "Förnamn /Efternamn/" [--family F1 --role child]
  ged import ID --other KÄLLARKIV [--into MÅL_ID [--fields BIRT,BAPM]] [--family F1 --role child]
  ged apply PLAN.json --out NY.zip [--other KÄLLARKIV]

ancestors följer registrerade föräldrar. Föräldrar är generation 1.
Utan gräns visas alla kända anor, varje person en gång med en kortaste föräldraväg.
descendants följer barnleden från personen eller parets gemensamma familjer.
--partners inkluderar även partner till avlidna ättlingar.
--without-recorded-death visar personer utan registrerad dödsuppgift.
--without-death-or-burial utesluter personer med registrerad död eller begravning.
--pedigree följer bara angiven typ av familjeband, t.ex. birth, adopted, foster eller unspecified.
person --full visar även familj, medier och hela GEDCOM-personposten.

Ändringskommandon visar ett förslag. --plan NY.json sparar förslaget.
--json ger strukturerat svar för alla kommandon.
--file kan stå före eller efter kommandot. Utan --file används aktuell mapp.
En mapp måste innehålla exakt en .ged- eller .zip-fil på översta nivån.
Sökresultat visar person-ID, namn och levnadsår som tabbseparerade kolumner."#;

fn row(person: &Person) -> String {
    format!(
        "{}\t{}\t{}",
        person.id.trim_matches('@'),
        person.name,
        person.years()
    )
}

fn archive_path(path: &Path) -> Result<PathBuf, String> {
    let supported = |p: &Path| {
        p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ged"))
            || gedcompadre::archive::is_zip(p)
    };
    let error = |e: std::io::Error| format!("Kunde inte läsa {}. {e}", path.display());
    if !path.metadata().map_err(error)?.is_dir() {
        return supported(path)
            .then(|| path.to_owned())
            .ok_or_else(|| "Ange en .ged-, .zip- eller .gdz-fil.".into());
    }
    let mut files = Vec::new();
    for entry in path.read_dir().map_err(error)? {
        let p = entry.map_err(error)?.path();
        if supported(&p) && p.is_file() {
            files.push(p);
        }
    }
    match files.len() {
        1 => Ok(files.pop().unwrap()),
        0 => Err(format!(
            "Ingen .ged- eller .zip-fil i {}. Ange arkivet med --file.",
            path.display()
        )),
        _ => {
            files.sort();
            let names: Vec<_> = files.iter().map(|p| p.display().to_string()).collect();
            Err(format!(
                "Flera arkiv hittades. Välj ett med --file.\n{}",
                names.join("\n")
            ))
        }
    }
}

fn read(path: &Path) -> Result<(Archive, String), String> {
    if gedcompadre::archive::is_zip(path) {
        let (_, name, db) = open_zip(path)?;
        Ok((db, name))
    } else {
        Ok((Archive::read(path)?, path.to_string_lossy().into_owned()))
    }
}

fn pedigree_label(kind: &str) -> &str {
    match kind {
        "birth" => "födelse",
        "adopted" => "adoption",
        "foster" => "fosterrelation",
        "unspecified" => "ospecificerat",
        _ => kind,
    }
}

fn person_json(p: &Person) -> Value {
    let mut row = json!({"id": p.id.trim_matches('@'), "name":p.name,"years":p.years(),"death_recorded":p.death_recorded,"burial_recorded":p.burial_recorded});
    if !p.reference.is_empty() {
        row["disgen_reference"] = json!(p.reference);
    }
    row
}

fn relative_json(from: &Person, family: &str, role: &str, to: &Person) -> Value {
    let mut row = json!({"family":family.trim_matches('@'),"role":role,"person":person_json(to)});
    match role {
        "Förälder" => row["pedigree"] = json!(from.pedigree(family)),
        "Barn" => row["pedigree"] = json!(to.pedigree(family)),
        "Syskon" => {
            row["from_pedigree"] = json!(from.pedigree(family));
            row["to_pedigree"] = json!(to.pedigree(family));
        }
        _ => {}
    }
    row
}

fn pedigree_suffix(edge: &Value) -> String {
    if let Some(k) = edge["pedigree"].as_str() {
        return format!(" ({})", pedigree_label(k));
    }
    if let (Some(a), Some(b)) = (edge["from_pedigree"].as_str(), edge["to_pedigree"].as_str()) {
        return format!(" ({} / {})", pedigree_label(a), pedigree_label(b));
    }
    String::new()
}

fn relatives<'a>(
    db: &'a Archive,
    p: &'a Person,
) -> impl Iterator<Item = (&'a str, &'static str, &'a Person)> {
    let mut result = Vec::new();
    for (families, adult, child) in [
        (&p.origins, "Förälder", "Syskon"),
        (&p.households, "Partner", "Barn"),
    ] {
        for fid in families {
            let f = &db.families[fid];
            for (members, role) in [(&f.adults, adult), (&f.children, child)] {
                for member in members.iter().filter(|id| **id != p.id) {
                    if let Some(person) = db.people.get(member) {
                        result.push((fid.as_str(), role, person));
                    } else {
                        eprintln!("Familjen {fid} hänvisar till en saknad person {member}.");
                    }
                }
            }
        }
    }
    result.into_iter()
}

fn warn_media(missing: &[String]) {
    if !missing.is_empty() {
        eprintln!(
            "{} mediefiler kan inte kopieras till den nya exporten. Hänvisningarna behålls i GEDCOM-texten.",
            missing.len()
        );
        for m in missing {
            eprintln!("  {m}");
        }
    }
}

fn run() -> Result<(), String> {
    let mut input = env::args_os().skip(1);
    let mut file = None;
    let mut other = None;
    let mut options = std::collections::BTreeMap::new();
    let mut as_json = false;
    let mut positional = Vec::new();
    while let Some(arg) = input.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return Ok(());
        }
        if arg == "--version" || arg == "-V" {
            println!("ged {}", gedcompadre::version());
            return Ok(());
        }
        if arg == "--json" {
            as_json = true;
            continue;
        }
        if [
            "--full",
            "--partners",
            "--without-recorded-death",
            "--without-death-or-burial",
        ]
        .iter()
        .any(|key| arg == *key)
        {
            options.insert(arg.into_string().unwrap(), String::new());
            continue;
        }
        if [
            "--out",
            "--plan",
            "--family",
            "--role",
            "--into",
            "--fields",
            "--generations",
            "--pedigree",
        ]
        .iter()
        .any(|key| arg == *key)
        {
            let key = arg.into_string().unwrap();
            let value = input
                .next()
                .and_then(|v| v.into_string().ok())
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| format!("{key} behöver ett värde."))?;
            if options.insert(key.clone(), value).is_some() {
                return Err(format!("Ange {key} en gång."));
            }
            continue;
        }
        if arg == "--file" || arg == "--other" {
            let dest = if arg == "--file" {
                &mut file
            } else {
                &mut other
            };
            if dest.is_some() {
                return Err("Ange respektive arkivflagga bara en gång.".into());
            }
            *dest = Some(PathBuf::from(
                input
                    .next()
                    .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
                    .ok_or("Arkivflaggan behöver en sökväg.")?,
            ));
        } else {
            let word = arg.into_string().map_err(|_| "Ogiltig kommandotext.")?;
            if word.starts_with("--") {
                return Err(format!("Okänd flagga {word}. Se ged --help."));
            }
            positional.push(word);
        }
    }
    let (command, args) = positional.split_first().ok_or(HELP)?;
    let command = command.as_str();
    let opt = |k: &str| options.get(k).map(String::as_str);
    let allowed: &[&str] = match command {
        "person" => &["--full"],
        "ancestors" => &["--generations", "--pedigree"],
        "descendants" => &[
            "--partners",
            "--without-recorded-death",
            "--without-death-or-burial",
            "--pedigree",
        ],
        "apply" => &["--out"],
        "merge-person" => &["--plan"],
        "add-person" => &["--family", "--role", "--plan"],
        "import" => &["--family", "--role", "--into", "--fields", "--plan"],
        _ => &[],
    };
    if let Some(key) = options.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("{key} gäller inte {command}."));
    }
    if matches!(command, "compare" | "import") && other.is_none()
        || other.is_some() && !matches!(command, "compare" | "import" | "apply")
    {
        return Err("Kontrollera --other för detta kommando.".into());
    }
    match (command, args) {
        ("info" | "compare" | "duplicates" | "check", [])
        | ("ancestors" | "person" | "family" | "add-person" | "import" | "apply", [_])
        | ("relation" | "merge-person", [_, _]) => (),
        ("descendants", [_] | [_, _]) => (),
        ("search", words) if words.iter().any(|w| !w.trim().is_empty()) => (),
        _ => return Err(HELP.into()),
    }
    let path = archive_path(file.as_deref().unwrap_or(Path::new(".")))?;
    if matches!(command, "apply" | "merge-person" | "add-person" | "import") {
        let mut doc = document::Document::load(&path)?;
        let mut donor = other
            .as_deref()
            .map(archive_path)
            .transpose()?
            .map(|p| document::Document::load(&p))
            .transpose()?;
        let source_version = donor.as_ref().map(|d| d.fingerprint.clone());
        let prior: Option<Value> = if command == "apply" {
            if opt("--out").is_none() {
                return Err("apply kräver --out NY.zip.".into());
            }
            let saved: Value =
                serde_json::from_slice(&std::fs::read(&args[0]).map_err(document::err)?)
                    .map_err(document::err)?;
            if saved["version"] != 1
                || saved["base"] != doc.fingerprint
                || saved["source"] != json!(source_version)
            {
                return Err(
                    "Förslaget gäller en annan arkivversion. Kontrollera --file och --other."
                        .into(),
                );
            }
            Some(saved)
        } else {
            None
        };
        let (op, operands, family, role, into, selected) = if let Some(saved) = &prior {
            (
                saved["operation"].as_str().ok_or("Ogiltig plan")?,
                serde_json::from_value::<Vec<String>>(saved["args"].clone())
                    .map_err(document::err)?,
                saved["family"].as_str(),
                saved["role"].as_str(),
                saved["into"].as_str(),
                saved["fields"].as_str(),
            )
        } else {
            (
                command,
                args.to_vec(),
                opt("--family"),
                opt("--role"),
                opt("--into"),
                opt("--fields"),
            )
        };
        if family.is_some() != role.is_some() {
            return Err("Ange både --family och --role.".into());
        }
        let result = edit::perform(
            &mut doc,
            donor.as_mut(),
            op,
            &operands,
            family.zip(role),
            into,
            selected,
        )?;
        let plan = json!({"version":1,"base":doc.fingerprint,"source":source_version,"operation":op,"args":operands,"family":family,"role":role,"into":into,"fields":selected,"preview":result.preview});
        if let Some(saved) = prior {
            if saved != plan {
                return Err("Förslaget avviker från den beräknade ändringen.".into());
            }
            let out = opt("--out").unwrap();
            let skipped = doc.save_zip(Path::new(out), &result.media)?;
            if as_json {
                println!("{}", json!({"output":out,"media_not_copied":skipped}));
            } else {
                println!("Skrev {out}");
                warn_media(&skipped);
            }
        } else {
            warn_media(&doc.unavailable_media(&result.media));
            if let Some(out) = opt("--plan") {
                use std::io::Write;
                let out = Path::new(out);
                let mut temp = tempfile::NamedTempFile::new_in(document::output_dir(out)?)
                    .map_err(document::err)?;
                serde_json::to_writer_pretty(temp.as_file_mut(), &plan).map_err(document::err)?;
                temp.flush().map_err(document::err)?;
                temp.persist_noclobber(out).map_err(document::err)?;
            }
            println!(
                "{}",
                if as_json {
                    plan.to_string()
                } else {
                    serde_json::to_string_pretty(&plan).unwrap()
                }
            );
        }
        return Ok(());
    }
    let (db, gedcom_file) = read(&path)?;
    let pedigree = opt("--pedigree").map(str::to_lowercase);
    match command {
        "ancestors" => {
            let depth = opt("--generations")
                .map(str::parse::<usize>)
                .transpose()
                .map_err(|_| "--generations behöver ett heltal på minst 0.")?
                .unwrap_or(usize::MAX);
            let id = edit::id(&args[0])?;
            let root = db
                .people
                .get(&id)
                .ok_or_else(|| format!("Okänt person-ID {id}"))?;
            let ancestors = research::ancestors(&db, root, depth, pedigree.as_deref());
            if as_json {
                let people: Vec<_> = ancestors
                    .iter()
                    .map(|a| {
                        let mut person = person_json(a.person);
                        person["generation"] = json!(a.path.len() - 1);
                        person["path"] = json!(a.path);
                        person["pedigrees"] = json!(a.pedigrees);
                        person
                    })
                    .collect();
                println!("{}", json!({"count": people.len(), "people": people}));
            } else {
                println!("{} anor", ancestors.len());
                for a in ancestors {
                    println!(
                        "Generation {}\t{}\t{}\t{}",
                        a.path.len() - 1,
                        row(a.person),
                        a.path.join(" → "),
                        a.pedigrees
                            .iter()
                            .map(|k| pedigree_label(k))
                            .collect::<Vec<_>>()
                            .join(" → ")
                    );
                }
            }
        }
        "descendants" => {
            let members = research::descendants(
                &db,
                args,
                opt("--partners").is_some(),
                opt("--without-recorded-death").is_some()
                    || opt("--without-death-or-burial").is_some(),
                opt("--without-death-or-burial").is_some(),
                pedigree.as_deref(),
            )?;
            if as_json {
                let people: Vec<_> = members
                    .iter()
                    .map(|(p, role)| {
                        let mut v = person_json(p);
                        v["role"] = json!(role);
                        v["parent_families"] = json!(p.origins.iter().map(|f|json!({"family":f.trim_matches('@'),"pedigree":p.pedigree(f)})).collect::<Vec<_>>());
                        v
                    })
                    .collect();
                let selection = if opt("--without-death-or-burial").is_some() {
                    "without_death_or_burial"
                } else if opt("--without-recorded-death").is_some() {
                    "without_recorded_death"
                } else {
                    "all"
                };
                println!(
                    "{}",
                    json!({"count":people.len(),"people":people,"selection":selection})
                );
            } else {
                println!("{} personer", members.len());
                if opt("--without-death-or-burial").is_some() {
                    println!("Urval: varken död eller begravning registrerad.");
                }
                for (p, role) in members {
                    println!(
                        "{}\t{}\t{}",
                        row(p),
                        role,
                        p.origins
                            .iter()
                            .map(|f| format!(
                                "{} {}",
                                f.trim_matches('@'),
                                pedigree_label(p.pedigree(f))
                            ))
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                }
            }
        }
        "relation" | "duplicates" | "check" => {
            let value = match command {
                "duplicates" => research::duplicates(&db),
                "check" => research::check(&document::Document::load(&path)?.records.concat(), &db),
                _ => {
                    let get = |s: &str| {
                        db.people
                            .get(&edit::id(s)?)
                            .ok_or_else(|| format!("Okänt person-ID {s}"))
                    };
                    research::relation(&db, get(&args[0])?, get(&args[1])?)
                }
            };
            if as_json {
                println!("{value}");
            } else {
                research::print(command, &value);
            }
        }
        "compare" => {
            let other_path = archive_path(other.as_deref().unwrap())?;
            let mut report = compare::compare(&db, &read(&other_path)?.0);
            report["base_file"] = json!(path.to_string_lossy());
            report["other_file"] = json!(other_path.to_string_lossy());
            if as_json {
                println!("{report}");
            } else {
                compare::print(&report);
            }
        }
        "info" => {
            if as_json {
                println!(
                    "{}",
                    json!({"people":db.people.len(),"families":db.families.len(),"gedcom_file":gedcom_file})
                );
            } else {
                println!(
                    "{} personer\n{} familjer\nGEDCOM: {gedcom_file}",
                    db.people.len(),
                    db.families.len()
                );
            }
        }
        "search" => {
            let query = args.join(" ");
            let hits = db.search_matches(&query);
            if as_json {
                let rows: Vec<_> = hits
                    .map(|(p, name)| {
                        let mut data = person_json(p);
                        data["matched_name"] = json!(name);
                        data
                    })
                    .collect();
                println!("{}", json!(rows));
            } else {
                for (p, name) in hits {
                    if name == p.name {
                        println!("{}", row(p));
                    } else {
                        println!("{}\tTräff: {name}", row(p));
                    }
                }
            }
        }
        _ => {
            let id = format!("@{}@", args[0].trim_matches('@'));
            let p = db
                .people
                .get(&id)
                .ok_or_else(|| format!("Okänt person-ID {id}"))?;
            if !as_json && opt("--full").is_none() {
                println!("{}", row(p));
            }
            if command == "person" {
                if as_json || opt("--full").is_some() {
                    let events: Vec<_> = p.events.iter().map(|e|json!({
                        "type":e.label,"date":e.date,"place":e.place,"detail":db.notes.get(&e.detail).unwrap_or(&e.detail),
                        "notes":e.notes.iter().map(|n|db.notes.get(n).unwrap_or(n)).collect::<Vec<_>>(),
                        "sources":e.sources.iter().map(|c|json!({"source":db.sources.get(&c.source).unwrap_or(&c.source),"page":c.page,"quote":c.quote})).collect::<Vec<_>>()
                    })).collect();
                    let mut card = json!({"person":person_json(p),"events":events});
                    if opt("--full").is_some() {
                        let doc = document::Document::load(&path)?;
                        let record = &doc.records[doc.index(&p.id)?];
                        let families = p.origins.iter().chain(&p.households).collect::<Vec<_>>();
                        card["linked_records"] = json!(doc.supporting_records(record, &families));
                        card["gedcom"] = json!(record);
                        card["sex"] = json!(p.sex);
                        card["media"] = json!(
                            p.media
                                .iter()
                                .map(|m| json!({"file":m.file,"title":m.title}))
                                .collect::<Vec<_>>()
                        );
                        card["relatives"] = json!(
                            relatives(&db, p)
                                .map(|(f, role, r)| relative_json(p, f, role, r))
                                .collect::<Vec<_>>()
                        );
                    }
                    if as_json {
                        println!("{card}");
                    } else {
                        println!("{}", row(p));
                        for entry in card["relatives"].as_array().unwrap() {
                            println!(
                                "{}\t{}",
                                entry["role"].as_str().unwrap(),
                                entry["person"]["name"].as_str().unwrap()
                            );
                        }
                        println!("{}", serde_json::to_string_pretty(&card["events"]).unwrap());
                        print!("{}", card["gedcom"].as_str().unwrap());
                        for record in card["linked_records"].as_object().unwrap().values() {
                            print!("{}", record.as_str().unwrap());
                        }
                    }
                } else {
                    for e in &p.events {
                        println!("{}\t{}\t{}\t{}", e.label, e.date, e.place, e.detail);
                    }
                }
            } else if as_json {
                let members: Vec<_> = relatives(&db, p)
                    .map(|(f, role, r)| relative_json(p, f, role, r))
                    .collect();
                println!("{}", json!({"person":person_json(p),"relatives":members}));
            } else {
                for (f, role, r) in relatives(&db, p) {
                    println!(
                        "{}\t{}\t{}{}",
                        f.trim_matches('@'),
                        role,
                        row(r),
                        pedigree_suffix(&relative_json(p, f, role, r))
                    );
                }
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
