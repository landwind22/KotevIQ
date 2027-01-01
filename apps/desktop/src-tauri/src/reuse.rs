//! What a search says about a passage before its words are used again (UC-04, ADR-0092): whether what it states has run
//! out (FR-13), and whether its file holds personal or confidential details or another client's material (FR-16).
//!
//! A file with a privacy flag is found and shown, and it stays out of suggestions, offers and evidence until a person
//! on this PC allows it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;

use kotev_app::ports::PortResult;
use kotev_domain::ids::Uuid7;
use kotev_domain::names::{Key, names_in, same_name};
use kotev_domain::policy::OrgPolicy;
use kotev_domain::tender::Sha256Hex;
use kotev_domain::time::PlainDate;
use kotev_heritage::{
    ChunkView, DocType, FileId, FileNotes, Fused, Match, PolicyFile, PrivacyFlag, SourceFile, ValidityFlag,
    is_policy_file_name, policy_topic_key, rank, superseded_policy_files,
};
use kotev_polish::stated_dates;
use kotev_store::{IndexedChunk, IndexedPolicyFile, NotedFile};
use serde::{Deserialize, Serialize};

use crate::app::{App, DATA_DIR_UNAVAILABLE};
use crate::error::CommandError;
use crate::passages::Passages;

/// What speaks against using a passage again, or what a person was told of when they allowed it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Warnings {
    /// Those of the whole file, because an agreement says on its first page that it is confidential.
    pub flags: BTreeSet<PrivacyFlag>,
    /// The other clients that the passage names. A list of references names every client, and the other pages of its
    /// file say nothing about them.
    pub clients: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReuseCheck {
    pub warnings: Warnings,
    /// Whether nobody allowed one of them.
    pub is_held: bool,
    /// Whether nobody allowed one of the flags. Such a file is no evidence either.
    pub is_file_held: bool,
}

/// The clients to look for in a text, with what each is matched on.
pub(crate) struct OtherClients<'a>(Vec<(&'a String, Key)>);

impl<'a> OtherClients<'a> {
    pub(crate) fn new(names: &'a [String]) -> Self {
        Self(names.iter().map(|name| (name, Key::of(name))).collect())
    }

    /// Those that `text` names. One that a person was told of keeps the spelling of that day: "Okpai Power Ltd" and
    /// "Okpai Power" are one client, and one question. So are "Loreal" and "L'Oréal" when both are on the list, and
    /// every passage has the first of them.
    pub(crate) fn named_in(&self, text: &str, told: &BTreeSet<String>) -> BTreeSet<String> {
        let mut named = BTreeSet::new();
        for name in names_in(text, &self.0) {
            let entered = self.0.iter().map(|(name, _)| *name);
            let name = told.iter().chain(entered).find(|had| same_name(had, name)).unwrap_or(name);
            if !named.iter().any(|had: &String| same_name(had, name)) {
                named.insert(name.clone());
            }
        }
        named
    }
}

/// Every warning that a person on this PC allowed for the file with this content. None after it was held back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReuseView {
    pub content_hash: Sha256Hex,
    pub allowed: Warnings,
}

/// One passage in the order of the search, with all that speaks against using it.
pub(crate) struct Judged {
    pub place: Match,
    pub passage: IndexedChunk,
    /// The next day on which the passage says that something ends, or the last one when all are over. Evidence takes this
    /// day for its whole file, so a person looks at it again no later than then.
    pub expires_on: Option<PlainDate>,
    pub age: Vec<&'static str>,
}

/// Puts the passages in the order of the policy and says which ones have run out. The date of a passage is the newest
/// one that it states: when the file was saved says nothing about an old certificate.
pub(crate) fn judge(
    passages: &mut Passages,
    superseded: &BTreeSet<Uuid7>,
    policy: &OrgPolicy,
    today: PlainDate,
) -> Vec<Judged> {
    let (fused, chunks): (Vec<Fused>, Vec<IndexedChunk>) = std::mem::take(&mut passages.found).into_iter().unzip();
    let mut looked_at: BTreeMap<i64, _> = chunks
        .into_iter()
        .map(|chunk| {
            let dates = stated_dates(&chunk.text, today);
            // A date that cannot be read, such as 05/06/2028, warns of nothing. It may lie in the future.
            let has_ended = dates.ends.first().is_some_and(|day| *day < today);
            let next_end = dates.ends.iter().find(|day| **day >= today).or(dates.ends.last()).copied();
            let file = SourceFile {
                file_id: FileId(chunk.file_id),
                doc_type: DocType::named_by(&chunk.file_name),
                doc_date: chunk.doc_date.or(dates.written),
                expires_on: dates.ends.first().copied(),
                still_holds: dates.holds_until.is_some_and(|day| day >= today),
                ownership: passages.whose.of(chunk.file_id),
                proven: false,
                privacy: passages.checks.get(&chunk.chunk_rowid).map_or_default(|check| check.warnings.flags.clone()),
                superseded: superseded.contains(&chunk.file_id),
            };
            (chunk.chunk_rowid, (file, has_ended, next_end, chunk))
        })
        .collect();
    let ranked = rank(
        &fused,
        |row| looked_at.get(&row).map(|(file, _, _, chunk)| ChunkView { file, text: &chunk.text }),
        policy,
        today,
    );
    ranked
        .into_iter()
        .filter_map(|place| {
            let (_, has_ended, expires_on, passage) = looked_at.remove(&place.chunk_rowid)?;
            let age = place.validity_flags().filter_map(|flag| match flag {
                ValidityFlag::ExpiredCertificate if has_ended => None,
                ValidityFlag::ExpiredCertificate => Some("old_certificate"),
                ValidityFlag::OldPrice => Some("old_price"),
                ValidityFlag::SupersededPolicy => Some("superseded_policy"),
            });
            let is_over = expires_on.is_some_and(|day| day < today);
            let ended = has_ended.then_some(if is_over { "expired" } else { "partly_expired" });
            let age = ended.into_iter().chain(age).collect();
            Some(Judged { place, passage, expires_on, age })
        })
        .collect()
}

impl App {
    /// Returns file IDs among `passages` that are superseded by a newer indexed policy file with
    /// the same ownership and normalized topic (FR-13).
    pub(crate) fn superseded_policy_files(&self, passages: &Passages, today: PlainDate) -> PortResult<BTreeSet<Uuid7>> {
        let hit_policy_ids: BTreeSet<Uuid7> = passages
            .found
            .iter()
            .filter(|(_, chunk)| is_policy_file_name(&chunk.file_name))
            .map(|(_, chunk)| chunk.file_id)
            .collect();
        if hit_policy_ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        let all_policies = self.store.policy_files()?;
        let keyed: Vec<(IndexedPolicyFile, String)> = all_policies
            .into_iter()
            .filter_map(|file| {
                let key = policy_topic_key(&file.file_name, file.parent_hash.as_str())?;
                Some((file, key))
            })
            .collect();
        let hit_topics: BTreeSet<String> = keyed
            .iter()
            .filter(|(file, _)| hit_policy_ids.contains(&file.file_id))
            .map(|(_, key)| key.clone())
            .collect();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, key) in &keyed {
            if hit_topics.contains(key) {
                *counts.entry(key.as_str()).or_default() += 1;
            }
        }
        let candidates: Vec<&IndexedPolicyFile> = keyed
            .iter()
            .filter(|(_, key)| counts.get(key.as_str()).copied().unwrap_or(0) >= 2)
            .map(|(file, _)| file)
            .collect();
        if candidates.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut whose = passages.whose.clone();
        let missing_ids: BTreeSet<Uuid7> =
            candidates.iter().map(|file| file.file_id).filter(|id| !hit_policy_ids.contains(id)).collect();
        if !missing_ids.is_empty() {
            whose.add(self.whose_files(&missing_ids)?);
        }
        let undated_ids: BTreeSet<Uuid7> =
            candidates.iter().filter(|file| file.doc_date.is_none()).map(|file| file.file_id).collect();
        let chunk_texts = self.store.file_chunk_texts(&undated_ids, 8)?;
        let policy_inputs: Vec<PolicyFile<'_>> = candidates
            .iter()
            .map(|file| {
                let stated_date = file.doc_date.or_else(|| {
                    chunk_texts.get(&file.file_id)?.iter().filter_map(|text| stated_dates(text, today).written).max()
                });
                PolicyFile {
                    file_id: FileId(file.file_id),
                    file_name: &file.file_name,
                    scope_key: file.parent_hash.as_str(),
                    content_hash: file.sha256.as_str(),
                    ownership: whose.of(file.file_id),
                    stated_date,
                }
            })
            .collect();
        Ok(superseded_policy_files(&policy_inputs)
            .into_iter()
            .map(|id| id.0)
            .filter(|id| hit_policy_ids.contains(id))
            .collect())
    }

    /// Checks passages of files in the index. Each has a key, its file and its text. One whose file left the index is
    /// left out, because nobody can check it. The flags are those of the content, whatever name a copy goes by: the
    /// decision of a person belongs to the content too.
    pub(crate) fn check_reuse<'a, K: Ord>(
        &self,
        passages: impl IntoIterator<Item = (K, Uuid7, &'a str)>,
        other_clients: &[String],
    ) -> PortResult<BTreeMap<K, ReuseCheck>> {
        let passages: Vec<_> = passages.into_iter().collect();
        let mut files = self.store.file_notes(&passages.iter().map(|(_, file, _)| *file).collect(), FileNotes::add)?;
        let contents: BTreeSet<_> = files.values().map(|file| file.sha256.clone()).collect();
        let mut copies = BTreeSet::new();
        for content in &contents {
            copies.extend(self.store.files_with(content)?);
        }
        copies.retain(|copy| !files.contains_key(copy));
        files.extend(self.store.file_notes(&copies, FileNotes::add)?);
        let own = self.organisation_names()?;
        let mut flags: BTreeMap<&Sha256Hex, BTreeSet<PrivacyFlag>> = BTreeMap::new();
        for NotedFile { names, sha256, notes } in files.values() {
            let of_file = flags.entry(sha256).or_default();
            for name in names {
                of_file.extend(notes.flags(DocType::named_by(name), &own));
            }
        }
        let allowed = self.store.reuse_allowed(&contents)?;
        let clients = OtherClients::new(other_clients);
        let check = |content: &Sha256Hex, text: &str| {
            let told: Warnings =
                allowed.get(content).and_then(|told| serde_json::from_str(told).ok()).unwrap_or_default();
            let warnings = Warnings {
                flags: flags.get(content).cloned().unwrap_or_default(),
                clients: clients.named_in(text, &told.clients),
            };
            let is_file_held = !warnings.flags.is_subset(&told.flags);
            ReuseCheck { is_held: is_file_held || !warnings.clients.is_subset(&told.clients), is_file_held, warnings }
        };
        let checked = passages.into_iter().filter_map(|(key, file, text)| {
            let content = &files.get(&file)?.sha256;
            Some((key, check(content, text)))
        });
        Ok(checked.collect())
    }

    /// Whether the file with this content is held back as a whole. The clients that it names do not count: a person who
    /// attaches a list of references means to show them. Nobody can check a file that is not in the index of this PC.
    pub(crate) fn is_file_held(&self, content: &Sha256Hex) -> PortResult<bool> {
        Ok(!self.held_files(&[content.clone()].into())?.is_empty())
    }

    /// [`Self::is_file_held`] for each of `contents`.
    pub(crate) fn held_files(&self, contents: &BTreeSet<Sha256Hex>) -> PortResult<BTreeSet<Sha256Hex>> {
        let mut here = Vec::new();
        for content in contents {
            here.extend(self.store.files_with(content)?.first().map(|file| (content.clone(), *file, "")));
        }
        let checks = self.check_reuse(here, &[])?;
        Ok(checks.into_iter().filter(|(_, check)| check.is_file_held).map(|(content, _)| content).collect())
    }

    /// Allows the file with this content to be used again with the warnings that the person was shown, or with `None`
    /// holds it back again. A warning that comes later is asked about again: a flag, or a client that the shown passage
    /// did not name. The decision stays on this PC, like the file.
    pub fn allow_reuse(&self, content: Sha256Hex, shown: Option<&Warnings>) -> Result<ReuseView, CommandError> {
        self.actor()?;
        // A release that has read the accepted texts goes out first. A file that is held back then changes the next one.
        let _release = self.bid_text.lock().unwrap_or_else(PoisonError::into_inner);
        // Two decisions on one file can come at the same time, and each adds to what stands.
        let turn = self.offer_list.lock().unwrap_or_else(PoisonError::into_inner);
        let had = self.store.reuse_allowed(&[content.clone()].into())?.remove(&content);
        let mut allowed: Warnings = had.and_then(|had| serde_json::from_str(&had).ok()).unwrap_or_default();
        match shown {
            Some(shown) => {
                allowed.flags.extend(&shown.flags);
                allowed.clients.extend(shown.clients.iter().cloned());
            }
            None => allowed = Warnings::default(),
        }
        let told = serde_json::to_string(&allowed).map_err(|_| DATA_DIR_UNAVAILABLE)?;
        let event_type = if shown.is_some() { "ReuseAllowed" } else { "ReuseHeldBack" };
        let change = self.entry_over(event_type, content.as_str(), told.as_bytes())?;
        self.store.allow_reuse(&content, shown.is_some().then_some(told.as_str()), change)?;
        drop(turn);
        // A passage that was offered from it goes or comes back with it. The next pass repeats what fails here, and the
        // list of offers says so until then.
        let _ = self.repair_offers(None);
        Ok(ReuseView { content_hash: content, allowed })
    }
}
