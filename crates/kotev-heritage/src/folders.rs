//! Which folders Heritage Search may read (FR-10), as a pure decision over a path and the user's
//! choices.
//!
//! Nothing is scanned by default: the user selects folders, and a whole drive is read only when
//! the user selects the drive itself. Under a selected folder, a folder or file whose name looks
//! personal, family or banking is skipped unless the user selects it too. The deepest choice
//! that covers a path decides; at equal depth an exclusion wins.
//!
//! Names compare the way Windows and macOS compare them: without regard to case or Unicode form,
//! so an exclusion of `HR` also holds for `hr` and `Hr`. Accents are ignored too, and trailing
//! dots and spaces, which Windows drops, so the rules err towards skipping.
//!
//! Paths stay on this PC. [`FolderChoices`] prints only counts in its debug form and has no
//! serialised form, and a decision carries a reason, never a path.
//!
//! The folder walker and the change watcher (FR-11) need the file system and belong in the
//! desktop shell. They call [`decide`] for every folder and file before they read it, and hand
//! each parsed file to [`crate::chunking::chunk_document`]. These rules see only the path they
//! are given, so the walker must:
//! - pass absolute paths it has resolved, with long names, never an 8.3 short name (`PERSON~1`).
//!   A resolved Windows path may start `\\?\`: that form and the plain one name the same drive
//!   or share here;
//! - never follow a symbolic link, junction or shortcut, because a link inside a selected folder
//!   that points into an excluded or personal one would be read under the link's name.
//!
//! What the rules still miss: a personal folder whose name uses none of the words in
//! [`PRIVATE_WORDS`] ("Ada", "Wedding", "Medical", "Tax 2024"), names in other languages
//! ("Privé", "Familie"), and anything the walker reaches through a link. They also skip work
//! folders that happen to use those words ("Private Sector Clients"); the user selects those.

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};

use kotev_domain::names::fold;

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
    /// A folder or file below the selected one whose name looks personal, family or banking.
    DefaultExcluded(PrivateFolder),
    /// The path is relative or holds `.` or `..`, so its place cannot be checked.
    NotCanonical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderDecision {
    Scan,
    Skip(SkipReason),
}

/// Words that make a folder or file name look private, wherever they stand in the name: "Personal
/// Docs", "Old Bank Statements", `MyBankingDocs` and `Family_2023` are all skipped.
pub const PRIVATE_WORDS: &[(&str, PrivateFolder)] = &[
    ("personal", PrivateFolder::Personal),
    ("private", PrivateFolder::Personal),
    ("family", PrivateFolder::Family),
    ("families", PrivateFolder::Family),
    ("kids", PrivateFolder::Family),
    ("children", PrivateFolder::Family),
    ("bank", PrivateFolder::Banking),
    ("banks", PrivateFolder::Banking),
    ("banking", PrivateFolder::Banking),
    ("payslip", PrivateFolder::Banking),
    ("payslips", PrivateFolder::Banking),
];

/// Work names that start with a private word, and so are scanned: "Personal Protective
/// Equipment", "Bank Guarantees", "Bank Reference Letters".
pub const WORK_NAMES: &[&[&str]] = &[
    &["personal", "protective"],
    &["bank", "guarantee"],
    &["bank", "guarantees"],
    &["bank", "reference"],
    &["bank", "references"],
];

/// The words of a name: split where a lowercase letter meets a capital and at anything but a
/// letter, then folded.
fn name_words(name: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(name.len() + 8);
    let mut after_lowercase = false;
    for c in name.chars() {
        if c.is_uppercase() && after_lowercase {
            spaced.push(' ');
        }
        after_lowercase = c.is_lowercase();
        spaced.push(c);
    }
    fold(&spaced).split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

fn private_folder(name: &str) -> Option<PrivateFolder> {
    let words = name_words(name);
    let mut at = 0;
    while let Some(word) = words.get(at) {
        let rest = &words[at..];
        let starts_rest =
            |work: &&&[&str]| rest.len() >= work.len() && rest.iter().zip(work.iter()).all(|(a, b)| a == b);
        if let Some(work) = WORK_NAMES.iter().find(starts_rest) {
            at += work.len();
            continue;
        }
        if let Some((_, kind)) = PRIVATE_WORDS.iter().find(|(private, _)| private == word) {
            return Some(*kind);
        }
        at += 1;
    }
    None
}

/// A path as the file system compares it: one folded name per component, without the trailing
/// dots and spaces that Windows drops. A Windows drive or share is one key however the path
/// spells it, so `\\?\C:\` and `c:\` are the same drive.
fn compared(path: &Path) -> Vec<String> {
    path.components()
        .map(|component| match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    format!("{}:", char::from(drive).to_ascii_lowercase())
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                    format!("//{}/{}", fold(&server.to_string_lossy()), fold(&share.to_string_lossy()))
                }
                _ => fold(&prefix.as_os_str().to_string_lossy()),
            },
            other => fold(&other.as_os_str().to_string_lossy()).trim_end_matches(['.', ' ']).to_owned(),
        })
        .collect()
}

fn is_canonical(path: &Path) -> bool {
    path.is_absolute() && path.components().all(|c| !matches!(c, Component::CurDir | Component::ParentDir))
}

/// Whether `path` is `folder` or lies in it, as [`decide`] compares the two.
pub fn lies_in(path: &Path, folder: &Path) -> bool {
    compared(path).starts_with(&compared(folder))
}

/// Whether Heritage Search may read the folder or file at `path`.
pub fn decide(path: &Path, choices: &FolderChoices) -> FolderDecision {
    if !is_canonical(path) {
        return FolderDecision::Skip(SkipReason::NotCanonical);
    }
    let path_key = compared(path);
    let rules = choices.selected.iter().map(|p| (p, false)).chain(choices.excluded.iter().map(|p| (p, true)));
    let deepest = rules
        .map(|(rule, excludes)| (compared(rule), excludes))
        .filter(|(rule, _)| path_key.starts_with(rule))
        .max_by_key(|(rule, excludes)| (rule.len(), *excludes));
    match deepest {
        None => FolderDecision::Skip(SkipReason::NotSelected),
        Some((_, true)) => FolderDecision::Skip(SkipReason::UserExcluded),
        Some((root, false)) => {
            let private = path.components().skip(root.len()).find_map(|c| match c {
                Component::Normal(name) => private_folder(&name.to_string_lossy()),
                _ => None,
            });
            private.map_or(FolderDecision::Scan, |kind| FolderDecision::Skip(SkipReason::DefaultExcluded(kind)))
        }
    }
}
