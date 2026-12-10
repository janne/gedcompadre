use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn ged(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ged"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn selects_one_local_archive_or_requires_an_explicit_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let archive = "0 @I196@ INDI\n1 NAME Moa /Andersson/\n0 TRLR";
    fs::create_dir(root.join("data")).unwrap();
    fs::write(root.join("data/test.GED"), archive).unwrap();
    assert!(!ged(root, &["info"]).status.success());
    assert!(
        ged(root, &["family", "I196", "--file", "data/"])
            .status
            .success()
    );
    fs::write(root.join("mitt arkiv.ged"), archive).unwrap();
    let hits = ged(root, &["search", "Moa Andersson"]);
    assert!(hits.status.success());
    assert!(String::from_utf8(hits.stdout).unwrap().contains("I196"));
    fs::write(root.join("annat.zip"), []).unwrap();
    let ambiguous = ged(root, &["info"]);
    assert!(!ambiguous.status.success());
    assert!(
        String::from_utf8(ambiguous.stderr)
            .unwrap()
            .contains("annat.zip")
    );
    assert!(
        ged(root, &["--file", "mitt arkiv.ged", "info"])
            .status
            .success()
    );
}

#[test]
fn compares_renumbered_people_conflicts_and_indirect_connections() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("base.ged"), "0 @A@ INDI\n1 NAME Åsa /Test/\n1 BIRT\n2 DATE 1 JAN 1900\n1 DEAT\n2 DATE 1980\n0 @B@ INDI\n1 NAME Bo /Test/").unwrap();
    fs::write(root.join("other.ged"), "0 @X@ INDI\n1 NAME Åsa /Test/\n1 BIRT\n2 DATE 1 JAN 1900\n2 PLAC Lund\n1 DEAT\n2 DATE 1981\n0 @B@ INDI\n1 NAME Annan /Person/\n0 @Y@ INDI\n1 NAME Siv /Test/\n0 @Z@ INDI\n1 NAME Liv /Test/\n0 @F@ FAM\n1 WIFE @X@\n1 CHIL @Y@\n0 @G@ FAM\n1 WIFE @Y@\n1 CHIL @Z@").unwrap();
    let result = ged(
        root,
        &[
            "--json",
            "compare",
            "--other",
            "other.ged",
            "--file",
            "base.ged",
        ],
    );
    assert!(result.status.success());
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["matched"], 1);
    assert_eq!(report["uncertain"][0]["person"]["id"], "B");
    let fields = report["changes"][0]["fields"].as_array().unwrap();
    assert!(
        fields
            .iter()
            .any(|f| f["field"] == "Födelse · plats" && f["status"] == "complement")
    );
    assert!(
        fields
            .iter()
            .any(|f| f["field"] == "Död · datum" && f["status"] == "conflict")
    );
    let liv = &report["only_other"][0];
    assert_eq!(liv["person"]["id"], "Z");
    assert_eq!(
        liv["nearest_connection"]["steps"].as_array().unwrap().len(),
        2
    );
    assert_eq!(liv["nearest_connection"]["base_person"]["id"], "A");
    for args in [
        vec!["info"],
        vec!["search", "Åsa"],
        vec!["person", "X"],
        vec!["family", "X"],
    ] {
        let mut command = vec!["--file", "other.ged", "--json"];
        command.extend(args);
        let result = ged(root, &command);
        assert!(result.status.success());
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap();
    }
}

fn run_json(root: &Path, args: &[&str]) -> serde_json::Value {
    let result = ged(root, args);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn plans_edits_and_preserves_media_and_references() {
    use std::io::{Read, Write};
    use zip::write::SimpleFileOptions;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = "0 HEAD\n1 FILE Original.ged\n0 @I1@ INDI\n1 NAME Isa /Test/\n0 @I2@ INDI\n1 NAME Isa Sofia /Test/\n1 _CUSTOM exakt\n0 @P@ INDI\n1 NAME Per /Test/\n0 @F@ FAM\n1 HUSB @P@\n1 CHIL @I1@\n1 CHIL @I2@\n0 @S@ SOUR\n1 TITL Ursprung\n0 TRLR\n";
    let mut zip = zip::ZipWriter::new(fs::File::create(root.join("base.zip")).unwrap());
    for (name, data) in [
        ("nested/f.ged", base.as_bytes()),
        ("nested/foto.jpg", b"keep".as_slice()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    drop(zip.finish().unwrap());
    let source_bytes = fs::read(root.join("base.zip")).unwrap();
    let dup = run_json(root, &["duplicates", "--json"]);
    assert_eq!(dup["count"], 1);
    let rel = run_json(root, &["relation", "I1", "I2", "--json"]);
    assert_eq!(rel["steps"][0]["role"], "Syskon");
    run_json(root, &["merge-person", "I2", "I1", "--plan", "merge.json"]);
    run_json(
        root,
        &["apply", "merge.json", "--out", "merged.zip", "--json"],
    );
    assert!(
        !ged(
            root,
            &[
                "--file",
                "base.zip",
                "apply",
                "merge.json",
                "--out",
                "merged.zip"
            ]
        )
        .status
        .success()
    );
    assert_eq!(fs::read(root.join("base.zip")).unwrap(), source_bytes);
    let info = run_json(root, &["info", "--file", "merged.zip", "--json"]);
    assert_eq!(info["people"], 2);
    let mut merged =
        zip::ZipArchive::new(fs::File::open(root.join("merged.zip")).unwrap()).unwrap();
    let mut saved = String::new();
    merged
        .by_name("nested/f.ged")
        .unwrap()
        .read_to_string(&mut saved)
        .unwrap();
    assert!(saved.contains("1 _CUSTOM exakt"));
    assert_eq!(saved.matches("1 CHIL @I2@").count(), 1);
    assert!(!saved.contains("@I1@"));
    assert!(
        !ged(
            root,
            &[
                "apply",
                "merge.json",
                "--file",
                "merged.zip",
                "--out",
                "wrong.zip"
            ]
        )
        .status
        .success()
    );
    assert!(!root.join("wrong.zip").exists());
    fs::write(root.join("donor.ged"),"0 @I2@ INDI\n1 NAME Ny /Test/\n1 BIRT\n2 DATE 1980\n2 SOUR @S@\n1 OBJE\n2 FILE bild.jpg\n0 @S@ SOUR\n1 TITL Annan källa\n0 TRLR").unwrap();
    fs::write(root.join("bild.jpg"), "ny bild").unwrap();
    run_json(
        root,
        &[
            "import",
            "I2",
            "--file",
            "merged.zip",
            "--other",
            "donor.ged",
            "--family",
            "F",
            "--role",
            "child",
            "--plan",
            "import.json",
        ],
    );
    run_json(
        root,
        &[
            "apply",
            "import.json",
            "--file",
            "merged.zip",
            "--other",
            "donor.ged",
            "--out",
            "extended.zip",
            "--json",
        ],
    );
    let mut extended =
        zip::ZipArchive::new(fs::File::open(root.join("extended.zip")).unwrap()).unwrap();
    let mut ged_text = String::new();
    extended
        .by_name("nested/f.ged")
        .unwrap()
        .read_to_string(&mut ged_text)
        .unwrap();
    assert!(ged_text.contains("2 SOUR @GEDR1@") && ged_text.contains("0 @GEDR1@ SOUR"));
    let file = ged_text
        .lines()
        .find_map(|s| s.strip_prefix("2 FILE "))
        .unwrap();
    for (name, expected) in [
        ("nested/foto.jpg".to_owned(), "keep"),
        (format!("nested/{file}"), "ny bild"),
    ] {
        let mut content = String::new();
        extended
            .by_name(&name)
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, expected);
    }
    let partial = run_json(
        root,
        &[
            "import",
            "I2",
            "--file",
            "merged.zip",
            "--other",
            "donor.ged",
            "--into",
            "I2",
            "--fields",
            "BIRT",
        ],
    );
    assert!(
        partial["preview"]["media_added"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    let add = run_json(
        root,
        &[
            "add-person",
            "Ny /Person/",
            "--file",
            "merged.zip",
            "--family",
            "F",
            "--role",
            "child",
            "--plan",
            "add.json",
        ],
    );
    assert_eq!(add["preview"]["changes"].as_array().unwrap().len(), 2);
    assert!(
        !ged(root, &["merge-person", "I2", "P", "--file", "merged.zip"])
            .status
            .success()
    );
}

#[test]
fn check_reports_raw_errors_and_separate_components() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("broken.ged"),"0 @A@ INDI\n0 @B@ INDI\n0 @C@ INDI\n0 @F@ FAM\n1 HUSB @A@\n1 CHIL @B@\n1 CHIL @B@\n1 CHIL @missing@\n0 @G@ FAM\n1 WIFE @B@\n1 CHIL @A@").unwrap();
    let report = run_json(root, &["check", "--json"]);
    assert_eq!(report["issues"].as_array().unwrap().len(), 3);
    assert_eq!(report["components"].as_array().unwrap().len(), 2);
    assert!(run_json(root, &["relation", "A", "C", "--json"])["steps"].is_null());
}

#[test]
fn descendants_keep_living_partners_and_children_of_deceased_people() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("tree.ged"), "0 @A@ INDI\n0 @B@ INDI\n0 @C@ INDI\n1 NAME Aušra /Test/\n1 DEAT Y\n1 _CUSTOM original\n1 SOUR @S@\n0 @D@ INDI\n1 DEAT N\n0 @E@ INDI\n0 @H@ INDI\n0 @F@ FAM\n1 HUSB @A@\n1 WIFE @B@\n1 CHIL @C@\n0 @G@ FAM\n1 HUSB @D@\n1 WIFE @C@\n1 CHIL @E@\n0 @J@ FAM\n1 HUSB @A@\n1 CHIL @H@\n0 @S@ SOUR\n1 TITL Book\n0 TRLR").unwrap();
    let hits = run_json(root, &["search", "Ausra", "--json"]);
    assert_eq!(hits[0]["id"], "C");
    assert_eq!(hits[0]["death_recorded"], true);
    let list = run_json(
        root,
        &[
            "descendants",
            "A",
            "B",
            "--partners",
            "--without-recorded-death",
            "--json",
        ],
    );
    assert_eq!(list["count"], 2);
    assert_eq!(list["people"][0]["id"], "D");
    assert_eq!(list["people"][0]["role"], "partner");
    assert_eq!(list["people"][1]["id"], "E");
    assert_eq!(run_json(root, &["descendants", "A", "--json"])["count"], 3);
    let card = run_json(root, &["person", "C", "--full", "--json"]);
    assert!(
        card["gedcom"]
            .as_str()
            .unwrap()
            .contains("1 _CUSTOM original")
    );
    assert!(
        card["linked_records"]["@S@"]
            .as_str()
            .unwrap()
            .contains("TITL Book")
    );
    assert!(card["linked_records"]["@F@"].is_string());
    assert_eq!(
        run_json(root, &["relation", "A", "E", "--json"])["relationship"],
        "barns barn"
    );
}

#[test]
fn ancestors_follow_parent_links_once_and_respect_generation_limit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // G is an ancestor through both parents. A cycle links G back to A.
    fs::write(root.join("tree.ged"), "0 @A@ INDI\n0 @P@ INDI\n0 @Q@ INDI\n0 @G@ INDI\n0 @F@ FAM\n1 HUSB @P@\n1 WIFE @Q@\n1 CHIL @A@\n0 @H@ FAM\n1 WIFE @G@\n1 CHIL @P@\n1 CHIL @Q@\n0 @J@ FAM\n1 HUSB @A@\n1 CHIL @G@").unwrap();
    let all = run_json(root, &["ancestors", "A", "--json"]);
    assert_eq!(all["count"], 3);
    assert_eq!(all["people"][2]["path"], serde_json::json!(["A", "P", "G"]));
    assert_eq!(all["people"][2]["generation"], 2);
    assert_eq!(
        run_json(root, &["ancestors", "A", "--generations", "1", "--json"])["count"],
        2
    );
    assert_eq!(
        run_json(root, &["ancestors", "A", "--generations", "0", "--json"])["count"],
        0
    );
    assert!(
        !ged(root, &["ancestors", "A", "--generations", "-1"])
            .status
            .success()
    );
}

#[test]
fn searches_name_variants_and_distinguishes_burials_and_parent_families() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("test.ged"),"0 @C@ INDI\n1 NAME Ada /Lind/\n1 NAME Åsa /Berg/\n1 BURI Y\n1 FAMC @A@\n2 PEDI ADOPTED\n1 FAMC @B@\n2 PEDI birth\n0 @P@ INDI\n0 @Q@ INDI\n0 @R@ INDI\n0 @K@ INDI\n1 BURI N\n0 @A@ FAM\n1 HUSB @P@\n1 CHIL @C@\n0 @B@ FAM\n1 WIFE @Q@\n1 CHIL @C@\n0 @F@ FAM\n1 HUSB @R@\n1 CHIL @C@\n0 @G@ FAM\n1 WIFE @C@\n1 CHIL @K@").unwrap();
    let hits = run_json(dir, &["search", "asa berg", "--json"]);
    assert_eq!(hits[0]["name"], "Ada Lind");
    assert_eq!(hits[0]["matched_name"], "Åsa Berg");
    assert_eq!(hits[0]["death_recorded"], false);
    assert_eq!(hits[0]["burial_recorded"], true);
    assert_eq!(
        run_json(dir, &["search", "Ada Berg", "--json"]),
        serde_json::json!([])
    );
    let restricted = run_json(
        dir,
        &["descendants", "Q", "--without-death-or-burial", "--json"],
    );
    assert_eq!(restricted["count"], 1);
    assert_eq!(restricted["people"][0]["id"], "K");
    assert_eq!(
        run_json(
            dir,
            &["descendants", "Q", "--without-recorded-death", "--json"]
        )["count"],
        2
    );
    for (kind, parent) in [("birth", "Q"), ("adopted", "P"), ("unspecified", "R")] {
        let ancestors = run_json(dir, &["ancestors", "C", "--pedigree", kind, "--json"]);
        assert_eq!(ancestors["count"], 1);
        assert_eq!(ancestors["people"][0]["id"], parent);
        assert_eq!(ancestors["people"][0]["pedigrees"][0], kind);
        let descendants = run_json(dir, &["descendants", parent, "--pedigree", kind, "--json"]);
        assert!(
            descendants["people"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["id"] == "C")
        );
        let relation = run_json(dir, &["relation", "C", parent, "--json"]);
        assert_eq!(relation["steps"][0]["pedigree"], kind);
    }
    assert_eq!(
        run_json(dir, &["descendants", "P", "--pedigree", "birth", "--json"])["count"],
        0
    );
}

#[test]
fn edits_keep_single_fields_reuse_sources_and_skip_unavailable_media() {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("base.ged"), "0 @I1@ INDI\n1 NAME Isa /Test/\n1 SEX F\n1 RIN 1\n1 OBJE\n2 FILE C:\\Bilder\\a.jpg\n1 OBJE\n2 FILE saknas.jpg\n0 @I2@ INDI\n1 NAME Isa /Test/\n1 SEX M\n1 RIN 2\n1 BIRT\n2 DATE 1900\n0 @S1@ SOUR\n1 TITL Husförhör\n0 TRLR\n").unwrap();
    let merge = run_json(
        root,
        &[
            "merge-person",
            "I1",
            "I2",
            "--file",
            "base.ged",
            "--plan",
            "m.json",
            "--json",
        ],
    );
    let not_copied = merge["preview"]["fields_not_copied"].as_array().unwrap();
    assert_eq!(not_copied.len(), 2, "{not_copied:?}");
    let after = merge["preview"]["changes"][0]["after"].as_str().unwrap();
    assert_eq!(after.matches("1 SEX").count(), 1);
    assert!(after.contains("1 BIRT") && !after.contains("RIN 2"));
    let applied = ged(
        root,
        &["apply", "m.json", "--file", "base.ged", "--out", "m.zip"],
    );
    assert!(applied.status.success());
    assert!(
        String::from_utf8(applied.stderr)
            .unwrap()
            .contains("2 mediefiler")
    );
    let mut text = String::new();
    zip::ZipArchive::new(fs::File::open(root.join("m.zip")).unwrap())
        .unwrap()
        .by_name("base.ged")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert!(text.contains("2 FILE saknas.jpg"));

    fs::write(root.join("donor.ged"), "0 @X@ INDI\n1 NAME Ny /Test/\n1 BIRT\n2 SOUR @S9@\n1 ASSO @VOID@\n0 @S9@ SOUR\n1 TITL Husförhör\n0 TRLR\n").unwrap();
    let import = run_json(
        root,
        &[
            "import",
            "X",
            "--file",
            "base.ged",
            "--other",
            "donor.ged",
            "--json",
        ],
    );
    assert_eq!(import["preview"]["reused_records"]["@S9@"], "@S1@");
    let changes = import["preview"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert!(
        changes[0]["after"]
            .as_str()
            .unwrap()
            .contains("2 SOUR @S1@")
    );
}
