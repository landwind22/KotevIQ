//! The Reference Library on this PC: public standards and rules, apart from the organisation's own documents (FR-94).
//! Local only. A person installs each library as one whole file.

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::audit::AuditEntry;
use kotev_domain::time::PlainDate;
use rusqlite::{OptionalExtension as _, Row, TransactionBehavior, params};

use crate::index::fts_expression;
use crate::{Store, audit, db};

/// The library on this PC is newer than the one to install.
pub const OLDER_LIBRARY: PortError = PortError::new(PortErrorKind::Conflict, "a newer library is installed");

/// What the vendor recorded about one public source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySource {
    pub name: String,
    pub licence: String,
    pub redistribution: String,
    /// The country or region whose rule it is. None for an international standard.
    pub jurisdiction: Option<String>,
    pub effective_date: Option<PlainDate>,
}

/// One source as a person installs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLibrarySource {
    pub source: LibrarySource,
    /// As the vendor recorded it, with its lines.
    pub text: String,
    /// The same text in the pieces that a search finds.
    pub passages: Vec<String>,
}

/// The library on this PC. Version 0 has no source: none is installed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstalledLibrary {
    pub version: u32,
    pub sources: Vec<LibrarySource>,
}

/// One passage of the library, with the source that it is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryHit {
    pub source: LibrarySource,
    /// The part of the passage that holds the words, at most 64 words long.
    pub excerpt: String,
}

fn source(row: &Row<'_>) -> rusqlite::Result<LibrarySource> {
    let date: Option<String> = row.get(4)?;
    let date = date.map(|date| date.parse()).transpose();
    Ok(LibrarySource {
        name: row.get(0)?,
        licence: row.get(1)?,
        redistribution: row.get(2)?,
        jurisdiction: row.get(3)?,
        effective_date: date.map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(error))
        })?,
    })
}

impl Store {
    /// Puts a library in the place of the one before, together with the audit entry of the person who installed it. An
    /// older library never replaces a newer one.
    pub fn install_library(&self, version: u32, sources: &[NewLibrarySource], change: AuditEntry) -> PortResult<()> {
        self.with_conn(|conn| {
            let saving = || db("install the library");
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(saving())?;
            let installed: Option<u32> =
                tx.query_row("SELECT max(version) FROM library_source", [], |row| row.get(0)).map_err(saving())?;
            if installed > Some(version) {
                return Err(OLDER_LIBRARY);
            }
            tx.execute_batch("DELETE FROM library_source; DELETE FROM library_passage;").map_err(saving())?;
            {
                let mut add_source = tx
                    .prepare_cached(
                        "INSERT INTO library_source
                             (name, licence, redistribution, jurisdiction, effective_date, text, version)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    )
                    .map_err(saving())?;
                let mut add_passage =
                    tx.prepare_cached("INSERT INTO library_passage (source, text) VALUES (?1, ?2)").map_err(saving())?;
                for NewLibrarySource { source, text, passages } in sources {
                    let date = source.effective_date.map(|date| date.to_string());
                    let row = params![
                        source.name,
                        source.licence,
                        source.redistribution,
                        source.jurisdiction,
                        date,
                        text,
                        version
                    ];
                    add_source.execute(row).map_err(saving())?;
                    for passage in passages {
                        add_passage.execute([&source.name, passage]).map_err(saving())?;
                    }
                }
            }
            audit::append(&tx, self.digest.as_ref(), change)?;
            tx.commit().map_err(saving())
        })
    }

    pub fn library(&self) -> PortResult<InstalledLibrary> {
        self.with_read_conn(|conn| {
            let read = || db("read the library");
            let mut stmt = conn
                .prepare_cached(
                    "SELECT name, licence, redistribution, jurisdiction, effective_date, version FROM library_source
                     ORDER BY name",
                )
                .map_err(read())?;
            let rows = stmt.query_map([], |row| Ok((source(row)?, row.get(5)?))).map_err(read())?;
            let mut library = InstalledLibrary::default();
            for row in rows {
                let (source, version) = row.map_err(read())?;
                library.sources.push(source);
                library.version = version;
            }
            Ok(library)
        })
    }

    /// The passages that hold any word of `query`, best first, as a search of the organisation's own documents reads it.
    pub fn search_library(&self, query: &str, limit: u32) -> PortResult<Vec<LibraryHit>> {
        let Some(expression) = fts_expression(query) else { return Ok(Vec::new()) };
        self.with_read_conn(|conn| {
            let search = || db("search the library");
            let mut stmt = conn
                .prepare_cached(
                    "SELECT s.name, s.licence, s.redistribution, s.jurisdiction, s.effective_date,
                            snippet(library_passage, 1, '', '', '…', 64)
                     FROM library_passage p JOIN library_source s ON s.name = p.source
                     WHERE library_passage MATCH ?1 ORDER BY p.rank LIMIT ?2",
                )
                .map_err(search())?;
            let rows = stmt
                .query_map(params![expression, limit], |row| {
                    Ok(LibraryHit { source: source(row)?, excerpt: row.get(5)? })
                })
                .map_err(search())?;
            rows.collect::<Result<_, _>>().map_err(search())
        })
    }

    /// The whole text of the source with this name. Empty when the library changed meanwhile and has none.
    pub fn library_text(&self, name: &str) -> PortResult<String> {
        self.with_read_conn(|conn| {
            let text = conn
                .query_row("SELECT text FROM library_source WHERE name = ?1", [name], |row| row.get(0))
                .optional()
                .map_err(db("read a library source"))?;
            Ok(text.unwrap_or_default())
        })
    }
}
