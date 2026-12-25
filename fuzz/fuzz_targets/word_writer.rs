#![no_main]

use kotev_worker_client::{DocxParagraph, DocxRun, check_docx_paragraphs};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data).into_owned();
    let paragraphs = [DocxParagraph { runs: vec![DocxRun { text, inserted: None }] }];
    let _ = check_docx_paragraphs(&paragraphs);
});
