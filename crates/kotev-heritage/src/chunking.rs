//! Splits a parsed document into chunks for the keyword and vector indexes. Each chunk keeps its
//! page, heading path, and OCR metadata, preserving Markdown table row boundaries and repeating
//! table headers across split chunks (spec, "Chunk and vector").

use kotev_app::ports::ParsedDocument;
use kotev_domain::tender::PageNo;

/// The most characters in one chunk. Paragraphs and tables never cross a page boundary.
pub const MAX_CHUNK_CHARS: usize = 1_200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub page: PageNo,
    pub heading_path: Vec<String>,
    /// Prose paragraphs with collapsed whitespace, or Markdown pipe tables with preserved newlines.
    pub text: String,
    /// True when the next chunk continues the same paragraph or table.
    pub goes_on: bool,
    pub ocr_used: bool,
    pub ocr_confidence: Option<u8>,
}

/// Chunks every page. Empty pages give no chunk.
pub fn chunk_document(doc: &ParsedDocument) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    for page in &doc.pages {
        chunks.extend(packed(&page.text).into_iter().map(|(text, goes_on)| Chunk {
            page: page.number,
            heading_path: page.heading_path.clone(),
            text,
            goes_on,
            ocr_used: page.ocr_used,
            ocr_confidence: page.ocr_confidence,
        }));
    }
    chunks
}

/// The passages of one text, in its order.
pub fn passages(text: &str) -> Vec<String> {
    packed(text).into_iter().map(|(passage, _)| passage).collect()
}

enum PagePiece {
    Prose(String),
    Table { header: String, separator: String, rows: Vec<String> },
}

fn packed(text: &str) -> Vec<(String, bool)> {
    let mut packer = Packer { done: Vec::new(), open: String::new() };
    for piece in split_pieces(text) {
        match piece {
            PagePiece::Prose(paragraph) => packer.add_prose(&paragraph),
            PagePiece::Table { header, separator, rows } => packer.add_table(&header, &separator, &rows),
        }
    }
    packer.flush(false);
    packer.done
}

fn is_table_row(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('|') && trimmed.len() >= 2
}

fn is_separator_row(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') || !trimmed.contains('-') {
        return false;
    }
    let inner = trimmed.trim_matches('|');
    let mut saw_cell = false;
    for cell in inner.split('|') {
        let cell = cell.trim();
        if cell.is_empty() {
            continue;
        }
        if !cell.contains('-') || !cell.chars().all(|ch| ch == '-' || ch == ':' || ch.is_whitespace()) {
            return false;
        }
        saw_cell = true;
    }
    saw_cell
}

fn split_pieces(text: &str) -> Vec<PagePiece> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut prose: Vec<&str> = Vec::new();
    let mut idx = 0;
    while idx < lines.len() {
        let line = lines[idx];
        if line.trim().is_empty() {
            flush_prose(&mut prose, &mut out);
            idx += 1;
            continue;
        }
        if idx + 1 < lines.len() && is_table_row(line) && is_separator_row(lines[idx + 1]) {
            flush_prose(&mut prose, &mut out);
            let header = line.trim().to_owned();
            let separator = lines[idx + 1].trim().to_owned();
            idx += 2;
            let mut rows = Vec::new();
            while idx < lines.len() && !lines[idx].trim().is_empty() && is_table_row(lines[idx]) {
                rows.push(lines[idx].trim().to_owned());
                idx += 1;
            }
            out.push(PagePiece::Table { header, separator, rows });
            continue;
        }
        prose.push(line);
        idx += 1;
    }
    flush_prose(&mut prose, &mut out);
    out
}

fn flush_prose(open: &mut Vec<&str>, out: &mut Vec<PagePiece>) {
    if !open.is_empty() {
        out.push(PagePiece::Prose(open.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")));
        open.clear();
    }
}

struct Packer {
    done: Vec<(String, bool)>,
    open: String,
}

impl Packer {
    fn add_prose(&mut self, paragraph: &str) {
        let len = paragraph.chars().count();
        if len > MAX_CHUNK_CHARS {
            self.flush(false);
            for word in paragraph.split(' ') {
                self.add_word(word);
            }
            self.flush(false);
        } else if !self.open.is_empty() && self.open.chars().count() + 1 + len > MAX_CHUNK_CHARS {
            self.flush(false);
            self.open.push_str(paragraph);
        } else {
            if !self.open.is_empty() {
                self.open.push('\n');
            }
            self.open.push_str(paragraph);
        }
    }

    fn add_table(&mut self, header: &str, separator: &str, rows: &[String]) {
        let prefix = format!("{header}\n{separator}");
        let full = if rows.is_empty() { prefix.clone() } else { format!("{prefix}\n{}", rows.join("\n")) };
        let full_len = full.chars().count();
        if full_len <= MAX_CHUNK_CHARS {
            if !self.open.is_empty() && self.open.chars().count() + 1 + full_len > MAX_CHUNK_CHARS {
                self.flush(false);
            }
            if !self.open.is_empty() {
                self.open.push('\n');
            }
            self.open.push_str(&full);
            return;
        }
        self.flush(false);
        if rows.is_empty() {
            self.push_exact_chunks(&prefix, false);
            return;
        }
        let prefix_len = prefix.chars().count();
        let mut has_row = false;
        self.open.push_str(&prefix);
        for (idx, row) in rows.iter().enumerate() {
            let row_len = row.chars().count();
            let more_rows = idx + 1 < rows.len();
            if prefix_len + 1 + row_len > MAX_CHUNK_CHARS {
                if has_row {
                    self.flush(true);
                } else {
                    self.open.clear();
                }
                let combined = format!("{prefix}\n{row}");
                self.push_exact_chunks(&combined, more_rows);
                has_row = false;
                if more_rows {
                    self.open.push_str(&prefix);
                }
                continue;
            }
            if has_row && self.open.chars().count() + 1 + row_len > MAX_CHUNK_CHARS {
                self.flush(true);
                self.open.push_str(&prefix);
            }
            self.open.push('\n');
            self.open.push_str(row);
            has_row = true;
        }
        self.flush(false);
    }

    fn push_exact_chunks(&mut self, text: &str, trailing_goes_on: bool) {
        let chars: Vec<char> = text.chars().collect();
        let total = chars.len().div_ceil(MAX_CHUNK_CHARS);
        for (idx, piece) in chars.chunks(MAX_CHUNK_CHARS).enumerate() {
            let chunk: String = piece.iter().collect();
            self.done.push((chunk, idx + 1 < total || trailing_goes_on));
        }
    }

    fn add_word(&mut self, word: &str) {
        let chars: Vec<char> = word.chars().collect();
        for piece in chars.chunks(MAX_CHUNK_CHARS) {
            if !self.open.is_empty() && self.open.chars().count() + 1 + piece.len() > MAX_CHUNK_CHARS {
                self.flush(true);
            }
            if !self.open.is_empty() {
                self.open.push(' ');
            }
            self.open.extend(piece);
        }
    }

    fn flush(&mut self, goes_on: bool) {
        if !self.open.is_empty() {
            self.done.push((std::mem::take(&mut self.open), goes_on));
        }
    }
}
