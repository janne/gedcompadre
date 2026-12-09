use crate::archive::Archive;
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub struct Disgen {
    pub db: Connection,
    pub root: PathBuf,
    // Database PersonId (internal key) -> verified GEDCOM identifier.
    pub people: HashMap<i64, String>,
    pub keys: HashMap<String, i64>,
}
fn normalized(s: &str) -> String {
    s.replace('*', "")
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
impl Disgen {
    pub fn open(file: &Path, archive: &Archive) -> Result<Option<Self>, String> {
        let Some(root) = file
            .ancestors()
            .skip(1)
            .find(|p| p.join("Data/disgen.db").is_file())
        else {
            return Ok(None);
        };
        let path = std::path::absolute(root.join("Data/disgen.db"))
            .map_err(|_| "Ogiltig databassökväg.")?;
        let mut uri = url::Url::from_file_path(path).map_err(|_| "Ogiltig databassökväg.")?;
        // Never create a journal or shared-memory file in the user's archive.
        uri.set_query(Some("mode=ro&immutable=1"));
        let db = Connection::open_with_flags(
            uri.as_str(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )
        .map_err(|_| "Disgen-databasen kunde inte läsas.")?;
        let people = Self::match_people(&db, archive)
            .map_err(|_| "Personerna kunde inte identifieras i Disgen-databasen.")?;
        let keys = people.iter().map(|(key, id)| (id.clone(), *key)).collect();
        Ok(Some(Self {
            db,
            root: root.into(),
            people,
            keys,
        }))
    }
    fn match_people(db: &Connection, archive: &Archive) -> rusqlite::Result<HashMap<i64, String>> {
        let ids: HashMap<_, _> = archive
            .people
            .values()
            .filter_map(|p| {
                Some((
                    p.id.strip_prefix("@I")?
                        .strip_suffix('@')?
                        .parse::<i64>()
                        .ok()?,
                    p,
                ))
            })
            .collect();
        let mut names: HashMap<(i64, i64), Vec<String>> = HashMap::new();
        let mut q=db.prepare("SELECT p.PersonId,p.PersonIdentity,n.Name FROM Persons p JOIN Names n ON n.PersonId=p.PersonId ORDER BY p.PersonId,n.SortOrder,n.NameId")?;
        let mut rows = q.query([])?;
        while let Some(row) = rows.next()? {
            names
                .entry((row.get(0)?, row.get(1)?))
                .or_default()
                .push(row.get(2)?);
        }
        Ok(names
            .into_iter()
            .filter_map(|((key, identity), names)| {
                let p = ids.get(&identity)?;
                (normalized(&names.join(" ")) == normalized(&p.name)).then(|| (key, p.id.clone()))
            })
            .collect())
    }
}
