//! The Reference Library on this PC (FR-94): what a search shows of it, and the file that a person installs it from.
//!
//! It is public text. It stays apart from the organisation's own documents, so it is never evidence and no suggestion is
//! drafted from it (ADR-0093).

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use kotev_crypto::VerifyingKey;
use kotev_domain::time::PlainDate;
use kotev_heritage::passages;
use kotev_licensing::library::{MAX_LIBRARY_BYTES, read_library};
use kotev_store::{LibrarySource, NewLibrarySource};
use serde::Serialize;

use crate::app::App;
use crate::error::{CommandError, ErrorCode};
use crate::licence::{NO_VENDOR_KEY, vendor_key};

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
/// A search shows the organisation's own documents first, and a few passages of the library under them.
const PASSAGES_SHOWN: u32 = 5;

/// The library on this PC. Version 0 means that none is installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryView {
    pub version: u32,
    pub sources: Vec<LibrarySourceView>,
}

/// One public source, as the vendor recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibrarySourceView {
    pub name: String,
    pub licence: String,
    /// What may be passed on, and on which terms.
    pub redistribution: String,
    /// The country or region whose rule it is. None for an international standard.
    pub jurisdiction: Option<String>,
    pub effective_date: Option<PlainDate>,
}

/// One passage that a search found in the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryPassageView {
    pub source: LibrarySourceView,
    pub excerpt: String,
}

impl From<LibrarySource> for LibrarySourceView {
    fn from(source: LibrarySource) -> Self {
        let LibrarySource { name, licence, redistribution, jurisdiction, effective_date } = source;
        Self { name, licence, redistribution, jurisdiction, effective_date }
    }
}

impl App {
    /// The library that is installed on this PC.
    pub fn installed_library_view(&self) -> Result<LibraryView, CommandError> {
        self.actor()?;
        let library = self.store.library()?;
        Ok(LibraryView {
            version: library.version,
            sources: library.sources.into_iter().map(LibrarySourceView::from).collect(),
        })
    }

    /// Installs a library file that this build's vendor signed. The window never sees the path, and nothing leaves this PC.
    pub fn install_library_picked_view(&self, path: &Path) -> Result<LibraryView, CommandError> {
        self.install_library_file_view(path, &vendor_key().ok_or(NO_VENDOR_KEY)?)
    }

    /// As [`Self::install_library_picked_view`], for a named vendor. The text is public and helps only the searches on this
    /// PC, so everybody installs it on their own.
    pub fn install_library_file_view(&self, path: &Path, vendor: &VerifyingKey) -> Result<LibraryView, CommandError> {
        self.actor()?;
        let mut bytes = Vec::new();
        // One byte more than the most, so `read_library` refuses a file that is too long and nobody reads all of it.
        let file = File::open(path).map_err(|_| INVALID)?;
        file.take(MAX_LIBRARY_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| INVALID)?;
        let library = read_library(&bytes, vendor).map_err(|_| INVALID)?;
        let change = self.entry_over("library_installed", &library.version.to_string(), &bytes)?;
        let sources: Vec<_> = library
            .sources
            .into_iter()
            .map(|source| NewLibrarySource {
                passages: passages(&source.text),
                text: source.text,
                source: LibrarySource {
                    name: source.name,
                    licence: source.licence,
                    redistribution: source.redistribution,
                    jurisdiction: source.jurisdiction,
                    effective_date: source.effective_date,
                },
            })
            .collect();
        self.store.install_library(library.version, &sources, change)?;
        self.installed_library_view()
    }

    pub(crate) fn library_passages_for(&self, query: &str) -> Result<Vec<LibraryPassageView>, CommandError> {
        let hits = self.store.search_library(query, PASSAGES_SHOWN)?;
        Ok(hits.into_iter().map(|hit| LibraryPassageView { source: hit.source.into(), excerpt: hit.excerpt }).collect())
    }
}
