//! Export av en Disgen-databas till GEDCOM 7 i en GEDZIP-fil. Används av
//! appen (Öppna Disgen…) och kommandot disged.
//!
//! Disgens egen GEDCOM-export tappar bland annat radbrytningar i notiser.
//! Här läses databasen direkt och så mycket som möjligt förs över: det som
//! har en motsvarighet i GEDCOM 7 skrivs med standardtaggar och resten med
//! egna `_`-taggar som deklareras i filhuvudet. Disgens filer öppnas bara
//! för läsning.

use rusqlite::{Connection, OpenFlags};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The extension tags this exporter writes, declared in the header.
const EXTENSIONS: &[&str] = &[
    "_HOME",
    "_PRIM",
    "_TYPE",
    "_FLAG",
    "_FLAGDEF",
    "_COLOR",
    "_GROUPS",
    "_STANDARD",
    "_NODUP",
    "_TODO",
    "_PLACE",
    "_KIND",
    "_PARENT",
    "_SEE",
    "_RSV",
    "_GROUP",
    "_IMAGE",
    "_ALT",
    "_DIM",
    "_HIDDEN",
    "_USENUMBER",
    "_RELEVANCE",
    "_LINK",
    "_PARTNER_NAME",
    "_COMMENT",
    "_DATE",
    "_PREPOSITION",
    "_LANDSKAP",
];

/// What an export wrote.
pub struct Summary {
    pub persons: usize,
    pub families: usize,
    pub sources: usize,
    /// Files packed into the GEDZIP file.
    pub packed: usize,
    /// Files Disgen refers to that were not found.
    pub missing: Vec<String>,
}

/// Export a Disgen backup zip, data folder or `disgen.db` to a GEDZIP file.
pub fn export(input: &Path, out: &Path) -> Result<Summary> {
    let source = Source::open(input)?;
    let conn = Connection::open_with_flags(
        &source.db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Databasen kunde inte öppnas: {e}"))?;
    let data = Data::load(&conn).map_err(|e| format!("Databasen kunde inte läsas: {e}"))?;
    let mut export = Export::new(&data);
    export.write_all();
    let report = write_gedzip(out, &export.ged.text, &export.files, &source)?;
    Ok(Summary {
        persons: data.persons.len(),
        families: data.families.len(),
        sources: data.sources.len(),
        packed: report.packed,
        missing: report.missing,
    })
}

/// A folder with Disgen's database, such as the data folder or its `Data` folder.
pub fn is_folder(path: &Path) -> bool {
    path.is_dir()
        && (path.join("Data").join("disgen.db").is_file() || path.join("disgen.db").is_file())
}

/// A zip file made with Disgen's backup, which holds `Data/disgen.db`.
pub fn is_backup(path: &Path) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let Ok(mut zip) = zip::ZipArchive::new(file) else {
        return false;
    };
    (0..zip.len()).any(|i| {
        zip.by_index_raw(i).is_ok_and(|f| {
            f.name()
                .replace('\\', "/")
                .to_lowercase()
                .ends_with("data/disgen.db")
        })
    })
}

// ---------------------------------------------------------------------------
// Input: a backup zip, a data folder or the database file itself.

enum MediaStore {
    Zip(PathBuf),
    Dir(PathBuf),
}

struct Source {
    db: PathBuf,
    media: MediaStore,
    _temp: Option<tempfile::TempDir>,
}

impl Source {
    fn open(path: &Path) -> Result<Self> {
        if path.is_dir() {
            let db = [path.join("Data").join("disgen.db"), path.join("disgen.db")]
                .into_iter()
                .find(|p| p.is_file())
                .ok_or("Mappen saknar Data/disgen.db")?;
            let root = db.parent().and_then(Path::parent).unwrap_or(path);
            return Ok(Self {
                media: MediaStore::Dir(root.join("DgPic")),
                db,
                _temp: None,
            });
        }
        let is_zip = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if !is_zip {
            if !path.is_file() {
                return Err(format!("Hittar inte {}", path.display()));
            }
            let root = path
                .parent()
                .and_then(Path::parent)
                .unwrap_or(Path::new("."));
            return Ok(Self {
                db: path.into(),
                media: MediaStore::Dir(root.join("DgPic")),
                _temp: None,
            });
        }
        let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Ogiltig zipfil: {e}"))?;
        let index = (0..zip.len())
            .find(|&i| {
                zip.by_index_raw(i).is_ok_and(|f| {
                    // Names without the UTF-8 flag are CP437, which the zip crate decodes.
                    f.name()
                        .replace('\\', "/")
                        .to_lowercase()
                        .ends_with("data/disgen.db")
                })
            })
            .ok_or("Zipfilen saknar Data/disgen.db. Är det en säkerhetskopia från Disgen?")?;
        let temp = tempfile::tempdir().map_err(err)?;
        let db = temp.path().join("disgen.db");
        let mut entry = zip.by_index(index).map_err(err)?;
        std::io::copy(&mut entry, &mut fs::File::create(&db).map_err(err)?).map_err(err)?;
        Ok(Self {
            db,
            media: MediaStore::Zip(path.into()),
            _temp: Some(temp),
        })
    }
}

// ---------------------------------------------------------------------------
// The database.

#[derive(Default)]
struct Person {
    id: i64,
    identity: i64,
    reference: String,
    sex: i64,
    created: f64,
    security: i64,
    changed: f64,
}

#[derive(Default, Clone)]
struct Name {
    kind: i64,
    name: String,
    shown: bool,
    date: String,
    comment: String,
}

#[derive(Default)]
struct Note {
    id: i64,
    owner: i64,
    kind: i64,
    replace_name: bool,
    name: String,
    comment: String,
    text: String,
    date: String,
    security: i64,
}

#[derive(Default)]
struct Place {
    parent: Option<i64>,
    see: Option<i64>,
    short: String,
    kind: String,
    rsv: i64,
    full: String,
    lat: f64,
    lon: f64,
    landskap: i64,
}

struct PlaceRef {
    order: i64,
    place: Option<i64>,
    text: String,
    preposition: i64,
    suppress: bool,
}

struct SourceRef {
    citation: Option<i64>,
    text: String,
    relevance: String,
}

#[derive(Default)]
struct Citation {
    source: i64,
    prefix: i64,
    reference: String,
    date: String,
    quality: i64,
    quote: String,
    pages: Vec<(i64, String)>,
}

#[derive(Default)]
struct SourceRecord {
    short: String,
    full: String,
    author: String,
    publication: String,
    changed: f64,
}

struct Media {
    kind: i64,
    local: bool,
    path: String,
    caption: String,
    alt: String,
    preferred: bool,
    lat: f64,
    lon: f64,
    dimensions: String,
}

struct Link {
    title: String,
    link: String,
    description: String,
}

struct Partner {
    person: i64,
    role: i64,
    order: i64,
    name: String,
    replace_name: bool,
    relevance: String,
}

struct Child {
    person: i64,
    family: i64,
    child_order: i64,
    family_order: i64,
    relevance: String,
}

struct ParentRelation {
    child: i64,
    family: i64,
    kind: i64,
    kind_name: String,
    parent: Option<i64>,
    comment: String,
    date: String,
}

#[derive(Default)]
struct Data {
    /// Lookups built after loading, so each person costs the same however
    /// large the database is.
    index: Index,
    persons: Vec<Person>,
    identity: HashMap<i64, i64>,
    names: HashMap<i64, Vec<Name>>,
    families: Vec<(i64, bool, i64, f64)>,
    partners: HashMap<i64, Vec<Partner>>,
    children: Vec<Child>,
    parent_relations: Vec<ParentRelation>,
    witnesses: Vec<(i64, i64, String)>,
    notes: HashMap<i64, Vec<Note>>,
    note_types: HashMap<i64, (String, String)>,
    places: BTreeMap<i64, Place>,
    provinces: HashMap<i64, (String, String)>,
    place_refs: HashMap<i64, Vec<PlaceRef>>,
    source_refs: HashMap<i64, Vec<SourceRef>>,
    citations: HashMap<i64, Citation>,
    sources: BTreeMap<i64, SourceRecord>,
    source_nodes: HashMap<i64, (Option<i64>, String)>,
    media: HashMap<i64, Media>,
    links: HashMap<i64, Vec<Link>>,
    annotations: HashMap<i64, String>,
    footnotes: HashMap<i64, String>,
    flags: HashMap<i64, Vec<i64>>,
    flag_definitions: Vec<(i64, String, i64, bool, i64)>,
    non_duplicates: Vec<(i64, i64)>,
    todos: Vec<(i64, String)>,
}

fn text(row: &rusqlite::Row, i: usize) -> rusqlite::Result<String> {
    Ok(row.get::<_, Option<String>>(i)?.unwrap_or_default())
}
fn int(row: &rusqlite::Row, i: usize) -> rusqlite::Result<i64> {
    Ok(row.get::<_, Option<i64>>(i)?.unwrap_or_default())
}
fn real(row: &rusqlite::Row, i: usize) -> rusqlite::Result<f64> {
    Ok(row.get::<_, Option<f64>>(i)?.unwrap_or_default())
}
fn id(row: &rusqlite::Row, i: usize) -> rusqlite::Result<Option<i64>> {
    Ok(row.get::<_, Option<i64>>(i)?.filter(|v| *v != 0))
}

fn each<T>(
    conn: &Connection,
    sql: &str,
    mut f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| f(r))?;
    rows.collect()
}

impl Data {
    fn load(c: &Connection) -> rusqlite::Result<Self> {
        let mut d = Data::default();
        d.persons = each(
            c,
            "select PersonId, PersonIdentity, Reference, Sex, CreatedTime, Security, ChangeTime
             from Persons order by PersonIdentity",
            |r| {
                Ok(Person {
                    id: int(r, 0)?,
                    identity: int(r, 1)?,
                    reference: text(r, 2)?,
                    sex: int(r, 3)?,
                    created: real(r, 4)?,
                    security: int(r, 5)?,
                    changed: real(r, 6)?,
                })
            },
        )?;
        d.identity = d.persons.iter().map(|p| (p.id, p.identity)).collect();
        for (person, name) in each(
            c,
            "select PersonId, NameType, Name, ShowIt, Date, Comment from Names
             order by PersonId, SortOrder",
            |r| {
                Ok((
                    int(r, 0)?,
                    Name {
                        kind: int(r, 1)?,
                        name: text(r, 2)?,
                        shown: int(r, 3)? != 0,
                        date: text(r, 4)?,
                        comment: text(r, 5)?,
                    },
                ))
            },
        )? {
            d.names.entry(person).or_default().push(name);
        }
        d.families = each(
            c,
            "select FamilyId, UseNumber, Security, ChangeTime from Families order by FamilyId",
            |r| Ok((int(r, 0)?, int(r, 1)? != 0, int(r, 2)?, real(r, 3)?)),
        )?;
        for (family, p) in each(
            c,
            "select FamilyId, PersonId, Role, SortOrder, PartnerName, ReplacePartnerName, Relevance
             from Partners order by FamilyId, Role",
            |r| {
                Ok((
                    int(r, 0)?,
                    Partner {
                        person: int(r, 1)?,
                        role: int(r, 2)?,
                        order: int(r, 3)?,
                        name: text(r, 4)?,
                        replace_name: int(r, 5)? != 0,
                        relevance: text(r, 6)?,
                    },
                ))
            },
        )? {
            d.partners.entry(family).or_default().push(p);
        }
        d.children = each(
            c,
            "select PersonId, FamilyId, ChildOrder, FamilyOrder, Relevance from Children",
            |r| {
                Ok(Child {
                    person: int(r, 0)?,
                    family: int(r, 1)?,
                    child_order: int(r, 2)?,
                    family_order: int(r, 3)?,
                    relevance: text(r, 4)?,
                })
            },
        )?;
        d.parent_relations = each(
            c,
            "select ChildId, FamilyId, ParentType, ReplaceParentType, ParentTypeName, PersonId,
             Comment, Date from ParentRelations order by ChildId, FamilyId, SortOrder",
            |r| {
                Ok(ParentRelation {
                    child: int(r, 0)?,
                    family: int(r, 1)?,
                    kind: int(r, 2)?,
                    kind_name: if int(r, 3)? != 0 {
                        text(r, 4)?
                    } else {
                        String::new()
                    },
                    parent: id(r, 5)?,
                    comment: text(r, 6)?,
                    date: text(r, 7)?,
                })
            },
        )?;
        d.witnesses = each(
            c,
            "select ChildId, WitnessId, Comment from WitnessRelations order by ChildId, SortOrder",
            |r| Ok((int(r, 0)?, int(r, 1)?, text(r, 2)?)),
        )?;
        d.note_types = each(c, "select NoteTypeId, Name, ShowName from NoteTypes", |r| {
            Ok((int(r, 0)?, (text(r, 1)?, text(r, 2)?)))
        })?
        .into_iter()
        .collect();
        for n in each(
            c,
            "select NoteId, OwnerId, NoteType, ReplaceNoteName, NoteName, Comment, NoteText, Date,
             Security from Notes order by OwnerId, SortOrder",
            |r| {
                Ok(Note {
                    id: int(r, 0)?,
                    owner: int(r, 1)?,
                    kind: int(r, 2)?,
                    replace_name: int(r, 3)? != 0,
                    name: text(r, 4)?,
                    comment: text(r, 5)?,
                    text: text(r, 6)?,
                    date: text(r, 7)?,
                    security: int(r, 8)?,
                })
            },
        )? {
            d.notes.entry(n.owner).or_default().push(n);
        }
        d.provinces = each(
            c,
            "select ProvinceId, Abbreviation, Name from Provinces",
            |r| Ok((int(r, 0)?, (text(r, 1)?, text(r, 2)?))),
        )?
        .into_iter()
        .collect();
        d.places = each(
            c,
            "select PlaceId, ParentId, See, ShortName, PlaceKind, RSVCode, FullName, Latitude,
             Longitude, Landskap from Places",
            |r| {
                Ok((
                    int(r, 0)?,
                    Place {
                        parent: id(r, 1)?,
                        see: id(r, 2)?,
                        short: text(r, 3)?,
                        kind: text(r, 4)?,
                        rsv: int(r, 5)?,
                        full: text(r, 6)?,
                        lat: real(r, 7)?,
                        lon: real(r, 8)?,
                        landskap: int(r, 9)?,
                    },
                ))
            },
        )?
        .into_iter()
        .collect();
        for (note, p) in each(
            c,
            "select NoteId, SortOrder, PlaceId, PlaceText, Preposition, SuppressPreposition
             from PlaceReferences order by NoteId, SortOrder",
            |r| {
                Ok((
                    int(r, 0)?,
                    PlaceRef {
                        order: int(r, 1)?,
                        place: id(r, 2)?,
                        text: text(r, 3)?,
                        preposition: int(r, 4)?,
                        suppress: int(r, 5)? != 0,
                    },
                ))
            },
        )? {
            d.place_refs.entry(note).or_default().push(p);
        }
        for (owner, s) in each(
            c,
            "select ReferringId, CitationId, ReferenceText, Relevance from SourceReferences
             order by ReferringId, SortOrder",
            |r| {
                Ok((
                    int(r, 0)?,
                    SourceRef {
                        citation: id(r, 1)?,
                        text: text(r, 2)?,
                        relevance: text(r, 3)?,
                    },
                ))
            },
        )? {
            d.source_refs.entry(owner).or_default().push(s);
        }
        d.citations = each(
            c,
            "select CitationId, SourceId, Prefix, Reference, Date, Quality, Quote from Citations",
            |r| {
                Ok((
                    int(r, 0)?,
                    Citation {
                        source: int(r, 1)?,
                        prefix: int(r, 2)?,
                        reference: text(r, 3)?,
                        date: text(r, 4)?,
                        quality: int(r, 5)?,
                        quote: text(r, 6)?,
                        pages: Vec::new(),
                    },
                ))
            },
        )?
        .into_iter()
        .collect();
        for (citation, provider, identity) in each(
            c,
            "select CitationId, Provider, Identity from CitationPages order by CitationId, SortOrder",
            |r| Ok((int(r, 0)?, int(r, 1)?, text(r, 2)?)),
        )? {
            if let Some(c) = d.citations.get_mut(&citation) {
                c.pages.push((provider, identity));
            }
        }
        d.sources = each(
            c,
            "select SourceId, ShortTitle, FullTitle, Author, Publication, ChangeTime from Sources",
            |r| {
                Ok((
                    int(r, 0)?,
                    SourceRecord {
                        short: text(r, 1)?,
                        full: text(r, 2)?,
                        author: text(r, 3)?,
                        publication: text(r, 4)?,
                        changed: real(r, 5)?,
                    },
                ))
            },
        )?
        .into_iter()
        .collect();
        d.source_nodes = each(c, "select NodeId, ParentId, Name from SourceNodes", |r| {
            Ok((int(r, 0)?, (id(r, 1)?, text(r, 2)?)))
        })?
        .into_iter()
        .collect();
        d.media = each(
            c,
            "select NoteId, MediaType, LocalFile, Path, Caption, AltText, Preferred, Latitude,
             Longitude, Dimensions from Multimedia",
            |r| {
                Ok((
                    int(r, 0)?,
                    Media {
                        kind: int(r, 1)?,
                        local: int(r, 2)? != 0,
                        path: text(r, 3)?,
                        caption: text(r, 4)?,
                        alt: text(r, 5)?,
                        preferred: int(r, 6)? != 0,
                        lat: real(r, 7)?,
                        lon: real(r, 8)?,
                        dimensions: text(r, 9)?,
                    },
                ))
            },
        )?
        .into_iter()
        .collect();
        for (owner, l) in each(
            c,
            "select ReferringId, Title, Link, Description from Links order by ReferringId, SortOrder",
            |r| {
                Ok((
                    int(r, 0)?,
                    Link {
                        title: text(r, 1)?,
                        link: text(r, 2)?,
                        description: text(r, 3)?,
                    },
                ))
            },
        )? {
            d.links.entry(owner).or_default().push(l);
        }
        d.annotations = each(c, "select ReferringId, Annotation from Annotations", |r| {
            Ok((int(r, 0)?, text(r, 1)?))
        })?
        .into_iter()
        .collect();
        d.footnotes = each(c, "select ReferringId, Footnote from Footnotes", |r| {
            Ok((int(r, 0)?, text(r, 1)?))
        })?
        .into_iter()
        .collect();
        for (owner, flag) in each(
            c,
            "select ReferringId, FlagId from Flags order by ReferringId, FlagId",
            |r| Ok((int(r, 0)?, int(r, 1)?)),
        )? {
            d.flags.entry(owner).or_default().push(flag);
        }
        d.flag_definitions = each(
            c,
            "select FlagId, FlagText, Color, StandardFlag, FlagGroups from FlagDefinitions
             order by FlagId",
            |r| {
                Ok((
                    int(r, 0)?,
                    text(r, 1)?,
                    int(r, 2)?,
                    int(r, 3)? != 0,
                    int(r, 4)?,
                ))
            },
        )?;
        d.non_duplicates = each(
            c,
            "select FirstPersonId, SecondPersonId from NonDuplicates",
            |r| Ok((int(r, 0)?, int(r, 1)?)),
        )?;
        d.todos = each(
            c,
            "select SortId, Description from Todos order by SortId",
            |r| Ok((int(r, 0)?, text(r, 1)?)),
        )?;
        d.index = Index::new(&d);
        Ok(d)
    }
}

#[derive(Default)]
struct Index {
    /// Child rows by person and by family.
    origins: HashMap<i64, Vec<usize>>,
    children: HashMap<i64, Vec<usize>>,
    /// Parent relations by child and family.
    relations: HashMap<(i64, i64), Vec<usize>>,
    /// A person's own families in Disgen's order.
    households: HashMap<i64, Vec<(i64, i64)>>,
    witnesses: HashMap<i64, Vec<usize>>,
    non_duplicates: HashMap<i64, Vec<i64>>,
    /// Owner of each note, to find the note that holds a picture.
    note_owner: HashMap<i64, i64>,
}

impl Index {
    fn new(d: &Data) -> Self {
        let mut ix = Index::default();
        for (i, c) in d.children.iter().enumerate() {
            ix.origins.entry(c.person).or_default().push(i);
            ix.children.entry(c.family).or_default().push(i);
        }
        for (i, r) in d.parent_relations.iter().enumerate() {
            ix.relations.entry((r.child, r.family)).or_default().push(i);
        }
        for (family, partners) in &d.partners {
            for p in partners {
                ix.households
                    .entry(p.person)
                    .or_default()
                    .push((p.order, *family));
            }
        }
        for list in ix.households.values_mut() {
            list.sort();
        }
        for (i, w) in d.witnesses.iter().enumerate() {
            ix.witnesses.entry(w.0).or_default().push(i);
        }
        for (first, second) in &d.non_duplicates {
            ix.non_duplicates.entry(*first).or_default().push(*second);
        }
        for (owner, notes) in &d.notes {
            for n in notes {
                ix.note_owner.insert(n.id, *owner);
            }
        }
        ix
    }
}

// ---------------------------------------------------------------------------
// GEDCOM 7 output.

#[derive(Default)]
struct Ged {
    text: String,
}

impl Ged {
    /// One line. Text with line breaks continues on CONT lines, as GEDCOM 7
    /// has no line length limit and no CONC.
    fn line(&mut self, level: usize, tag: &str, value: &str) {
        let value = value.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines = value.split('\n');
        self.raw(level, tag, lines.next().unwrap_or(""));
        for more in lines {
            self.raw(level + 1, "CONT", more);
        }
    }
    fn raw(&mut self, level: usize, tag: &str, value: &str) {
        use std::fmt::Write;
        let _ = write!(self.text, "{level} {tag}");
        if !value.is_empty() {
            self.text.push(' ');
            // A leading @ would read as a pointer; GEDCOM 7 doubles it.
            if value.starts_with('@') {
                self.text.push('@');
            }
            self.text.push_str(value);
        }
        self.text.push('\n');
    }
    fn pointer(&mut self, level: usize, tag: &str, xref: &str) {
        use std::fmt::Write;
        let _ = writeln!(self.text, "{level} {tag} {xref}");
    }
    fn record(&mut self, xref: &str, tag: &str, value: &str) {
        use std::fmt::Write;
        let _ = write!(self.text, "0 {xref} {tag}");
        if !value.is_empty() {
            self.text.push(' ');
            if value.starts_with('@') {
                self.text.push('@');
            }
            self.text
                .push_str(&value.replace("\r\n", " ").replace('\n', " "));
        }
        self.text.push('\n');
    }
    fn opt(&mut self, level: usize, tag: &str, value: &str) {
        if !value.trim().is_empty() {
            self.line(level, tag, value);
        }
    }
}

const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

/// `18981217` → `17 DEC 1898`, `19010000` → `1901`, `00000000` → empty.
fn date_part(s: &str) -> String {
    let n = |r: std::ops::Range<usize>| s.get(r).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let (y, m, d) = (n(0..4), n(4..6), n(6..8));
    if y == 0 || y == 9999 {
        return String::new();
    }
    match (m, d) {
        (1..=12, 1..=31) => format!("{d} {} {y}", MONTHS[m - 1]),
        (1..=12, _) => format!("{} {y}", MONTHS[m - 1]),
        _ => y.to_string(),
    }
}

/// Disgen keeps dates as `SORTFROM SORTTO DATE1 DATE2 Qualifier`, eight
/// digits each. Returns the GEDCOM date and an optional phrase.
fn ged_date(raw: &str) -> Option<(String, String)> {
    if raw.len() < 32 || !raw.is_char_boundary(32) {
        return (!raw.trim().is_empty()).then(|| (String::new(), raw.trim().to_owned()));
    }
    let (first, second, qualifier) = (date_part(&raw[16..24]), date_part(&raw[24..32]), &raw[32..]);
    let either = if first.is_empty() {
        second.clone()
    } else {
        first.clone()
    };
    let date = match qualifier {
        "Exact" => either,
        "About" => format!("ABT {either}"),
        "Before" => format!("BEF {}", if second.is_empty() { &first } else { &second }),
        "After" => format!("AFT {either}"),
        "Between" if !first.is_empty() && !second.is_empty() => format!("BET {first} AND {second}"),
        "Calculated" => format!("CAL {either}"),
        "Estimated" => format!("EST {either}"),
        "From" => format!("FROM {either}"),
        "To" => format!("TO {either}"),
        "FromTo" if !first.is_empty() && !second.is_empty() => format!("FROM {first} TO {second}"),
        q if q.starts_with("Interpreted") => {
            return Some((either, q["Interpreted".len()..].to_owned()));
        }
        q if q.starts_with("Phrase") => {
            return Some((String::new(), q["Phrase".len()..].to_owned()));
        }
        q => return Some((either, q.to_owned())),
    };
    let date = date.trim().to_owned();
    (!date.is_empty() && !date.ends_with(' ')).then_some((date, String::new()))
}

/// Delphi time: days since 30 December 1899.
fn delphi(time: f64) -> Option<(String, String)> {
    if time <= 0. {
        return None;
    }
    let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?.and_hms_opt(0, 0, 0)?;
    let t = base + chrono::Duration::seconds((time * 86400.).round() as i64);
    use chrono::{Datelike, Timelike};
    Some((
        format!("{} {} {}", t.day(), MONTHS[t.month0() as usize], t.year()),
        format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second()),
    ))
}

fn mime(path: &str) -> (&'static str, &'static str) {
    let lower = path.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return ("text/html", "ELECTRONIC");
    }
    match lower.rsplit('.').next().unwrap_or("") {
        "jpg" | "jpeg" => ("image/jpeg", "PHOTO"),
        "png" => ("image/png", "PHOTO"),
        "gif" => ("image/gif", "PHOTO"),
        "bmp" => ("image/bmp", "PHOTO"),
        "tif" | "tiff" => ("image/tiff", "PHOTO"),
        "wav" => ("audio/wav", "AUDIO"),
        "mp3" => ("audio/mpeg", "AUDIO"),
        "mp4" => ("video/mp4", "VIDEO"),
        "pdf" => ("application/pdf", "ELECTRONIC"),
        "doc" => ("application/msword", "ELECTRONIC"),
        "docx" => (
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "ELECTRONIC",
        ),
        "txt" => ("text/plain", "ELECTRONIC"),
        _ => ("application/octet-stream", "OTHER"),
    }
}

/// A file path as a GEDCOM 7 URI reference: forward slashes, with spaces
/// and other unsafe characters percent-encoded.
fn file_uri(path: &str) -> String {
    let mut out = String::new();
    for b in path.replace('\\', "/").bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Person ids as Disgen writes them, with two digits for the first nine.
fn indi(identity: i64) -> String {
    format!("@I{identity:02}@")
}

/// How a note type is written.
enum Kind {
    Event(&'static str),
    FamilyRelation,
    Moved,
    Cause,
    Occupation,
    Text,
    Media,
}

fn kind(note_type: i64) -> Kind {
    match note_type {
        0 | 9 => Kind::Event("RESI"),
        1 => Kind::Event("CHR"),
        3 => Kind::Event("BIRT"),
        4 => Kind::Event("BURI"),
        5 => Kind::Cause,
        7 => Kind::Event("DEAT"),
        8 => Kind::Event("DIV"),
        10 => Kind::Event("MARR"),
        11 => Kind::Moved,
        12 => Kind::Event("IMMI"),
        13 => Kind::Event("EMIG"),
        14 | 22 | 23 | 24 => Kind::Media,
        16 => Kind::Occupation,
        28 => Kind::Event("CONF"),
        2 | 6 | 15 | 29 => Kind::FamilyRelation,
        18 | 19 => Kind::Event("EVEN"),
        _ => Kind::Text,
    }
}

struct Export<'a> {
    d: &'a Data,
    ged: Ged,
    /// Files to pack, by their path in the zip.
    files: BTreeMap<String, String>,
    /// Records for links to files and web pages, written after the people.
    link_records: Vec<(String, &'a Link)>,
}

impl<'a> Export<'a> {
    fn new(d: &'a Data) -> Self {
        Self {
            d,
            ged: Ged::default(),
            files: BTreeMap::new(),
            link_records: Vec::new(),
        }
    }

    fn person_xref(&self, id: i64) -> Option<String> {
        self.d.identity.get(&id).map(|i| indi(*i))
    }

    fn write_all(&mut self) {
        self.header();
        for p in &self.d.persons {
            self.person(p);
        }
        for f in &self.d.families {
            self.family(*f);
        }
        let d = self.d;
        for (id, s) in &d.sources {
            self.source(*id, s);
        }
        let mut media: Vec<_> = d.media.keys().copied().collect();
        media.sort();
        for id in media {
            self.media_record(id);
        }
        for (xref, link) in std::mem::take(&mut self.link_records) {
            self.link_record(&xref, link);
        }
        for (id, place) in &d.places {
            self.place_record(*id, place);
        }
        for (id, text, color, standard, groups) in &d.flag_definitions {
            self.ged.record(&format!("@FLAG{id}@"), "_FLAGDEF", "");
            self.ged.opt(1, "NAME", text);
            if *color != 0 {
                self.ged.raw(1, "_COLOR", &color.to_string());
            }
            if *standard {
                self.ged.raw(1, "_STANDARD", "Y");
            }
            if *groups != 0 {
                self.ged.raw(1, "_GROUPS", &groups.to_string());
            }
        }
        for (id, text) in &d.todos {
            let text = text.replace("\r\n", "\n");
            let mut lines = text.split('\n');
            self.ged
                .record(&format!("@TODO{id}@"), "SNOTE", lines.next().unwrap_or(""));
            for line in lines {
                self.ged.raw(1, "CONT", line);
            }
            self.ged.raw(1, "_TODO", "Y");
        }
        self.ged.raw(0, "TRLR", "");
    }

    fn header(&mut self) {
        let g = &mut self.ged;
        g.raw(0, "HEAD", "");
        g.raw(1, "GEDC", "");
        g.raw(2, "VERS", "7.0");
        g.raw(1, "SCHMA", "");
        for tag in EXTENSIONS {
            g.raw(
                2,
                "TAG",
                &format!(
                    "{tag} https://github.com/janne/gedcompadre/blob/main/docs/disged.md#{}",
                    tag.trim_start_matches('_').to_lowercase()
                ),
            );
        }
        g.raw(1, "SOUR", "DISGED");
        g.raw(2, "VERS", crate::version());
        g.raw(2, "NAME", "disged (Gedcompadre)");
        let now = chrono::Local::now();
        g.raw(
            1,
            "DATE",
            &now.format("%-d %b %Y").to_string().to_uppercase(),
        );
        g.raw(2, "TIME", &now.format("%H:%M:%S").to_string());
        g.raw(1, "LANG", "sv");
        // Gedcompadre starts at the first person entered, usually the researcher.
        if let Some(first) = self.d.persons.first() {
            g.pointer(1, "_HOME", &indi(first.identity));
        }
        g.raw(1, "NOTE", "Exporterad från Disgen med disged");
    }

    fn change(&mut self, level: usize, tag: &str, time: f64) {
        if let Some((date, time)) = delphi(time) {
            self.ged.raw(level, tag, "");
            self.ged.raw(level + 1, "DATE", &date);
            self.ged.raw(level + 2, "TIME", &time);
        }
    }

    fn date(&mut self, level: usize, raw: &str) {
        if let Some((date, phrase)) = ged_date(raw) {
            self.ged.raw(level, "DATE", &date);
            self.ged.opt(level + 1, "PHRASE", &phrase);
        }
    }

    fn place(&mut self, level: usize, r: &PlaceRef) {
        let place = r
            .place
            .and_then(|id| self.d.places.get(&id).map(|p| (id, p)));
        let name = match place {
            Some((_, p)) if !p.full.is_empty() => p.full.clone(),
            Some((_, p)) => p.short.clone(),
            None => r.text.clone(),
        };
        if name.trim().is_empty() && place.is_none() {
            return;
        }
        self.ged.line(level, "PLAC", &name);
        if let Some((id, p)) = place {
            if p.lat != 0. || p.lon != 0. {
                self.map(level + 1, p.lat, p.lon);
            }
            self.ged.pointer(level + 1, "_PLACE", &format!("@P{id}@"));
            if !r.text.is_empty() {
                self.ged.line(level + 1, "NOTE", &r.text);
            }
        }
        if r.preposition != 0 || r.suppress {
            self.ged.raw(
                level + 1,
                "_PREPOSITION",
                &format!("{}{}", r.preposition, if r.suppress { " N" } else { "" }),
            );
        }
    }

    fn map(&mut self, level: usize, lat: f64, lon: f64) {
        self.ged.raw(level, "MAP", "");
        let ns = if lat < 0. { 'S' } else { 'N' };
        let ew = if lon < 0. { 'W' } else { 'E' };
        self.ged
            .raw(level + 1, "LATI", &format!("{ns}{:.6}", lat.abs()));
        self.ged
            .raw(level + 1, "LONG", &format!("{ew}{:.6}", lon.abs()));
    }

    fn citations(&mut self, level: usize, owner: i64) {
        let d = self.d;
        for s in d.source_refs.get(&owner).into_iter().flatten() {
            if let Some(c) = s.citation.and_then(|id| d.citations.get(&id)) {
                self.ged.pointer(level, "SOUR", &format!("@S{}@", c.source));
                let page = if c.prefix == 1 {
                    format!("sid {}", c.reference)
                } else {
                    c.reference.clone()
                };
                self.ged.opt(level + 1, "PAGE", &page);
                if !c.date.is_empty() || !c.quote.is_empty() {
                    self.ged.raw(level + 1, "DATA", "");
                    self.date(level + 2, &c.date);
                    self.ged.opt(level + 2, "TEXT", &c.quote);
                }
                if (1..=4).contains(&c.quality) {
                    self.ged
                        .raw(level + 1, "QUAY", &(c.quality - 1).min(3).to_string());
                }
                for (provider, identity) in &c.pages {
                    self.ged.line(level + 1, "_IMAGE", identity);
                    let name = match provider {
                        1 => "ArkivDigital".to_owned(),
                        2 => "Riksarkivet".to_owned(),
                        n => n.to_string(),
                    };
                    self.ged.raw(level + 2, "TYPE", &name);
                }
            } else {
                // GEDCOM 7 has no free-text sources; the text goes in PAGE
                // under the void pointer.
                self.ged.pointer(level, "SOUR", "@VOID@");
                self.ged.line(level + 1, "PAGE", &s.text);
            }
            self.ged.opt(level + 1, "_RELEVANCE", &s.relevance);
        }
    }

    /// The text of a note together with its annotations and footnotes.
    fn note_text(&self, n: &Note) -> String {
        let mut text = n.text.trim_end().to_owned();
        for extra in [self.d.footnotes.get(&n.id), self.d.annotations.get(&n.id)]
            .into_iter()
            .flatten()
        {
            let extra = extra.trim_end();
            if !extra.is_empty() {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(extra);
            }
        }
        text
    }

    /// Notes, events and media of a person, family or place.
    fn notes(&mut self, owner: i64, level: usize) {
        let d = self.d;
        let Some(notes) = d.notes.get(&owner) else {
            return;
        };
        let causes: Vec<&Note> = notes
            .iter()
            .filter(|n| matches!(kind(n.kind), Kind::Cause))
            .collect();
        let mut cause_written = false;
        let mut media = Vec::new();
        for n in notes {
            match kind(n.kind) {
                Kind::Media => {
                    if d.media.contains_key(&n.id) {
                        media.push(n.id);
                    } else {
                        self.text_note(level, n);
                    }
                }
                Kind::Text => self.text_note(level, n),
                Kind::Cause => {}
                Kind::Moved => {
                    let refs = d.place_refs.get(&n.id);
                    let at = |order| refs.into_iter().flatten().find(|r| r.order == order);
                    self.event(level, "EMIG", "", n, at(0), &[]);
                    self.event(level, "IMMI", "", n, at(1), &[]);
                }
                Kind::Occupation => {
                    let value = n.text.replace("\r\n", " ").replace('\n', " ");
                    let place = d.place_refs.get(&n.id).and_then(|r| r.first());
                    self.event(level, "OCCU", value.trim(), n, place, &[]);
                }
                Kind::FamilyRelation => {
                    let place = d.place_refs.get(&n.id).and_then(|r| r.first());
                    self.event(level, "EVEN", "", n, place, &[]);
                }
                Kind::Event(tag) => {
                    let place = d.place_refs.get(&n.id).and_then(|r| r.first());
                    let mut extra: &[&Note] = &[];
                    if tag == "DEAT" && !cause_written {
                        extra = &causes;
                        cause_written = true;
                    }
                    self.event(level, tag, "", n, place, extra);
                }
            }
        }
        if !cause_written && !causes.is_empty() {
            self.ged.raw(level, "DEAT", "");
            for c in &causes {
                self.ged.line(level + 1, "CAUS", &self.note_text(c));
                self.citations(level + 1, c.id);
            }
        }
        for id in media {
            self.ged.pointer(level, "OBJE", &format!("@O{id}@"));
            if d.media[&id].preferred {
                self.ged.raw(level + 1, "_PRIM", "Y");
            }
        }
    }

    /// Disgen's links to files and web pages, kept as media records.
    fn links(&mut self, owner: i64, level: usize) {
        for (i, link) in self.d.links.get(&owner).into_iter().flatten().enumerate() {
            let xref = format!("@L{owner}_{i}@");
            self.ged.pointer(level, "OBJE", &xref);
            self.link_records.push((xref, link));
        }
    }

    fn type_name(&self, n: &Note) -> String {
        if n.replace_name && !n.name.is_empty() {
            return n.name.clone();
        }
        match n.kind {
            0 => "Adress".into(),
            2 | 6 | 15 | 29 => format!(
                "Relation - {}",
                self.d.note_types.get(&n.kind).map_or("", |t| t.0.as_str())
            ),
            18 | 19 => self
                .d
                .note_types
                .get(&n.kind)
                .map_or(String::new(), |t| t.0.clone()),
            _ => String::new(),
        }
    }

    fn event(
        &mut self,
        level: usize,
        tag: &str,
        value: &str,
        n: &Note,
        place: Option<&PlaceRef>,
        causes: &[&Note],
    ) {
        self.ged.line(level, tag, value);
        let l = level + 1;
        let name = self.type_name(n);
        // Disgen shows the comment after the event, which GEDCOM calls TYPE.
        let type_text = match (name.is_empty(), n.comment.trim().is_empty()) {
            (false, false) => format!("{name} {}", n.comment.trim()),
            (false, true) => name,
            (true, _) => n.comment.trim().to_owned(),
        };
        self.ged.opt(l, "TYPE", &type_text);
        self.date(l, &n.date);
        if let Some(r) = place {
            self.place(l, r);
        }
        for c in causes {
            self.ged.line(l, "CAUS", &self.note_text(c));
            self.citations(l, c.id);
        }
        if !matches!(kind(n.kind), Kind::Occupation) {
            let text = self.note_text(n);
            self.ged.opt(l, "NOTE", &text);
        } else {
            let mut text = String::new();
            for extra in [self.d.footnotes.get(&n.id), self.d.annotations.get(&n.id)]
                .into_iter()
                .flatten()
            {
                text.push_str(extra);
            }
            self.ged.opt(l, "NOTE", &text);
            if n.text.contains('\n') {
                self.ged.line(l, "NOTE", &n.text);
            }
        }
        // Moves write the same note twice; only the first place belongs to each.
        if let Some(refs) = self.d.place_refs.get(&n.id) {
            for r in refs.iter().skip(1) {
                if !matches!(kind(n.kind), Kind::Moved) {
                    self.ged.line(l, "_PLACE", "");
                    self.place(l + 1, r);
                }
            }
        }
        self.citations(l, n.id);
        if n.security != 0 {
            self.ged.raw(l, "RESN", "PRIVACY");
        }
    }

    fn text_note(&mut self, level: usize, n: &Note) {
        let text = self.note_text(n);
        self.ged.line(level, "NOTE", &text);
        let l = level + 1;
        if n.kind != 20
            && let Some((name, _)) = self.d.note_types.get(&n.kind)
        {
            self.ged.raw(l, "_TYPE", name);
        }
        if n.replace_name {
            self.ged.opt(l, "_COMMENT", &n.name);
        }
        self.ged.opt(l, "_COMMENT", &n.comment);
        if let Some((date, phrase)) = ged_date(&n.date) {
            self.ged.raw(l, "_DATE", &date);
            self.ged.opt(l + 1, "PHRASE", &phrase);
        }
        if let Some(refs) = self.d.place_refs.get(&n.id) {
            for r in refs {
                self.ged.raw(l, "_PLACE", "");
                self.place(l + 1, r);
            }
        }
        self.citations(l, n.id);
        if n.security != 0 {
            self.ged.raw(l, "RESN", "PRIVACY");
        }
    }

    fn person(&mut self, p: &Person) {
        let d = self.d;
        self.ged.record(&indi(p.identity), "INDI", "");
        if p.security != 0 {
            self.ged.raw(1, "RESN", "PRIVACY");
        }
        let names = d.names.get(&p.id).cloned().unwrap_or_default();
        let given: Vec<String> = names
            .iter()
            .filter(|n| n.kind != 2)
            .map(|n| {
                if n.kind == 1 {
                    format!("{}*", n.name)
                } else {
                    n.name.clone()
                }
            })
            .collect();
        let surnames: Vec<&str> = names
            .iter()
            .filter(|n| n.kind == 2)
            .map(|n| n.name.as_str())
            .collect();
        let full = format!("{} /{}/", given.join(" "), surnames.join(" "));
        self.ged.line(1, "NAME", full.trim_start());
        self.ged.opt(2, "GIVN", &given.join(" "));
        self.ged.opt(2, "SURN", &surnames.join(" "));
        for n in &names {
            if !n.shown {
                self.ged.line(2, "_HIDDEN", &n.name);
            }
            if !n.date.is_empty() || !n.comment.is_empty() {
                self.ged
                    .line(2, "_COMMENT", &format!("{}: {}", n.name, n.comment));
                if let Some((date, phrase)) = ged_date(&n.date) {
                    self.ged.raw(3, "_DATE", &date);
                    self.ged.opt(4, "PHRASE", &phrase);
                }
            }
            if n.kind > 2 {
                self.ged.line(2, "_TYPE", &format!("{} {}", n.kind, n.name));
            }
        }
        self.ged.raw(
            1,
            "SEX",
            match p.sex {
                0 => "F",
                1 => "M",
                _ => "U",
            },
        );
        if !p.reference.is_empty() {
            self.ged.line(1, "REFN", &p.reference);
            self.ged.raw(2, "TYPE", "Disgen");
        }
        if let Some(text) = d.annotations.get(&p.id).filter(|t| !t.trim().is_empty()) {
            self.ged.line(1, "NOTE", text.trim_end());
        }
        self.notes(p.id, 1);
        self.links(p.id, 1);
        self.parents(p);
        for (_, f) in d.index.households.get(&p.id).into_iter().flatten() {
            self.ged.pointer(1, "FAMS", &format!("@F{f}@"));
        }
        for &i in d.index.witnesses.get(&p.id).into_iter().flatten() {
            let (_, witness, comment) = &d.witnesses[i];
            if let Some(x) = self.person_xref(*witness) {
                self.ged.pointer(1, "ASSO", &x);
                self.ged.raw(2, "ROLE", "WITN");
                self.ged.opt(2, "NOTE", comment);
            }
        }
        for flag in d.flags.get(&p.id).into_iter().flatten() {
            self.ged.pointer(1, "_FLAG", &format!("@FLAG{flag}@"));
        }
        for second in d.index.non_duplicates.get(&p.id).into_iter().flatten() {
            if let Some(x) = self.person_xref(*second) {
                self.ged.pointer(1, "_NODUP", &x);
            }
        }
        self.change(1, "CREA", p.created);
        self.change(1, "CHAN", p.changed);
    }

    fn parents(&mut self, p: &Person) {
        let d = self.d;
        let mut origins: Vec<&Child> = d
            .index
            .origins
            .get(&p.id)
            .into_iter()
            .flatten()
            .map(|&i| &d.children[i])
            .collect();
        origins.sort_by_key(|c| c.family_order);
        for c in origins {
            let xref = format!("@F{}@", c.family);
            let relations: Vec<&ParentRelation> = d
                .index
                .relations
                .get(&(p.id, c.family))
                .into_iter()
                .flatten()
                .map(|&i| &d.parent_relations[i])
                .collect();
            let worst = relations.iter().map(|r| r.kind).max().unwrap_or(0);
            if worst == 1 {
                let roles: Vec<i64> = relations
                    .iter()
                    .filter(|r| r.kind == 1)
                    .filter_map(|r| {
                        let partners = d.partners.get(&c.family)?;
                        partners
                            .iter()
                            .find(|x| Some(x.person) == r.parent)
                            .map(|x| x.role)
                    })
                    .collect();
                self.ged.raw(1, "ADOP", "");
                // Both parents usually carry the same date and comment.
                let mut seen = HashSet::new();
                for r in relations.iter().filter(|r| r.kind == 1) {
                    if seen.insert((&r.date, &r.comment)) {
                        self.date(2, &r.date);
                        self.ged.opt(2, "NOTE", &r.comment);
                    }
                }
                self.ged.pointer(2, "FAMC", &xref);
                let who = match (roles.contains(&0), roles.contains(&1)) {
                    (true, false) => "HUSB",
                    (false, true) => "WIFE",
                    _ => "BOTH",
                };
                self.ged.raw(3, "ADOP", who);
            }
            self.ged.pointer(1, "FAMC", &xref);
            match worst {
                0 => {}
                1 => self.ged.raw(2, "PEDI", "ADOPTED"),
                3 => {
                    self.ged.raw(2, "PEDI", "FOSTER");
                    self.ged.raw(3, "PHRASE", "Fosterbarn");
                }
                n => {
                    self.ged.raw(2, "PEDI", "OTHER");
                    self.ged
                        .raw(3, "PHRASE", &format!("Disgen föräldratyp {n}"));
                }
            }
            for r in relations.iter().filter(|r| r.kind != 1) {
                let parent = r
                    .parent
                    .and_then(|id| self.person_xref(id))
                    .unwrap_or_default();
                let mut note = String::new();
                if !r.kind_name.is_empty() {
                    note.push_str(&r.kind_name);
                }
                if !r.comment.is_empty() {
                    if !note.is_empty() {
                        note.push_str(": ");
                    }
                    note.push_str(&r.comment);
                }
                if let Some((date, phrase)) = ged_date(&r.date) {
                    note.push_str(&format!(" ({date}{phrase})"));
                }
                if !note.trim().is_empty() {
                    self.ged
                        .line(2, "NOTE", format!("{parent} {}", note.trim()).trim());
                }
            }
            self.ged.opt(2, "_RELEVANCE", &c.relevance);
        }
    }

    fn family(&mut self, (id, use_number, security, changed): (i64, bool, i64, f64)) {
        let d = self.d;
        self.ged.record(&format!("@F{id}@"), "FAM", "");
        if security != 0 {
            self.ged.raw(1, "RESN", "PRIVACY");
        }
        for p in d.partners.get(&id).into_iter().flatten() {
            let Some(x) = self.person_xref(p.person) else {
                continue;
            };
            self.ged
                .pointer(1, if p.role == 0 { "HUSB" } else { "WIFE" }, &x);
            if p.replace_name {
                self.ged.opt(2, "_PARTNER_NAME", &p.name);
            }
            self.ged.opt(2, "_RELEVANCE", &p.relevance);
        }
        let mut kids: Vec<&Child> = d
            .index
            .children
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&i| &d.children[i])
            .collect();
        kids.sort_by_key(|c| c.child_order);
        for c in kids {
            if let Some(x) = self.person_xref(c.person) {
                self.ged.pointer(1, "CHIL", &x);
            }
        }
        if let Some(text) = d.annotations.get(&id).filter(|t| !t.trim().is_empty()) {
            self.ged.line(1, "NOTE", text.trim_end());
        }
        self.notes(id, 1);
        self.links(id, 1);
        for flag in d.flags.get(&id).into_iter().flatten() {
            self.ged.pointer(1, "_FLAG", &format!("@FLAG{flag}@"));
        }
        if use_number {
            self.ged.raw(1, "_USENUMBER", "Y");
        }
        self.change(1, "CHAN", changed);
    }

    fn source(&mut self, id: i64, s: &SourceRecord) {
        self.ged.record(&format!("@S{id}@"), "SOUR", "");
        let title = if s.full.is_empty() { &s.short } else { &s.full };
        self.ged.opt(1, "TITL", title);
        self.ged.opt(1, "ABBR", &s.short);
        self.ged.opt(1, "AUTH", &s.author);
        self.ged.opt(1, "PUBL", &s.publication);
        let mut group = Vec::new();
        let mut node = self.d.source_nodes.get(&id).and_then(|n| n.0);
        while let Some((parent, name)) = node.and_then(|n| self.d.source_nodes.get(&n)) {
            if parent.is_some() {
                group.push(name.as_str());
            }
            node = *parent;
        }
        group.reverse();
        self.ged.opt(1, "_GROUP", &group.join(" / "));
        if let Some(text) = self.d.annotations.get(&id).filter(|t| !t.trim().is_empty()) {
            self.ged.line(1, "NOTE", text.trim_end());
        }
        self.notes(id, 1);
        self.change(1, "CHAN", s.changed);
    }

    fn media_record(&mut self, id: i64) {
        let d = self.d;
        let m = &d.media[&id];
        let path = m.path.replace('\\', "/");
        let packed = if m.local {
            let name = in_dgpic(&path);
            self.files.insert(name.clone(), name.clone());
            name
        } else {
            path.clone()
        };
        self.ged.record(&format!("@O{id}@"), "OBJE", "");
        let uri = if m.local {
            file_uri(&packed)
        } else {
            packed.clone()
        };
        self.ged.raw(1, "FILE", &uri);
        let (form, medi) = mime(&packed);
        self.ged.raw(2, "FORM", form);
        let medi = match (m.kind, medi) {
            (1, _) => "AUDIO",
            (_, m) => m,
        };
        self.ged.raw(3, "MEDI", medi);
        self.ged.opt(2, "TITL", &m.caption);
        self.ged.opt(1, "_ALT", &m.alt);
        self.ged.opt(1, "_DIM", &m.dimensions);
        if m.lat != 0. || m.lon != 0. {
            self.ged.raw(1, "_PLACE", "");
            self.map(2, m.lat, m.lon);
        }
        // The note that holds the picture can carry text, date, place and sources.
        let note = d
            .index
            .note_owner
            .get(&id)
            .and_then(|owner| d.notes[owner].iter().find(|n| n.id == id));
        if let Some(n) = note {
            let text = self.note_text(n);
            self.ged.opt(1, "NOTE", &text);
            if let Some((name, _)) = d.note_types.get(&n.kind) {
                self.ged.raw(1, "_TYPE", name);
            }
            if n.replace_name {
                self.ged.opt(1, "_COMMENT", &n.name);
            }
            self.ged.opt(1, "_COMMENT", &n.comment);
            if let Some((date, phrase)) = ged_date(&n.date) {
                self.ged.raw(1, "_DATE", &date);
                self.ged.opt(2, "PHRASE", &phrase);
            }
            if let Some(refs) = d.place_refs.get(&n.id) {
                for r in refs {
                    self.ged.raw(1, "_PLACE", "");
                    self.place(2, r);
                }
            }
            self.citations(1, n.id);
            if n.security != 0 {
                self.ged.raw(1, "RESN", "PRIVACY");
            }
        }
    }

    fn link_record(&mut self, xref: &str, link: &Link) {
        let target = link.link.replace('\\', "/");
        let web = target.contains("://");
        self.ged.record(xref, "OBJE", "");
        let file = if web {
            target.clone()
        } else {
            let name = in_dgpic(&target);
            self.files.insert(name.clone(), name.clone());
            file_uri(&name)
        };
        self.ged.raw(1, "FILE", &file);
        let (form, medi) = mime(&target);
        self.ged.raw(2, "FORM", form);
        self.ged.raw(3, "MEDI", medi);
        self.ged.opt(2, "TITL", &link.title);
        self.ged.opt(1, "NOTE", &link.description);
        if !web {
            self.ged.line(1, "_LINK", &link.link);
        }
    }

    fn place_record(&mut self, id: i64, p: &Place) {
        let d = self.d;
        if p.parent.is_none() && p.short.starts_with("---") {
            return;
        }
        self.ged.record(&format!("@P{id}@"), "_PLACE", "");
        self.ged.opt(1, "NAME", &p.short);
        self.ged.opt(1, "_KIND", &p.kind);
        if !p.full.is_empty() && p.full != p.short {
            self.ged.line(1, "PLAC", &p.full);
        }
        if let Some(parent) = p
            .parent
            .filter(|x| d.places.get(x).is_some_and(|q| !q.short.starts_with("---")))
        {
            self.ged.pointer(1, "_PARENT", &format!("@P{parent}@"));
        }
        if let Some(see) = p.see {
            self.ged.pointer(1, "_SEE", &format!("@P{see}@"));
        }
        if p.lat != 0. || p.lon != 0. {
            self.map(1, p.lat, p.lon);
        }
        if p.rsv != 0 {
            self.ged.raw(1, "_RSV", &p.rsv.to_string());
        }
        if let Some((abbr, name)) = d.provinces.get(&p.landskap).filter(|_| p.landskap != 0) {
            self.ged.line(1, "_LANDSKAP", name);
            self.ged.opt(2, "ABBR", abbr);
        }
        if let Some(text) = d.annotations.get(&id).filter(|t| !t.trim().is_empty()) {
            self.ged.line(1, "NOTE", text.trim_end());
        }
        self.notes(id, 1);
    }
}

// ---------------------------------------------------------------------------
// GEDZIP.

/// Where a file Disgen refers to lies inside DgPic, kept with its subfolders
/// (`Album/Porträtt.jpg`) so files with the same name in different folders
/// stay apart. A full path into some DgPic folder keeps the part after it;
/// any other full path only its file name.
fn in_dgpic(path: &str) -> String {
    let path = path.replace('\\', "/");
    let lower = path.to_lowercase();
    if let Some(at) = lower.rfind("/dgpic/") {
        return path[at + "/dgpic/".len()..].to_owned();
    }
    let absolute = path.starts_with('/') || path.get(1..2) == Some(":");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if absolute || parts.iter().any(|p| *p == "..") {
        return parts.last().copied().unwrap_or_default().to_owned();
    }
    parts.join("/")
}

/// File names compared without case, and with "å" the same whether it is
/// stored as one character or as "a" and a ring, as macOS can do.
fn file_key(name: &str) -> String {
    icu_normalizer::ComposingNormalizer::new_nfc()
        .normalize(name)
        .to_lowercase()
}

struct Report {
    packed: usize,
    missing: Vec<String>,
}

fn write_gedzip(
    out: &Path,
    ged: &str,
    files: &BTreeMap<String, String>,
    source: &Source,
) -> Result<Report> {
    use zip::write::SimpleFileOptions;
    // Look files up by lower-case name: Disgen on Windows ignores case.
    let wanted: HashMap<String, &String> = files.keys().map(|k| (file_key(k), k)).collect();
    let tmp = out.with_extension("gdz.tmp");
    let mut zip =
        zip::ZipWriter::new(fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("gedcom.ged", options).map_err(err)?;
    zip.write_all(ged.as_bytes()).map_err(err)?;
    let mut found = HashSet::new();
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    match &source.media {
        MediaStore::Zip(path) => {
            let mut archive =
                zip::ZipArchive::new(fs::File::open(path).map_err(err)?).map_err(err)?;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).map_err(err)?;
                let name = entry.name().replace('\\', "/");
                let Some(rest) = name
                    .split_once('/')
                    .filter(|(dir, _)| dir.eq_ignore_ascii_case("DgPic"))
                    .map(|(_, rest)| file_key(rest))
                else {
                    continue;
                };
                if let Some(key) = wanted.get(&rest)
                    && found.insert((*key).clone())
                {
                    zip.start_file(key.as_str(), stored).map_err(err)?;
                    let mut buf = Vec::new();
                    entry.read_to_end(&mut buf).map_err(err)?;
                    zip.write_all(&buf).map_err(err)?;
                }
            }
        }
        MediaStore::Dir(dir) => {
            // Every file in DgPic and its subfolders, by its path inside DgPic.
            let mut listing: HashMap<String, PathBuf> = HashMap::new();
            let mut folders = vec![(dir.clone(), String::new())];
            while let Some((folder, prefix)) = folders.pop() {
                for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                    let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                    match entry.file_type() {
                        Ok(t) if t.is_dir() => folders.push((entry.path(), format!("{name}/"))),
                        Ok(t) if t.is_file() => {
                            listing.insert(file_key(&name), entry.path());
                        }
                        _ => {}
                    }
                }
            }
            for (lower, key) in &wanted {
                if let Some(path) = listing.get(lower) {
                    zip.start_file(key.as_str(), stored).map_err(err)?;
                    zip.write_all(&fs::read(path).map_err(err)?).map_err(err)?;
                    found.insert((*key).clone());
                }
            }
        }
    }
    zip.finish().map_err(err)?;
    fs::rename(&tmp, out).map_err(|e| format!("{}: {e}", out.display()))?;
    let missing = files
        .keys()
        .filter(|k| !found.contains(*k))
        .cloned()
        .collect();
    Ok(Report {
        packed: found.len(),
        missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny Disgen database with the columns disged reads.
    fn disgen() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        fill(&c);
        c
    }

    fn fill(c: &Connection) {
        c.execute_batch(
            "create table Persons(PersonId, PersonIdentity, Reference, Sex, CreatedTime, Security, ChangeTime);
             create table Names(PersonId, SortOrder, NameType, Name, ShowIt, Date, Comment);
             create table Families(FamilyId, UseNumber, Security, ChangeTime);
             create table Partners(FamilyId, PersonId, Role, SortOrder, PartnerName, ReplacePartnerName, Relevance);
             create table Children(PersonId, FamilyId, ChildOrder, FamilyOrder, Relevance);
             create table ParentRelations(ChildId, FamilyId, SortOrder, ParentType, ReplaceParentType, ParentTypeName, PersonId, Comment, Date);
             create table WitnessRelations(ChildId, WitnessId, SortOrder, Comment);
             create table NoteTypes(NoteTypeId, Name, ShowName);
             create table Notes(NoteId, OwnerId, SortOrder, NoteType, ReplaceNoteName, NoteName, Comment, NoteText, Date, Security);
             create table Provinces(ProvinceId, Abbreviation, Name);
             create table Places(PlaceId, ParentId, See, ShortName, PlaceKind, RSVCode, FullName, Latitude, Longitude, Landskap);
             create table PlaceReferences(NoteId, SortOrder, PlaceId, PlaceText, Preposition, SuppressPreposition);
             create table SourceReferences(ReferringId, SortOrder, CitationId, ReferenceText, Relevance);
             create table Citations(CitationId, SourceId, Prefix, Reference, Date, Quality, Quote);
             create table CitationPages(CitationId, SortOrder, Provider, Identity);
             create table Sources(SourceId, ShortTitle, FullTitle, Author, Publication, ChangeTime);
             create table SourceNodes(NodeId, ParentId, Name);
             create table Multimedia(NoteId, MediaType, LocalFile, Path, Caption, AltText, Preferred, Latitude, Longitude, Dimensions);
             create table Links(ReferringId, SortOrder, Title, Link, Description);
             create table Annotations(ReferringId, Annotation);
             create table Footnotes(ReferringId, Footnote);
             create table Flags(ReferringId, FlagId);
             create table FlagDefinitions(FlagId, FlagText, Color, StandardFlag, FlagGroups);
             create table NonDuplicates(FirstPersonId, SecondPersonId);
             create table Todos(SortId, Description);
             insert into NoteTypes values (3, 'Född', 'Födelse'), (11, 'Flyttade', 'Flyttade'), (20, 'Text', 'Text'), (22, 'Bild', 'Bild');
             insert into Persons values (10, 2, '1:2', 0, 41231.6875, 0, 44597.5);
             insert into Names values (10, 0, 0, 'Rut', 1, '', ''), (10, 1, 1, 'Ingeborg', 1, '', ''), (10, 2, 2, 'Andersson', 1, '', '');
             insert into Places values (5, null, null, 'Bergshyttan', 'By', 0, 'Bergshyttan, Folkärna (W)', 60.15, 16.31, 0),
                                       (6, null, null, 'Möklinta (U)', '', 198108, 'Möklinta (U)', 0, 0, 22);
             insert into Provinces values (22, 'Väsm', 'Västmanland');
             insert into Notes values (100, 10, 0, 3, 0, '', 'kl 11:30', '', '18981217189812171898121700000000Exact', 0),
                                      (101, 10, 1, 20, 0, '', '', 'enl. Sveriges Befolkning 1990' || char(13, 10, 13, 10) || '1898-12-17', '', 0),
                                      (102, 10, 2, 11, 0, '', '', '', '19010113190101131901011300000000Exact', 0),
                                      (103, 10, 3, 22, 0, '', '', '', '', 0);
             insert into PlaceReferences values (100, 0, 5, '', 0, 0), (102, 1, 6, '', 0, 0);
             insert into SourceReferences values (100, 0, null, 'Folkärna Dopbok C:8', ''), (102, 0, 7, '', '');
             insert into Sources values (8, 'Möklinta AIIa:2', '', '', '', 0);
             insert into Citations values (7, 8, 1, '662 / Bild 2690', '', 0, '');
             insert into Multimedia values (103, 0, 1, 'Ingeborg 90 år.jpg', 'Porträtt', '', 1, 0, 0, '');",
        )
        .unwrap();
    }

    #[test]
    fn exports_a_data_folder_and_a_backup_with_their_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Min datamapp");
        std::fs::create_dir_all(folder.join("Data")).unwrap();
        std::fs::create_dir_all(folder.join("DgPic")).unwrap();
        fill(&Connection::open(folder.join("Data").join("disgen.db")).unwrap());
        std::fs::write(folder.join("DgPic").join("Ingeborg 90 år.jpg"), b"bild").unwrap();
        assert!(is_folder(&folder) && !is_folder(dir.path()));

        let out = dir.path().join("ut.gdz");
        let summary = export(&folder, &out).unwrap();
        assert_eq!((summary.persons, summary.packed), (1, 1));
        let (_, name, db) = crate::archive::open_zip(&out).unwrap();
        assert_eq!(name, "gedcom.ged");
        assert_eq!(db.people["@I02@"].media[0].file, "Ingeborg 90 år.jpg");

        // A backup made by Disgen holds the same folders in a zip file.
        let backup = dir.path().join("DG2025_Min datamapp.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&backup).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("Data/disgen.db", options).unwrap();
        zip.write_all(&fs::read(folder.join("Data").join("disgen.db")).unwrap())
            .unwrap();
        zip.start_file("DgPic/Ingeborg 90 år.jpg", options).unwrap();
        zip.write_all(b"bild").unwrap();
        zip.finish().unwrap();
        assert!(is_backup(&backup) && !is_backup(&out));
        let again = dir.path().join("igen.gdz");
        assert_eq!(export(&backup, &again).unwrap().packed, 1);
        // Disgen's own files are only read.
        assert_eq!(
            fs::read(folder.join("DgPic").join("Ingeborg 90 år.jpg")).unwrap(),
            b"bild"
        );
        // "å" stored as "a" and a ring, as macOS can do, still matches.
        assert_eq!(file_key("Ingeborg 90 A\u{30a}r.JPG"), file_key("ingeborg 90 år.jpg"));
    }

    #[test]
    fn keeps_pictures_in_subfolders_of_dgpic_apart() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Datamapp");
        std::fs::create_dir_all(folder.join("Data")).unwrap();
        for sub in ["Album", "Släkt"] {
            std::fs::create_dir_all(folder.join("DgPic").join(sub)).unwrap();
            std::fs::write(folder.join("DgPic").join(sub).join("Porträtt.jpg"), sub).unwrap();
        }
        let c = Connection::open(folder.join("Data").join("disgen.db")).unwrap();
        fill(&c);
        // Two people's pictures share a name in different folders; a third is missing.
        c.execute_batch(
            "update Multimedia set Path = 'Album\\Porträtt.jpg' where NoteId = 103;
             insert into Persons values (11, 3, '', 1, 0, 0, 0);
             insert into Notes values (104, 11, 0, 22, 0, '', '', '', '', 0),
                                      (105, 11, 1, 22, 0, '', '', '', '', 0);
             insert into Multimedia values
               (104, 0, 1, 'Släkt\\Porträtt.jpg', '', '', 0, 0, 0, ''),
               (105, 0, 1, 'Släkt\\Borta.jpg', '', '', 0, 0, 0, '');",
        )
        .unwrap();
        drop(c);
        assert_eq!(in_dgpic("C:\\Users\\j\\Disgen\\DgPic\\Album\\Bild.jpg"), "Album/Bild.jpg");
        assert_eq!(in_dgpic("C:\\Annat\\Bild.jpg"), "Bild.jpg");
        assert_eq!(in_dgpic("../Bild.jpg"), "Bild.jpg");

        let check = |summary: Summary, out: &Path| {
            assert_eq!(summary.packed, 2);
            assert_eq!(summary.missing, ["Släkt/Borta.jpg"]);
            let (mut zip, _, db) = crate::archive::open_zip(out).unwrap();
            assert_eq!(db.people["@I02@"].media[0].file, "Album/Porträtt.jpg");
            assert_eq!(db.people["@I03@"].media[0].file, "Släkt/Porträtt.jpg");
            let mut text = String::new();
            zip.by_name("Släkt/Porträtt.jpg").unwrap().read_to_string(&mut text).unwrap();
            assert_eq!(text, "Släkt");
        };
        let out = dir.path().join("mapp.gdz");
        check(export(&folder, &out).unwrap(), &out);

        // The same from a backup, where the folders are inside the zip file.
        let backup = dir.path().join("DG2025_Datamapp.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&backup).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("Data/disgen.db", options).unwrap();
        zip.write_all(&fs::read(folder.join("Data").join("disgen.db")).unwrap()).unwrap();
        for sub in ["Album", "Släkt"] {
            zip.start_file(format!("DgPic/{sub}/Porträtt.jpg"), options).unwrap();
            zip.write_all(sub.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let out = dir.path().join("kopia.gdz");
        check(export(&backup, &out).unwrap(), &out);
    }

    #[test]
    fn exports_people_events_sources_and_pictures() {
        let data = Data::load(&disgen()).unwrap();
        let mut export = Export::new(&data);
        export.write_all();
        let ged = &export.ged.text;
        for expected in [
            "1 _HOME @I02@",
            "0 @I02@ INDI\n1 NAME Rut Ingeborg* /Andersson/",
            "1 SEX F\n1 REFN 1:2\n2 TYPE Disgen",
            "1 BIRT\n2 TYPE kl 11:30\n2 DATE 17 DEC 1898\n2 PLAC Bergshyttan, Folkärna (W)\n3 MAP\n4 LATI N60.150000\n4 LONG E16.310000\n3 _PLACE @P5@\n2 SOUR @VOID@\n3 PAGE Folkärna Dopbok C:8",
            "1 NOTE enl. Sveriges Befolkning 1990\n2 CONT\n2 CONT 1898-12-17",
            "1 EMIG\n2 DATE 13 JAN 1901\n2 SOUR @S8@\n3 PAGE sid 662 / Bild 2690\n1 IMMI\n2 DATE 13 JAN 1901\n2 PLAC Möklinta (U)",
            "1 OBJE @O103@\n2 _PRIM Y",
            "1 CREA\n2 DATE 18 NOV 2012",
            "0 @S8@ SOUR\n1 TITL Möklinta AIIa:2\n1 ABBR Möklinta AIIa:2",
            "0 @O103@ OBJE\n1 FILE Ingeborg%2090%20%C3%A5r.jpg\n2 FORM image/jpeg\n3 MEDI PHOTO\n2 TITL Porträtt",
            "0 @P6@ _PLACE\n1 NAME Möklinta (U)\n1 _RSV 198108\n1 _LANDSKAP Västmanland\n2 ABBR Väsm",
        ] {
            assert!(ged.contains(expected), "saknar:\n{expected}\n\ni:\n{ged}");
        }
        assert_eq!(export.files["Ingeborg 90 år.jpg"], "Ingeborg 90 år.jpg");
        // What the exporter writes is read back by Gedcompadre.
        let db = crate::archive::parse(ged).unwrap();
        let p = &db.people["@I02@"];
        assert_eq!(p.media[0].file, "Ingeborg 90 år.jpg");
        assert!(
            p.events
                .iter()
                .any(|e| e.detail == "enl. Sveriges Befolkning 1990\n\n1898-12-17")
        );
    }

    #[test]
    fn converts_disgen_dates() {
        let d = |s: &str| ged_date(s).unwrap();
        let s = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            d("18981217189812171898121700000000Exact"),
            s("17 DEC 1898", "")
        );
        assert_eq!(
            d("18980101190112311898000019010000FromTo"),
            s("FROM 1898 TO 1901", "")
        );
        assert_eq!(
            d("00000000129012310000000012900000Before"),
            s("BEF 1290", "")
        );
        assert_eq!(
            d("13500101136012311350000013600000Between"),
            s("BET 1350 AND 1360", "")
        );
        assert_eq!(
            d("10500101105012311050000000000000About"),
            s("ABT 1050", "")
        );
        assert_eq!(
            d("17360101173612311736000000000000Interpretedom hösten"),
            s("1736", "om hösten")
        );
        assert_eq!(
            d("00000000999999990000000000000000Phrase(ung)"),
            s("", "(ung)")
        );
        assert_eq!(
            d("16700710167007101670071000000000Exact"),
            s("10 JUL 1670", "")
        );
        assert!(ged_date("").is_none());
    }

    #[test]
    fn writes_line_breaks_as_cont_and_escapes_at_signs() {
        let mut g = Ged::default();
        g.line(1, "NOTE", "Första\r\n\r\nTredje");
        g.line(1, "NOTE", "@hemma");
        assert_eq!(
            g.text,
            "1 NOTE Första\n2 CONT\n2 CONT Tredje\n1 NOTE @@hemma\n"
        );
        assert_eq!(
            file_uri("Ingeborg 90 år.jpg"),
            "Ingeborg%2090%20%C3%A5r.jpg"
        );
        assert_eq!(delphi(44597.5989760995).unwrap().0, "5 FEB 2022");
    }
}
