//! The passages of this PC's files that fit a question best, whose documents they come from, and what speaks against
//! using them again (FR-60, FR-106, FR-16).

use std::collections::{BTreeMap, BTreeSet};

use kotev_app::ports::{Embedder, PortResult};
use kotev_heritage::{Fused, hybrid_search};
use kotev_store::IndexedChunk;

use crate::app::App;
use crate::organisation_names::FileOwnership;
use crate::polish_drafts::KnownTenders;
use crate::reuse::ReuseCheck;

/// How many passages a search lists.
const LISTED: u32 = 20;
/// How many own passages it finds, however many of others fit better.
const OWN: usize = 3;
/// How far down it looks for those.
const DEPTH: u32 = 1_000;
const BATCH: usize = 100;

#[derive(Default)]
pub(crate) struct Passages {
    /// The best ones in order, and after them own ones from further down.
    pub found: Vec<(Fused, IndexedChunk)>,
    pub whose: FileOwnership,
    /// By row.
    pub checks: BTreeMap<i64, ReuseCheck>,
}

impl Passages {
    /// Whether a passage has a flag that nobody allowed. One that nobody checked counts as such.
    pub(crate) fn is_held(&self, passage: &IndexedChunk) -> bool {
        self.checks.get(&passage.chunk_rowid).is_none_or(|check| check.is_held)
    }

    /// Whether a text about the organisation may rest on it.
    pub(crate) fn may_use(&self, passage: &IndexedChunk) -> bool {
        self.whose.may_prove(passage.file_id) && !self.is_held(passage)
    }
}

impl App {
    /// Searches this PC's index. One thick file of a partner can fill the whole list, and so can old tenders, so
    /// a list with fewer than three own passages that may be used gets the next best of those too. `tenders` are never
    /// own.
    pub(crate) fn find_passages(
        &self,
        embedder: Option<&dyn Embedder>,
        query: &str,
        tenders: &KnownTenders,
    ) -> PortResult<Passages> {
        let best = hybrid_search(self.store.as_ref(), embedder, query, LISTED)?;
        let is_full = best.len() == LISTED as usize;
        let listed: BTreeSet<i64> = best.iter().map(|hit| hit.chunk_rowid).collect();
        let mut passages = Passages { found: self.with_text(best)?, ..Passages::default() };
        let (whose, checks) = self.look_up(&passages.found, tenders)?;
        (passages.whose, passages.checks) = (whose, checks);
        let is_own = |passages: &Passages, chunk: &IndexedChunk| {
            !tenders.documents.contains(&chunk.sha256) && passages.may_use(chunk)
        };
        let mut missing =
            OWN.saturating_sub(passages.found.iter().filter(|(_, chunk)| is_own(&passages, chunk)).count());
        if !is_full || missing == 0 {
            return Ok(passages);
        }
        let mut deeper = hybrid_search(self.store.as_ref(), embedder, query, DEPTH)?;
        deeper.retain(|hit| !listed.contains(&hit.chunk_rowid));
        for batch in deeper.chunks(BATCH) {
            let further = self.with_text(batch.to_vec())?;
            let (whose, checks) = self.look_up(&further, tenders)?;
            passages.whose.add(whose);
            passages.checks.extend(checks);
            let mut own: Vec<_> = further.into_iter().filter(|(_, chunk)| is_own(&passages, chunk)).collect();
            own.truncate(missing);
            missing -= own.len();
            passages.found.append(&mut own);
            if missing == 0 {
                break;
            }
        }
        Ok(passages)
    }

    /// Each hit with its text. A passage that left the index since the search is not among them.
    fn with_text(&self, hits: Vec<Fused>) -> PortResult<Vec<(Fused, IndexedChunk)>> {
        let rowids: Vec<i64> = hits.iter().map(|hit| hit.chunk_rowid).collect();
        let mut chunks = self.store.load_chunks(&rowids)?;
        Ok(hits.into_iter().filter_map(|hit| Some((hit, chunks.remove(&hit.chunk_rowid)?))).collect())
    }

    /// Whose files these passages come from, and what speaks against them.
    fn look_up(
        &self,
        found: &[(Fused, IndexedChunk)],
        tenders: &KnownTenders,
    ) -> PortResult<(FileOwnership, BTreeMap<i64, ReuseCheck>)> {
        let whose = self.whose_files(&found.iter().map(|(_, chunk)| chunk.file_id).collect())?;
        let texts = found.iter().map(|(_, chunk)| (chunk.chunk_rowid, chunk.file_id, chunk.text.as_str()));
        Ok((whose, self.check_reuse(texts, &tenders.other_clients)?))
    }
}
