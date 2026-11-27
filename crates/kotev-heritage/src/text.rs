//! Word matching shared by the rule tables in this crate.

/// Lowercase with accents removed, so "Réunions", "RÉUNIONS" and "Re\u{301}unions" compare
/// equal.
// shortcut: kotev-polish holds the same fold, over Latin-1 and Latin Extended-A letters plus
// combining marks; move one copy to kotev-domain once core takes it.
pub(crate) fn fold(text: &str) -> String {
    const FROM: &str = "àáâãäåçèéêëìíîïñòóôõöùúûüýÿāăąćĉċčďēĕėęěĝğġģĥĩīĭįĵķĺļľńņňōŏőŕŗřśŝşšţťũūŭůűųŵŷźżžøđħıŀłŧ";
    const TO: &str = "aaaaaaceeeeiiiinooooouuuuyyaaaccccdeeeeegggghiiiijklllnnnooorrrssssttuuuuuuwyzzzodhillt";
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| {
            if c.is_ascii() {
                return c;
            }
            FROM.chars().position(|from| from == c).and_then(|at| TO.chars().nth(at)).unwrap_or(c)
        })
        .collect()
}

/// Lowercase words: maximal runs of letters and digits.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// Whether `phrase`, lowercase words separated by single spaces, occurs as consecutive words.
pub(crate) fn has_phrase(words: &[String], phrase: &str) -> bool {
    let target: Vec<&str> = phrase.split(' ').collect();
    words.windows(target.len()).any(|window| window.iter().zip(&target).all(|(word, want)| word == want))
}

pub(crate) fn has_any(words: &[String], phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| has_phrase(words, phrase))
}

/// The text of `phrase` as it is written in `text`, found without regard to ASCII case.
pub(crate) fn find_as_written<'a>(text: &'a str, phrase: &str) -> Option<&'a str> {
    let at = text.to_ascii_lowercase().find(phrase)?;
    text.get(at..at + phrase.len())
}
