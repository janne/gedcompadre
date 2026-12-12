//! disged – exporterar en Disgen-databas till GEDCOM 7 i en GEDZIP-fil.
//! Själva exporten finns i `gedcompadre::disgen`.

use std::{path::PathBuf, process::ExitCode};

const HELP: &str = r#"disged – exportera Disgen till GEDCOM 7 i en GEDZIP-fil (.gdz)

  disged DISGEN [--out FIL.gdz]

DISGEN är en säkerhetskopia från Disgen (zipfilen DG2025_….zip), Disgens
datamapp (den som innehåller Data och DgPic) eller filen disgen.db.
Zipfilen innehåller gedcom.ged och alla bilder och filer som personerna
hänvisar till. Utan --out skrivs filen i aktuell mapp med samma namn som
DISGEN. Disgens filer ändras aldrig.
"#;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("disged {}", gedcompadre::version());
        return ExitCode::SUCCESS;
    }
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{HELP}");
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("disged: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let mut input = None;
    let mut out = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" | "-o" => {
                i += 1;
                out = Some(PathBuf::from(
                    args.get(i).ok_or("--out behöver ett filnamn")?,
                ));
            }
            a if a.starts_with('-') => return Err(format!("Okänt argument: {a}")),
            a if input.is_none() => input = Some(PathBuf::from(a)),
            a => return Err(format!("Oväntat argument: {a}")),
        }
        i += 1;
    }
    let input = input.ok_or("Ange en Disgen-säkerhetskopia, datamapp eller disgen.db")?;
    let out = out.unwrap_or_else(|| {
        let stem = input
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.eq_ignore_ascii_case("disgen") && !s.eq_ignore_ascii_case("data"))
            .unwrap_or_else(|| "Disgen".into());
        PathBuf::from(format!("{stem}.gdz"))
    });
    let s = gedcompadre::disgen::export(&input, &out)?;
    println!(
        "Skrev {} med {} personer, {} familjer, {} källor och {} filer.",
        out.display(),
        s.persons,
        s.families,
        s.sources,
        s.packed
    );
    if !s.missing.is_empty() {
        println!(
            "{} filer som Disgen hänvisar till saknas och finns bara som hänvisning: {}",
            s.missing.len(),
            s.missing.join(", ")
        );
    }
    Ok(())
}
