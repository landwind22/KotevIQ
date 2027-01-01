#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! End-to-end hybrid search over the real SQLCipher + sqlite-vec (1,024-dim cosine) store
//! and the pinned `BAAI/bge-m3` embedding model (ADR-0057).

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use kotev_ai::{API_KEY_ENV, ApiKey, LlamaClient, ModelRole, llama_server_args, model_for, verify_model};
use kotev_app::ports::{ChunkIndex, Embedder, PortResult};
use kotev_domain::tender::PageNo;
use kotev_heritage::chunking::MAX_CHUNK_CHARS;
use kotev_heritage::hybrid_search;
use kotev_store::{EMBEDDING_DIM, NewChunk, SourceFile, Store};
use kotev_testkit::fakes::FakeDigest;
use kotev_testkit::fixtures::{sha, ts, uuid7};

struct FixedEmbedder(Vec<f32>);

impl Embedder for FixedEmbedder {
    fn embed(&self, texts: &[&str]) -> PortResult<Vec<Vec<f32>>> {
        Ok(vec![self.0.clone(); texts.len()])
    }
}

fn basis(axis: usize) -> Vec<f32> {
    let mut v = vec![0.0; EMBEDDING_DIM];
    v[axis] = 1.0;
    v
}

#[test]
fn uc_04_hybrid_search_runs_over_the_real_1024_dim_cosine_store_and_fuses_keyword_and_semantic_hits() {
    assert_eq!(EMBEDDING_DIM, 1024);
    let entry = model_for(ModelRole::Embedding).unwrap();
    assert_eq!(entry.file_name, "bge-m3-q8_0.gguf");
    assert_eq!(entry.licence, "MIT");

    let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
    let v0 = basis(0);
    let v1 = basis(1);
    // Closer to the question than passage 0 is, so the order of the three does not rest on a tie.
    let mut v2 = basis(2);
    v2[1] = 0.2;
    let headings = vec!["Section 4".to_owned(), "Certificates".to_owned()];
    let chunks = [
        NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text: "ISO 14001 environmental certificate for waste management",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(&v0),
        },
        NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text: "ISO 45001 occupational health and safety accreditation",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(&v1),
        },
        NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text: "Audited financial statements for three consecutive fiscal years",
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(&v2),
        },
    ];
    let file = SourceFile {
        file_id: uuid7(810),
        folder_id: uuid7(910),
        path: Path::new("C:/Records/bge-m3-hybrid.pdf"),
        sha256: &sha(7),
        size: 4_096,
        modified_at: ts("2026-12-19T09:00:00Z"),
        margins: "",
    };
    let rowids = store.index_file(&file, &chunks).unwrap();

    // Query with zero keyword overlap: FTS5 returns nothing, semantic search finds chunk 1 first.
    assert_eq!(store.keyword_search("workplace injury prevention", 5).unwrap(), []);
    let semantic_only =
        hybrid_search(&store, Some(&FixedEmbedder(v1.clone())), "workplace injury prevention", 3).unwrap();
    assert_eq!(semantic_only[0].chunk_rowid, rowids[1]);
    assert_eq!(semantic_only[0].keyword_rank, None);
    assert_eq!(semantic_only[0].vector_rank, Some(1));

    // The words find chunks 0 and 1, in this order. The vector finds chunk 1 first and chunk 0 last, so chunk 1 wins.
    let fused = hybrid_search(&store, Some(&FixedEmbedder(v1)), "ISO", 3).unwrap();
    assert_eq!(fused[0].chunk_rowid, rowids[1]);
    assert!(fused[0].keyword_rank.is_some());
    assert_eq!(fused[0].vector_rank, Some(1));
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap()
}

#[test]
#[ignore = "requires local llama-server binary and SHA-256-verified bge-m3-q8_0.gguf"]
fn live_bge_m3_end_to_end_semantic_and_multilingual_hybrid_search() {
    let model_path = std::env::var_os("KOTEV_BGE_M3_MODEL")
        .map_or_else(|| home_dir().join(".local/share/KotevIQ/models/bge-m3-q8_0.gguf"), PathBuf::from);
    let server_bin = std::env::var_os("KOTEV_LLAMA_SERVER")
        .map_or_else(|| home_dir().join(".local/bin/llama-server"), PathBuf::from);

    let entry = model_for(ModelRole::Embedding).unwrap();
    let verified = verify_model(entry, &model_path).unwrap();

    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let session_key = "kotev-live-bge-m3-test-key";
    let mut args = llama_server_args(&verified, port);
    args.push("--no-webui".into());
    let child = Command::new(&server_bin)
        .args(&args)
        .env(API_KEY_ENV, session_key)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _guard = ChildGuard(child);

    let client = LlamaClient::new(
        &format!("http://127.0.0.1:{port}"),
        ApiKey::new(session_key.to_owned()).unwrap(),
        Duration::from_secs(60),
    )
    .unwrap();

    // Wait until llama-server answers an embedding request.
    let mut ready = false;
    for _ in 0..100 {
        if client.embed(&["ready"]).is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(ready, "llama-server did not become ready on 127.0.0.1:{port}");

    // Dense 1,200-char chunk (>512 tokens) proves --ubatch-size 2048 --batch-size 2048 works.
    let dense_chunk: String =
        "4.2.1|DN600/PN100|API-5L-X65|100%PAUT|ISO45001|".repeat(30).chars().take(MAX_CHUNK_CHARS).collect();
    let dense_vec = client.embed(&[dense_chunk.as_str()]).unwrap();
    assert_eq!(dense_vec.len(), 1);
    assert_eq!(dense_vec[0].len(), EMBEDDING_DIM);

    let texts = [
        "The Contractor holds current OHSAS/ISO 45001 occupational health and safety management certification.",
        "All girth welds on the 24-inch transmission line undergo 100% phased-array ultrasonic non-destructive examination per API 1104.",
        "Environmental management system audited against ISO 14001 covering spill containment and waste disposal.",
        "Audited annual financial statements for the past three fiscal years confirm turnover exceeding USD 40 million.",
    ];
    let embeddings = client.embed(&texts).unwrap();
    assert_eq!(embeddings.len(), texts.len());
    assert!(embeddings.iter().all(|v| v.len() == EMBEDDING_DIM));

    let store = Store::open_in_memory(Arc::new(FakeDigest)).unwrap();
    let headings = vec!["Past Tenders".to_owned()];
    let chunks: Vec<NewChunk<'_>> = texts
        .iter()
        .zip(&embeddings)
        .map(|(text, emb)| NewChunk {
            page: Some(PageNo::MIN),
            heading_path: &headings,
            text,
            goes_on: false,
            ocr_used: false,
            ocr_confidence: None,
            embedding: Some(emb),
        })
        .collect();
    let file = SourceFile {
        file_id: uuid7(811),
        folder_id: uuid7(911),
        path: Path::new("C:/Records/live-bge-m3.pdf"),
        sha256: &sha(8),
        size: 8_192,
        modified_at: ts("2026-12-19T11:00:00Z"),
        margins: "",
    };
    let rowids = store.index_file(&file, &chunks).unwrap();

    // 1. Paraphrased English query with zero keyword overlap.
    let q_en = "pipe joint flaw inspection using sound waves";
    assert_eq!(store.keyword_search(q_en, 5).unwrap(), []);
    let hits_en = hybrid_search(&store, Some(&client), q_en, 3).unwrap();
    assert_eq!(hits_en[0].chunk_rowid, rowids[1], "ultrasonic weld NDT chunk should rank #1");
    assert_eq!(hits_en[0].vector_rank, Some(1));

    // 2. Cross-lingual French query against English chunks with zero keyword overlap.
    let q_fr = "gestion des dechets et prevention de la pollution ecologique";
    assert_eq!(store.keyword_search(q_fr, 5).unwrap(), []);
    let hits_fr = hybrid_search(&store, Some(&client), q_fr, 3).unwrap();
    assert_eq!(hits_fr[0].chunk_rowid, rowids[2], "ISO 14001 environmental chunk should rank #1 for French query");
    assert_eq!(hits_fr[0].vector_rank, Some(1));
}
