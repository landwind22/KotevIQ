#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]
//! The model manifest and the hash check before a model is used (OWASP LLM03, supply chain).

use std::ffi::OsString;
use std::io::Write;

use kotev_ai::{
    AiError, MANIFEST, ModelEntry, ModelRole, Pin, ThreadPlan, Tier, cpu_thread_plan, llama_server_args,
    llama_server_args_for_cpus, model_for, verify_model,
};
use sha2::{Digest, Sha256};

const MODEL_BYTES: &[u8] = b"GGUF\x03\x00\x00\x00 a stand-in for model weights";

fn model_file() -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(MODEL_BYTES).unwrap();
    file
}

fn pinned(role: ModelRole, hex: &'static str, size_bytes: u64) -> ModelEntry {
    ModelEntry { file_name: "test.gguf", role, licence: "Apache-2.0", pin: Pin::Sha256 { hex, size_bytes } }
}

fn true_hash() -> &'static str {
    Box::leak(hex::encode(Sha256::digest(MODEL_BYTES)).into_boxed_str())
}

#[test]
fn owasp_llm03_a_model_whose_hash_matches_is_verified() {
    let file = model_file();
    let entry = pinned(ModelRole::Generation(Tier::Ram16Gb), true_hash(), MODEL_BYTES.len() as u64);
    let model = verify_model(&entry, file.path()).unwrap();
    assert_eq!(model.path(), file.path());
    assert_eq!(model.entry(), &entry);
}

#[test]
fn owasp_llm03_a_tampered_model_is_refused() {
    let file = model_file();
    let wrong = "0".repeat(64);
    let entry = pinned(ModelRole::Embedding, Box::leak(wrong.into_boxed_str()), MODEL_BYTES.len() as u64);
    assert_eq!(verify_model(&entry, file.path()), Err(AiError::ModelHashMismatch));
}

#[test]
fn owasp_llm03_a_model_of_the_wrong_size_is_refused_before_hashing() {
    let file = model_file();
    let entry = pinned(ModelRole::Embedding, true_hash(), MODEL_BYTES.len() as u64 + 1);
    assert_eq!(verify_model(&entry, file.path()), Err(AiError::ModelSizeMismatch));
}

#[test]
fn owasp_llm03_an_unset_hash_refuses_to_load_instead_of_skipping_the_check() {
    let file = model_file();
    for entry in MANIFEST.iter().filter(|entry| entry.pin == Pin::Unset) {
        assert_eq!(verify_model(entry, file.path()), Err(AiError::ModelHashUnset), "{}", entry.file_name);
    }
}

#[test]
fn a_missing_model_file_is_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let entry = pinned(ModelRole::Embedding, true_hash(), 1);
    assert_eq!(verify_model(&entry, &dir.path().join("absent.gguf")), Err(AiError::ModelUnreadable));
}

#[test]
fn the_manifest_covers_each_tier_and_the_embedding_model_with_a_licence() {
    for role in [
        ModelRole::Generation(Tier::Ram8Gb),
        ModelRole::Generation(Tier::Ram16Gb),
        ModelRole::Generation(Tier::Ram32Gb),
        ModelRole::Embedding,
    ] {
        let entry = model_for(role).unwrap();
        assert!(!entry.licence.is_empty() && entry.file_name.to_ascii_lowercase().ends_with(".gguf"), "{role:?}");
    }
    assert_eq!(model_for(ModelRole::Generation(Tier::Ram16Gb)).unwrap().licence, "Apache-2.0");
    assert_eq!(
        model_for(ModelRole::Generation(Tier::Ram16Gb)).unwrap().pin,
        Pin::Sha256 {
            hex: "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785",
            size_bytes: 5_027_783_488,
        }
    );
    let embedding = model_for(ModelRole::Embedding).unwrap();
    assert_eq!(embedding.file_name, "bge-m3-q8_0.gguf");
    assert_eq!(embedding.licence, "MIT");
    assert_eq!(
        embedding.pin,
        Pin::Sha256 {
            hex: "aa473d51f451a22f0fcf39ba3330c14bed38a385712b1113440f69df4047a173",
            size_bytes: 634_553_760,
        }
    );
}

#[test]
fn the_sidecar_listens_on_loopback_at_the_given_port_and_serves_the_verified_model() {
    let file = model_file();
    let generation = pinned(ModelRole::Generation(Tier::Ram16Gb), true_hash(), MODEL_BYTES.len() as u64);
    let model = verify_model(&generation, file.path()).unwrap();
    let expected: Vec<OsString> = ["--host", "127.0.0.1", "--port", "49731", "--model"]
        .into_iter()
        .map(OsString::from)
        .chain([file.path().as_os_str().to_owned()])
        .chain(
            [
                "--no-webui",
                "-np",
                "1",
                "-c",
                "4096",
                "-fa",
                "on",
                "-ctk",
                "q8_0",
                "-ctv",
                "q8_0",
                "--cache-reuse",
                "256",
                "-t",
                "6",
                "-tb",
                "10",
                "--reasoning",
                "off",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .collect();
    assert_eq!(llama_server_args_for_cpus(&model, 49731, 12), expected);

    let embedding = pinned(ModelRole::Embedding, true_hash(), MODEL_BYTES.len() as u64);
    let args = llama_server_args_for_cpus(&verify_model(&embedding, file.path()).unwrap(), 49732, 12);
    let expected_tail: Vec<OsString> =
        ["-t", "6", "-tb", "10", "--embeddings", "--ubatch-size", "2048", "--batch-size", "2048"]
            .into_iter()
            .map(OsString::from)
            .collect();
    assert!(args.ends_with(&expected_tail), "unexpected embedding args: {args:?}");
    assert!(!args.iter().any(|arg| arg.to_string_lossy().contains("key")), "the key travels in the environment");
}

#[test]
fn cpu_thread_plan_and_ram_tier_selection_match_hardware_bounds() {
    assert_eq!(cpu_thread_plan(1), ThreadPlan { decode: 2, batch: 2 });
    assert_eq!(cpu_thread_plan(4), ThreadPlan { decode: 2, batch: 2 });
    assert_eq!(cpu_thread_plan(8), ThreadPlan { decode: 4, batch: 6 });
    assert_eq!(cpu_thread_plan(12), ThreadPlan { decode: 6, batch: 10 });
    assert_eq!(cpu_thread_plan(24), ThreadPlan { decode: 8, batch: 10 });

    let gib = 1024_u64 * 1024 * 1024;
    assert_eq!(Tier::for_ram_bytes(8 * gib), Tier::Ram8Gb);
    assert_eq!(Tier::for_ram_bytes(16 * gib), Tier::Ram16Gb);
    assert_eq!(Tier::for_ram_bytes(32 * gib), Tier::Ram32Gb);
    assert_eq!(Tier::Ram8Gb.fallback_order(), &[Tier::Ram8Gb]);
    assert_eq!(Tier::Ram16Gb.fallback_order(), &[Tier::Ram16Gb, Tier::Ram8Gb]);
    assert_eq!(Tier::Ram32Gb.fallback_order(), &[Tier::Ram32Gb, Tier::Ram16Gb, Tier::Ram8Gb]);
}

#[test]
fn air_11_hardware_tiers_select_bounded_models_and_disable_webui_and_hidden_reasoning() {
    let file = model_file();
    for tier in [Tier::Ram8Gb, Tier::Ram16Gb, Tier::Ram32Gb] {
        let entry = model_for(ModelRole::Generation(tier)).unwrap();
        assert_eq!(entry.role, ModelRole::Generation(tier));
        let verified = verify_model(&pinned(entry.role, true_hash(), MODEL_BYTES.len() as u64), file.path()).unwrap();
        let args = llama_server_args(&verified, 49733);
        assert!(args.contains(&OsString::from("--no-webui")));
        assert!(args.windows(2).any(|w| w == [OsString::from("--reasoning"), OsString::from("off")]));
    }
}
