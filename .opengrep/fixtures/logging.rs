// Fixture for .opengrep/rules/logging.yaml. Not compiled.

fn index(doc: &Document, entry: &DirEntry, requirement: &Requirement) {
    // ruleid: kotev-no-content-in-log-fields
    tracing::info!(path = %entry.path().display(), "indexed");
    // ruleid: kotev-no-content-in-log-fields
    tracing::warn!(?requirement.quote, "quote not found on page");
    // ruleid: kotev-no-content-in-log-fields
    info!(doc_id = %doc.id, name = %doc.file_name, "parsed");
    // ruleid: kotev-no-content-in-log-fields
    debug!(
        doc_id = %doc.id,
        title = %doc.title,
        "tender loaded"
    );
    // ruleid: kotev-no-content-in-log-fields
    tracing::error!(%text, "model output failed the schema");

    // ok: kotev-no-content-in-log-fields
    tracing::info!(doc_id = %doc.id, pages = doc.pages, "indexed the file at this path");
    // ok: kotev-no-content-in-log-fields
    tracing::debug!(subtitle_len = n, text_chars = count, "title length");
    // ok: kotev-no-content-in-log-fields
    let text = doc.text.clone();
}

// ruleid: kotev-instrument-must-skip-all
#[tracing::instrument]
fn parse(path: &std::path::Path) {}

// ruleid: kotev-instrument-must-skip-all
#[instrument(fields(doc_id = %id))]
fn load(id: DocId, path: &std::path::Path) {}

// ok: kotev-instrument-must-skip-all
#[instrument(skip_all, fields(doc_id = %id))]
fn read(id: DocId, path: &std::path::Path) {}
