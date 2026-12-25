//! Untrusted worker replies and Word-writer text must not panic the client.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

use kotev_worker_client::{DocxParagraph, DocxRun, check_docx_paragraphs, check_reply_line};

#[test]
fn fuzz_worker_reply_bytes_never_panic() {
    for n in 0..64 {
        let bytes = vec![n; usize::from(n) * 11];
        let _ = check_reply_line(&bytes);
    }
    assert!(!check_reply_line(b"{not a reply}"));
}

#[test]
fn fuzz_word_writer_text_never_panics() {
    let paragraphs: Vec<DocxParagraph> = (0..32)
        .map(|n| DocxParagraph {
            runs: vec![DocxRun { text: format!("clause {n} {}", "x".repeat(n)), inserted: None }],
        })
        .collect();
    assert!(check_docx_paragraphs(&paragraphs));
    let hostile =
        [DocxParagraph { runs: vec![DocxRun { text: "clause <w:t>injected</w:t>\u{0}\u{7}".into(), inserted: None }] }];
    assert!(check_docx_paragraphs(&hostile));
}
