//! Hybrid search over this PC's index: keyword and vector hits combined by Reciprocal Rank Fusion
//! (spec, "Local store"; UC-04 step 1).

use std::collections::BTreeMap;

use kotev_app::ports::{ChunkIndex, Embedder, IndexHit, PortError, PortErrorKind, PortResult};

/// The Reciprocal Rank Fusion constant. 60 is the value Cormack, Clarke and Büttcher (SIGIR 2009)
/// found robust across collections. It damps the head of each list, so a chunk that both lists
/// rank well beats a chunk that only one list ranks first.
pub const RRF_K: u32 = 60;

/// One chunk after fusion. A rank is absent when that list did not return the chunk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fused {
    pub chunk_rowid: i64,
    pub keyword_rank: Option<u32>,
    pub vector_rank: Option<u32>,
    /// The sum of `1 / (RRF_K + rank)` over both lists.
    pub score: f64,
}

impl Fused {
    fn best_rank(&self) -> u32 {
        self.keyword_rank.into_iter().chain(self.vector_rank).min().unwrap_or(u32::MAX)
    }
}

fn contribution(rank: u32) -> f64 {
    1.0 / f64::from(RRF_K.saturating_add(rank))
}

fn keep_best(slot: &mut Option<u32>, rank: u32) {
    *slot = Some(slot.map_or(rank, |seen| seen.min(rank)));
}

/// Fuses two ranked lists. Ties break on the best single rank, then on the lower row id, so the
/// same hits always give the same order.
pub fn fuse(keyword: &[IndexHit], vector: &[IndexHit]) -> Vec<Fused> {
    let mut ranks: BTreeMap<i64, (Option<u32>, Option<u32>)> = BTreeMap::new();
    for hit in keyword {
        keep_best(&mut ranks.entry(hit.chunk_rowid).or_default().0, hit.rank);
    }
    for hit in vector {
        keep_best(&mut ranks.entry(hit.chunk_rowid).or_default().1, hit.rank);
    }
    let mut fused: Vec<Fused> = ranks
        .into_iter()
        .map(|(chunk_rowid, (keyword_rank, vector_rank))| Fused {
            chunk_rowid,
            keyword_rank,
            vector_rank,
            score: keyword_rank.map_or(0.0, contribution) + vector_rank.map_or(0.0, contribution),
        })
        .collect();
    fused.sort_by(|a, b| {
        b.score.total_cmp(&a.score).then(a.best_rank().cmp(&b.best_rank())).then(a.chunk_rowid.cmp(&b.chunk_rowid))
    });
    fused
}

/// Searches the local index with both retrievers and fuses the results. Without an embedder the
/// search is keyword only.
pub fn hybrid_search(
    index: &dyn ChunkIndex,
    embedder: Option<&dyn Embedder>,
    query: &str,
    limit: u32,
) -> PortResult<Vec<Fused>> {
    let keyword = index.keyword_search(query, limit)?;
    let vector = match embedder {
        Some(embedder) => {
            let embedding = embedder
                .embed(&[query])?
                .into_iter()
                .next()
                .ok_or(PortError::new(PortErrorKind::Invalid, "embedder returned no vector"))?;
            index.vector_search(&embedding, limit)?
        }
        None => Vec::new(),
    };
    let mut fused = fuse(&keyword, &vector);
    fused.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(fused)
}
