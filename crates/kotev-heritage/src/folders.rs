//! Which folders Heritage Search may read (FR-10), as a pure decision over a path and the user's
//! choices.
//!
//! Nothing is scanned by default: the user selects folders, and a whole drive is read only when
//! the user selects the drive itself. Under a selected folder, personal, family and banking
//! folders are skipped unless the user selects that folder too. The deepest choice that covers a
//! path decides; at equal depth an exclusion wins.
//!
//! Paths stay on this PC. [`FolderChoices`] prints only counts in its debug form and has no
//! serialised form, and a decision carries a reason, never a path.
//!
//! The folder walker and the change watcher (FR-11) need the file system and belong in the
//! desktop shell. They call [`decide`] for every folder before they read it, and hand each parsed
//! file to [`crate::chunking::chunk_document`].

use std::fmt;
use std::path::{Component, Path, PathBuf};

/// The user's folder choices.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FolderChoices {
    selected: Vec<PathBuf>,
    excluded: Vec<PathBuf>,
}

impl fmt::Debug for FolderChoices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FolderChoices")
            .field("selected", &self.selected.len())
            .field("excluded", &self.excluded.len())
            .finish()
    }
}

impl FolderChoices {
    /// Adds a folder to scan, or re-includes a folder a broader rule skips.
    pub fn select(&mut self, folder: impl Into<PathBuf>) {
        self.selected.push(folder.into());
    }

    pub fn exclude(&mut self, folder: impl Into<PathBuf>) {
        self.excluded.push(folder.into());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PrivateFolder {
    Personal,
    Family,
    Banking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// No selected folder covers the path.
    NotSelected,
    UserExcluded,
    /// A personal, family or banking folder below the selected one.
    DefaultExcluded(PrivateFolder),
    /// The path is relative or holds `.` or `..`, so its place cannot be checked.
    NotCanonical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderDecision {
    Scan,
    Skip(SkipReason),
}

/// Folder names skipped by default, compared after lowercasing, turning `_`, `-` and `.` into
/// spaces, and dropping a leading "my" and trailing numbers ("My Banking 2024" is "banking").
/// Names are matched whole: "Personal Protective Equipment" and "Bank Guarantees" are scanned.
pub const PRIVATE_FOLDERS: &[(&str, PrivateFolder)] = &[
    ("personal", PrivateFolder::Personal),
    ("private", PrivateFolder::Personal),
    ("personal documents", PrivateFolder::Personal),
    ("personal files", PrivateFolder::Personal),
    ("private documents", PrivateFolder::Personal),
    ("private files", PrivateFolder::Personal),
    ("family", PrivateFolder::Family),
    ("family photos", PrivateFolder::Family),
    ("family documents", PrivateFolder::Family),
    ("kids", PrivateFolder::Family),
    ("children", PrivateFolder::Family),
    ("banking", PrivateFolder::Banking),
    ("bank", PrivateFolder::Banking),
    ("bank statements", PrivateFolder::Banking),
    ("bank statement", PrivateFolder::Banking),
    ("online banking", PrivateFolder::Banking),
];

fn private_folder(name: &str) -> Option<PrivateFolder> {
    let lowered = name.to_lowercase().replace(['_', '-', '.'], " ");
    let mut parts: Vec<&str> = lowered.split_whitespace().collect();
    if parts.first() == Some(&"my") {
        parts.remove(0);
    }
    while parts.last().is_some_and(|part| part.chars().all(|c| c.is_ascii_digit())) {
        parts.pop();
    }
    let key = parts.join(" ");
    PRIVATE_FOLDERS.iter().find(|(folder, _)| *folder == key).map(|(_, kind)| *kind)
}

fn is_canonical(path: &Path) -> bool {
    path.is_absolute() && path.components().all(|c| !matches!(c, Component::CurDir | Component::ParentDir))
}

/// Whether Heritage Search may read the folder or file at `path`.
pub fn decide(path: &Path, choices: &FolderChoices) -> FolderDecision {
    if !is_canonical(path) {
        return FolderDecision::Skip(SkipReason::NotCanonical);
    }
    let rules = choices.selected.iter().map(|p| (p, false)).chain(choices.excluded.iter().map(|p| (p, true)));
    let deepest = rules
        .filter(|(rule, _)| path.starts_with(rule))
        .max_by_key(|(rule, excludes)| (rule.components().count(), *excludes));
    match deepest {
        None => FolderDecision::Skip(SkipReason::NotSelected),
        Some((_, true)) => FolderDecision::Skip(SkipReason::UserExcluded),
        Some((root, false)) => {
            let private = path.strip_prefix(root).ok().and_then(|below| {
                below.components().find_map(|c| match c {
                    Component::Normal(name) => private_folder(&name.to_string_lossy()),
                    _ => None,
                })
            });
            private.map_or(FolderDecision::Scan, |kind| FolderDecision::Skip(SkipReason::DefaultExcluded(kind)))
        }
    }
}
