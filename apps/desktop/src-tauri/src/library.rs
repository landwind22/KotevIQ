//! The Reference Library on this PC (FR-94): what a search shows of it, and the file that a person installs it from.
//!
//! It is public text. It stays apart from the organisation's own documents, so it is never evidence and no suggestion is
//! drafted from it (ADR-0093).

use std::fs::File;
use std::io::Read as _;
use std::path::Path;
use std::time::Duration;

use kotev_app::ports::PortErrorKind;
use kotev_crypto::VerifyingKey;
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::PlainDate;
use kotev_heritage::passages;
use kotev_licensing::library::{MAX_LIBRARY_BYTES, MAX_LIBRARY_NOTICE_BYTES, read_library, read_library_notice};
use kotev_store::{LibrarySource, NewLibrarySource};
use serde::Serialize;

use crate::app::{App, discover_bundled_library_notice};
use crate::error::{CommandError, ErrorCode};
use crate::licence::{NO_VENDOR_KEY, vendor_key};

const INVALID: CommandError = CommandError::new(ErrorCode::Invalid);
const UNAVAILABLE: CommandError = CommandError::new(ErrorCode::Unavailable);
const LIBRARY_NOTICE_FILE: &str = "library-notice.json";
const SHARED_LIBRARY_NOTICE_FILE: &str = "reference-library-notice.json";
const LIBRARY_NOTICE_TIMEOUT: Duration = Duration::from_secs(10);
/// A search shows the organisation's own documents first, and a few passages of the library under them.
const PASSAGES_SHOWN: u32 = 5;

/// A verified vendor notice announcing a Reference Library version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryNoticeView {
    pub version: u32,
    pub source_count: u32,
    pub published_on: PlainDate,
    pub library_sha256: Sha256Hex,
}

/// The library on this PC. Version 0 means that none is installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryView {
    pub version: u32,
    pub sources: Vec<LibrarySourceView>,
    pub newer_available: Option<LibraryNoticeView>,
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

fn read_notice_at(path: &Path, vendor: &VerifyingKey) -> Option<LibraryNoticeView> {
    if !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(MAX_LIBRARY_NOTICE_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    let notice = read_library_notice(&bytes, vendor).ok()?;
    let library_sha256 = Sha256Hex::parse(&notice.library_sha256).ok()?;
    Some(LibraryNoticeView {
        version: notice.version,
        source_count: notice.source_count,
        published_on: notice.published_on,
        library_sha256,
    })
}

impl App {
    /// The library that is installed on this PC, plus any verified notice of a newer one.
    pub fn installed_library_view(&self) -> Result<LibraryView, CommandError> {
        self.installed_library_for_vendor_view(vendor_key().as_ref())
    }

    pub fn installed_library_for_vendor_view(
        &self,
        vendor: Option<&VerifyingKey>,
    ) -> Result<LibraryView, CommandError> {
        self.actor()?;
        let library = self.store.library()?;
        let newer_available = vendor.and_then(|key| self.available_library_notice(library.version, key));
        Ok(LibraryView {
            version: library.version,
            sources: library.sources.into_iter().map(LibrarySourceView::from).collect(),
            newer_available,
        })
    }

    fn available_library_notice(&self, installed_version: u32, vendor: &VerifyingKey) -> Option<LibraryNoticeView> {
        let candidates = [
            Some(self.data_dir().join(LIBRARY_NOTICE_FILE)),
            discover_bundled_library_notice(),
            Some(self.workpack_dir().join(SHARED_LIBRARY_NOTICE_FILE)),
        ];
        candidates
            .into_iter()
            .flatten()
            .filter_map(|path| read_notice_at(&path, vendor))
            .filter(|notice| notice.version > installed_version)
            .max_by_key(|notice| notice.version)
    }

    /// The configured Reference Library notice URL from settings, or `KOTEV_LIBRARY_NOTICE_URL` in debug builds.
    pub fn configured_library_notice_url(&self) -> Option<String> {
        let from_env = if cfg!(debug_assertions) {
            std::env::var("KOTEV_LIBRARY_NOTICE_URL").ok().filter(|value| !value.trim().is_empty())
        } else {
            None
        };
        self.library_notice_url.clone().filter(|value| !value.trim().is_empty()).or(from_env)
    }

    /// Checks and caches a vendor-signed Reference Library notice without downgrading a newer cached one.
    pub fn record_library_notice_view(&self, bytes: &[u8], vendor: &VerifyingKey) -> Result<LibraryView, CommandError> {
        self.actor()?;
        let notice = read_library_notice(bytes, vendor).map_err(|_| INVALID)?;
        let installed_version = self.store.library()?.version;
        let cache_path = self.data_dir().join(LIBRARY_NOTICE_FILE);
        let existing_version = read_notice_at(&cache_path, vendor).map_or(0, |cached| cached.version);
        if notice.version > existing_version.max(installed_version) {
            crate::files::write_atomically(&cache_path, bytes).map_err(|_| UNAVAILABLE)?;
        }
        self.installed_library_for_vendor_view(Some(vendor))
    }

    /// Fetches a notice (HTTPS, or HTTP on a loopback IP, with no `X-Kotev-*` headers), verifies it against `vendor`, and caches it without downgrading.
    pub fn check_library_update_from_url(&self, url: &str, vendor: &VerifyingKey) -> Result<LibraryView, CommandError> {
        self.actor()?;
        let bytes =
            kotev_sync::hosted::client::fetch_signed_notice(url, MAX_LIBRARY_NOTICE_BYTES, LIBRARY_NOTICE_TIMEOUT)
                .map_err(|err| if err.kind == PortErrorKind::Invalid { INVALID } else { UNAVAILABLE })?;
        self.record_library_notice_view(&bytes, vendor)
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
        self.installed_library_for_vendor_view(Some(vendor))
    }

    pub(crate) fn library_passages_for(&self, query: &str) -> Result<Vec<LibraryPassageView>, CommandError> {
        let hits = self.store.search_library(query, PASSAGES_SHOWN)?;
        Ok(hits.into_iter().map(|hit| LibraryPassageView { source: hit.source.into(), excerpt: hit.excerpt }).collect())
    }
}
