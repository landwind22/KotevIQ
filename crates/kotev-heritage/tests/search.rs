#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! Hybrid search, ranking and validity: UC-04, FR-13, FR-14, FR-106.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use kotev_app::ports::{ChunkIndex, Embedder, IndexHit, PortError, PortErrorKind, PortResult};
use kotev_domain::policy::{DatedFact, FreshnessLimits, OrgPolicy, OwnershipRule};
use kotev_heritage::{
    ChunkView, DocType, FileId, Fused, Hold, Match, Ownership, PolicyVersion, PrivacyFlag, RRF_K, Reuse, SourceFile,
    ValidityFlag, fuse, hybrid_search, rank, superseded_policies, validity_flags,
};
use kotev_testkit::fixtures::{date, id};

fn hits(rowids: &[i64]) -> Vec<IndexHit> {
    rowids.iter().zip(1..).map(|(rowid, rank)| IndexHit { chunk_rowid: *rowid, rank }).collect()
}

fn order(fused: &[Fused]) -> Vec<i64> {
    fused.iter().map(|f| f.chunk_rowid).collect()
}

#[test]
fn uc_04_reciprocal_rank_fusion_uses_k_60_and_rewards_agreement() {
    assert_eq!(RRF_K, 60);
    let fused = fuse(&hits(&[10, 20, 30]), &hits(&[30, 40, 20]));
    let score = |rowid: i64| fused.iter().find(|f| f.chunk_rowid == rowid).unwrap().score;
    assert!((score(20) - (1.0 / 62.0 + 1.0 / 63.0)).abs() < 1e-12);
    assert!((score(10) - 1.0 / 61.0).abs() < 1e-12);
    // Ranked by both lists, 30 and 20 beat 10, which only the keyword list ranked first.
    assert_eq!(order(&fused), [30, 20, 10, 40]);
}

#[test]
fn uc_04_ties_break_on_best_rank_then_row_id_whatever_the_input_order() {
    let a = fuse(&hits(&[5, 7]), &hits(&[7, 5]));
    let b = fuse(&hits(&[7, 5]), &hits(&[5, 7]));
    assert_eq!(order(&a), [5, 7]);
    assert_eq!(order(&b), [5, 7]);
    let single = fuse(&hits(&[9]), &hits(&[3]));
    assert_eq!(order(&single), [3, 9]);
}

#[test]
fn uc_04_a_chunk_listed_twice_keeps_its_best_rank() {
    let fused = fuse(&[IndexHit { chunk_rowid: 1, rank: 4 }, IndexHit { chunk_rowid: 1, rank: 2 }], &[]);
    assert_eq!(fused[0].keyword_rank, Some(2));
}

struct FakeIndex {
    keyword: Vec<IndexHit>,
    vector: Vec<IndexHit>,
    embedded_with: Mutex<Option<Vec<f32>>>,
}

impl ChunkIndex for FakeIndex {
    fn keyword_search(&self, _query: &str, limit: u32) -> PortResult<Vec<IndexHit>> {
        Ok(self.keyword.iter().take(usize::try_from(limit).unwrap()).copied().collect())
    }

    fn vector_search(&self, embedding: &[f32], limit: u32) -> PortResult<Vec<IndexHit>> {
        *self.embedded_with.lock().unwrap() = Some(embedding.to_vec());
        Ok(self.vector.iter().take(usize::try_from(limit).unwrap()).copied().collect())
    }
}

struct FakeEmbedder(PortResult<Vec<Vec<f32>>>);

impl Embedder for FakeEmbedder {
    fn embed(&self, _texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
        self.0.clone()
    }
}

fn index() -> FakeIndex {
    FakeIndex { keyword: hits(&[1, 2, 3]), vector: hits(&[3, 4]), embedded_with: Mutex::new(None) }
}

#[test]
fn uc_04_hybrid_search_fuses_both_retrievers_and_honours_the_limit() {
    let index = index();
    let embedder = FakeEmbedder(Ok(vec![vec![0.5, 0.25]]));
    let fused = hybrid_search(&index, Some(&embedder), "ISO 14001 certificate", 3).unwrap();
    assert_eq!(order(&fused), [3, 1, 2]);
    assert_eq!(*index.embedded_with.lock().unwrap(), Some(vec![0.5, 0.25]));
}

#[test]
fn uc_04_without_an_embedder_the_search_is_keyword_only() {
    let index = index();
    let fused = hybrid_search(&index, None, "ISO 14001", 10).unwrap();
    assert_eq!(order(&fused), [1, 2, 3]);
    assert_eq!(*index.embedded_with.lock().unwrap(), None);
}

#[test]
fn uc_04_an_embedder_failure_is_reported_not_hidden() {
    let down = FakeEmbedder(Err(PortError::new(PortErrorKind::Unavailable, "embedder not loaded")));
    assert_eq!(hybrid_search(&index(), Some(&down), "q", 5).unwrap_err().kind, PortErrorKind::Unavailable);
    let empty = FakeEmbedder(Ok(Vec::new()));
    assert_eq!(hybrid_search(&index(), Some(&empty), "q", 5).unwrap_err().kind, PortErrorKind::Invalid);
}

fn fid(n: u64) -> FileId {
    FileId(id(n))
}

fn file(n: u64, ownership: Ownership, proven: bool) -> SourceFile {
    SourceFile {
        file_id: fid(n),
        doc_type: DocType::Other,
        doc_date: Some(date("2026-06-01")),
        expires_on: None,
        still_holds: false,
        ownership,
        proven,
        privacy: BTreeSet::new(),
        superseded: false,
    }
}

const TODAY: &str = "2027-01-10";

fn ranked(files: &BTreeMap<i64, SourceFile>, fused: &[Fused], policy: &OrgPolicy) -> Vec<Match> {
    rank(
        fused,
        |rowid| files.get(&rowid).map(|file| ChunkView { file, text: "method statement for pipeline welding" }),
        policy,
        date(TODAY),
    )
}

#[test]
fn fr_14_and_fr_106_proven_first_then_ours_then_search_order_and_not_ours_is_shown() {
    let files = BTreeMap::from([
        (1, file(1, Ownership::NotOurs, false)),
        (2, file(2, Ownership::Ours, false)),
        (3, file(3, Ownership::NotOurs, true)),
        (4, file(4, Ownership::Ours, false)),
    ]);
    let fused = fuse(&hits(&[1, 2, 3, 4, 99]), &[]);
    let map = ranked(&files, &fused, &OrgPolicy::default());

    assert_eq!(
        map.iter().map(|m| m.chunk_rowid).collect::<Vec<_>>(),
        [3, 2, 4, 1],
        "row 99 has no file and is left out"
    );
    let not_ours: Vec<i64> = map.iter().filter(|m| m.ownership == Ownership::NotOurs).map(|m| m.chunk_rowid).collect();
    assert_eq!(not_ours, [3, 1], "documents that are not ours are shown and labelled");
    assert!(map.iter().filter(|m| m.ownership == Ownership::NotOurs).all(|m| m.holds.contains(&Hold::NotOurs)));
}

#[test]
fn fr_106_with_all_equal_ownership_only_the_proven_set_reorders() {
    let files = BTreeMap::from([(1, file(1, Ownership::NotOurs, false)), (2, file(2, Ownership::Ours, false))]);
    let policy = OrgPolicy { ownership_rule: OwnershipRule::AllEqual, ..OrgPolicy::default() };
    let map = ranked(&files, &fuse(&hits(&[1, 2]), &[]), &policy);
    assert_eq!(map.iter().map(|m| m.chunk_rowid).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(map[0].reuse(&BTreeSet::new()), Reuse::Allowed);
}

#[test]
fn uc_04_a_flagged_match_is_blocked_until_each_hold_is_overridden() {
    let mut expired = file(1, Ownership::Ours, true);
    expired.doc_type = DocType::Certificate;
    expired.expires_on = Some(date("2026-12-31"));
    expired.privacy = BTreeSet::from([PrivacyFlag::PastClientMaterial]);
    let files = BTreeMap::from([(1, expired)]);
    let map = ranked(&files, &fuse(&hits(&[1]), &[]), &OrgPolicy::default());

    let both = BTreeSet::from([
        Hold::Validity(ValidityFlag::ExpiredCertificate),
        Hold::Privacy(PrivacyFlag::PastClientMaterial),
    ]);
    assert_eq!(map[0].reuse(&BTreeSet::new()), Reuse::Blocked(both));
    let one = BTreeSet::from([Hold::Validity(ValidityFlag::ExpiredCertificate)]);
    assert_eq!(map[0].reuse(&one), Reuse::Blocked(BTreeSet::from([Hold::Privacy(PrivacyFlag::PastClientMaterial)])));
    let all = BTreeSet::from([
        Hold::Validity(ValidityFlag::ExpiredCertificate),
        Hold::Privacy(PrivacyFlag::PastClientMaterial),
    ]);
    assert_eq!(map[0].reuse(&all), Reuse::Allowed);
    assert_eq!(map[0].validity_flags().collect::<Vec<_>>(), [ValidityFlag::ExpiredCertificate]);
}

/// A limit of `days` for one kind of dated fact, and no practical limit for the others.
fn policy(fact: DatedFact, days: u32) -> OrgPolicy {
    let pick = |kind: DatedFact| if kind == fact { days } else { u32::MAX };
    let freshness_days = FreshnessLimits {
        prices: pick(DatedFact::Prices),
        headcount: pick(DatedFact::Headcount),
        certificates: pick(DatedFact::Certificates),
        project_values: pick(DatedFact::ProjectValues),
    };
    OrgPolicy { freshness_days, ..OrgPolicy::default() }
}

fn flags(file: &SourceFile, text: &str, policy: &OrgPolicy) -> Vec<ValidityFlag> {
    validity_flags(file, text, policy, date(TODAY)).into_iter().collect()
}

#[test]
fn uc_04_a_certificate_expires_the_day_after_its_expiry_date() {
    let mut cert = file(1, Ownership::Ours, false);
    cert.doc_type = DocType::Certificate;
    cert.expires_on = Some(date(TODAY));
    assert_eq!(flags(&cert, "ISO 14001 certificate", &OrgPolicy::default()), []);
    cert.expires_on = Some(date("2027-01-09"));
    assert_eq!(flags(&cert, "ISO 14001 certificate", &OrgPolicy::default()), [ValidityFlag::ExpiredCertificate]);
}

#[test]
fn fr_92_a_certificate_with_no_expiry_date_is_held_to_the_certificate_limit() {
    let mut cert = file(1, Ownership::Ours, false);
    cert.doc_type = DocType::Certificate;
    cert.doc_date = Some(date("2025-01-01"));
    assert_eq!(flags(&cert, "certificate", &policy(DatedFact::Certificates, 365)), [ValidityFlag::ExpiredCertificate]);
    assert_eq!(flags(&cert, "certificate", &policy(DatedFact::Certificates, 800)), []);
    assert_eq!(
        flags(&cert, "certificate", &OrgPolicy::default()),
        [ValidityFlag::ExpiredCertificate],
        "the default limit for certificates is 365 days"
    );
}

#[test]
fn fr_92_a_price_older_than_the_price_limit_is_flagged() {
    let old = file(1, Ownership::Ours, false);
    let limit = policy(DatedFact::Prices, 180);
    for priced in ["Lump sum: USD 1,200,000", "Rate of ₦ 45,000 per day", "Total 300000 NGN", "EUR2500 per unit"] {
        assert_eq!(flags(&old, priced, &limit), [ValidityFlag::OldPrice], "{priced}");
    }
    assert_eq!(flags(&old, "We welded 40 km of pipeline.", &limit), []);
    assert_eq!(
        flags(&old, "USD 1,200,000", &OrgPolicy::default()),
        [ValidityFlag::OldPrice],
        "the default limit for prices is 90 days"
    );
    let fresh = SourceFile { doc_date: Some(date("2026-12-01")), ..old.clone() };
    assert_eq!(flags(&fresh, "USD 1,200,000", &limit), []);
}

#[test]
fn fr_92_a_price_or_certificate_of_unknown_date_is_flagged_whatever_the_limit() {
    let undated = SourceFile { doc_type: DocType::Certificate, doc_date: None, ..file(1, Ownership::Ours, false) };
    let generous = policy(DatedFact::Prices, u32::MAX);
    assert_eq!(flags(&undated, "Fee: USD 900", &generous), [ValidityFlag::ExpiredCertificate, ValidityFlag::OldPrice]);
    let dated = SourceFile { doc_date: Some(date("1990-01-01")), ..undated };
    assert_eq!(flags(&dated, "Fee: USD 900", &generous), []);
}

#[test]
fn fr_13_an_older_policy_with_the_same_title_is_superseded() {
    let versions = [
        PolicyVersion { file_id: fid(1), title: "HSE Policy", doc_date: date("2023-01-01") },
        PolicyVersion { file_id: fid(2), title: "hse policy.", doc_date: date("2025-01-01") },
        PolicyVersion { file_id: fid(3), title: "Drug and Alcohol Policy", doc_date: date("2020-01-01") },
        PolicyVersion { file_id: fid(4), title: "", doc_date: date("2019-01-01") },
    ];
    assert_eq!(superseded_policies(&versions), BTreeSet::from([fid(1)]));
    let mut old = file(1, Ownership::Ours, false);
    old.superseded = true;
    assert_eq!(flags(&old, "policy", &OrgPolicy::default()), [ValidityFlag::SupersededPolicy]);
}

#[test]
fn proven_rank_never_lifts_a_hold() {
    let mut proven = file(1, Ownership::NotOurs, true);
    proven.privacy = BTreeSet::from([PrivacyFlag::Confidential]);
    let files = BTreeMap::from([(1, proven)]);
    let map = ranked(&files, &fuse(&hits(&[1]), &[]), &OrgPolicy::default());
    assert!(map[0].proven);
    assert_eq!(
        map[0].reuse(&BTreeSet::new()),
        Reuse::Blocked(BTreeSet::from([Hold::Privacy(PrivacyFlag::Confidential), Hold::NotOurs]))
    );
}

#[test]
fn fr_92_by_default_an_old_or_undated_certificate_or_price_is_flagged() {
    let text = "ISO 14001 certificate. Audit fee USD 3,000.";
    for doc_date in [Some(date("2014-09-01")), None] {
        let cert = SourceFile { doc_type: DocType::Certificate, doc_date, ..file(1, Ownership::Ours, true) };
        assert_eq!(
            flags(&cert, text, &OrgPolicy::default()),
            [ValidityFlag::ExpiredCertificate, ValidityFlag::OldPrice],
            "{doc_date:?}"
        );
    }
    let recent = SourceFile {
        doc_type: DocType::Certificate,
        doc_date: Some(date("2026-12-01")),
        ..file(1, Ownership::Ours, true)
    };
    assert_eq!(flags(&recent, text, &OrgPolicy::default()), []);
}
