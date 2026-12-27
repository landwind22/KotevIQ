//! The passages of this PC's files that fit a question best, and whose documents they come from (FR-60, FR-106).

use std::collections::BTreeSet;

use kotev_app::ports::{Embedder, PortResult};
use kotev_domain::tender::Sha256Hex;
use kotev_heritage::{Fused, hybrid_search};
use kotev_store::IndexedChunk;

use crate::app::App;
use crate::organisation_names::FileOwnership;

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
}

impl App {
    /// Searches this PC's index. One thick file of a partner can fill the whole list, and so can old tenders, so
    /// a list with fewer than three own passages gets the next best own ones too. `tenders` are never own.
    pub(crate) fn find_passages(
        &self,
        embedder: Option<&dyn Embedder>,
        query: &str,
        tenders: &BTreeSet<Sha256Hex>,
    ) -> PortResult<Passages> {
        let best = hybrid_search(self.store.as_ref(), embedder, query, LISTED)?;
        let is_full = best.len() == LISTED as usize;
        let listed: BTreeSet<i64> = best.iter().map(|hit| hit.chunk_rowid).collect();
        let mut passages = Passages { found: self.with_text(best)?, whose: FileOwnership::default() };
        self.look_up_ownership(&mut passages.whose, &passages.found)?;
        let is_own = |whose: &FileOwnership, chunk: &IndexedChunk| {
            !tenders.contains(&chunk.sha256) && whose.may_prove(chunk.file_id)
        };
        let mut missing =
            OWN.saturating_sub(passages.found.iter().filter(|(_, chunk)| is_own(&passages.whose, chunk)).count());
        if !is_full || missing == 0 {
            return Ok(passages);
        }
        let mut deeper = hybrid_search(self.store.as_ref(), embedder, query, DEPTH)?;
        deeper.retain(|hit| !listed.contains(&hit.chunk_rowid));
        for batch in deeper.chunks(BATCH) {
            let further = self.with_text(batch.to_vec())?;
            self.look_up_ownership(&mut passages.whose, &further)?;
            let own = further.into_iter().filter(|(_, chunk)| is_own(&passages.whose, chunk));
            let before = passages.found.len();
            passages.found.extend(own.take(missing));
            missing -= passages.found.len() - before;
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

    fn look_up_ownership(&self, whose: &mut FileOwnership, found: &[(Fused, IndexedChunk)]) -> PortResult<()> {
        let files = found.iter().map(|(_, chunk)| chunk.file_id).filter(|file| !whose.knows(*file)).collect();
        whose.add(self.whose_files(&files)?);
        Ok(())
    }
}
