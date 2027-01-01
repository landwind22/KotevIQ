//! Word forms: the stem of a word, and the root its whole family shares.
//!
//! A stem drops a plural or verb ending ("certificates", "certificate"). The confidence rule compares
//! stems. A root also drops the endings that make one word from another ("certify", "certificate"),
//! so it finds a clause that says the same thing in another form.

/// Endings that make one word from another, longest first, and what the root ends in instead.
#[rustfmt::skip]
const ENDINGS: &[(&str, &str)] = &[
    ("ification", "if"), ("ificate", "if"), ("isation", "is"), ("ization", "is"), ("ibility", ""), ("ability", ""),
    ("ation", ""), ("ement", ""), ("ator", ""), ("ment", ""), ("ance", ""), ("ence", ""), ("ship", ""),
    ("able", ""), ("ible", ""), ("ical", "ic"), ("tion", "t"), ("sion", "s"), ("ify", "if"), ("ise", "is"),
    ("ize", "is"), ("ate", ""), ("ive", ""), ("ous", ""), ("ity", ""), ("z", "s"), ("al", ""), ("er", ""),
    ("or", ""), ("at", ""), ("e", ""),
];

/// Word forms the endings do not reach.
#[rustfmt::skip]
const IRREGULAR: &[(&str, &str)] = &[
    ("paid", "pay"), ("payment", "pay"), ("built", "build"), ("written", "write"), ("held", "hold"),
    ("kept", "keep"), ("sent", "send"), ("taken", "take"), ("given", "give"), ("strength", "strong"),
    ("length", "long"), ("width", "wide"), ("depth", "deep"), ("height", "high"), ("weight", "weigh"),
    ("maintenance", "maintain"), ("licence", "licens"), ("compliance", "comply"), ("registration", "register"),
];

/// Words left whole, because cutting their ending would merge them with another word: an officer is
/// no office, and to complete a form is not the completion of the works.
#[rustfmt::skip]
const WHOLE: &[&str] = &[
    "charter", "completion", "daily", "department", "director", "document", "engineer", "formal", "format",
    "former", "generator", "internal", "liquidation", "liquidity", "manager", "number", "officer", "operator",
    "personal",
    "planner", "portal", "portion", "procuration", "receivership", "register", "sector", "signal", "statement", "station",
    "substation", "worker",
];

/// The shortest root a word may be cut to.
const MIN_ROOT: usize = 4;

/// A word without its plural and verb endings.
pub(crate) fn stem(word: &str) -> String {
    if word.len() > 5
        && let Some(base) = word.strip_suffix("ies")
    {
        return format!("{base}y");
    }
    if word.len() > 6
        && let Some(base) = word.strip_suffix("ing")
    {
        return base.to_owned();
    }
    if word.len() > 5
        && let Some(base) = word.strip_suffix("ed")
        && !base.ends_with('e')
    {
        return base.to_owned();
    }
    if word.len() > 4
        && ["shes", "ches", "xes", "sses"].iter().any(|plural| word.ends_with(plural))
        && let Some(base) = word.strip_suffix("es")
    {
        return base.to_owned();
    }
    match word.strip_suffix('s') {
        Some(stem) if word.len() > 3 && !word.ends_with("ss") => stem.to_owned(),
        _ => word.to_owned(),
    }
}

/// The part a family of words shares: "inspect", "inspector" and "inspection" are one root.
pub(crate) fn root(word: &str) -> String {
    let listed = |form: &str| {
        let irregular = IRREGULAR.iter().find(|(from, _)| *from == form).map(|(_, root)| *root);
        irregular.or_else(|| WHOLE.contains(&form).then_some(form)).map(str::to_owned)
    };
    if let Some(root) = listed(word) {
        return root;
    }
    if word.chars().any(|c| !c.is_ascii_lowercase()) || word.len() < MIN_ROOT {
        return word.to_owned();
    }
    let mut root = stem(word);
    if let Some(root) = listed(&root) {
        return root;
    }
    if let Some(base) = root.strip_suffix('i') {
        // "recertified" and "recertify".
        root = format!("{base}y");
    }
    for (ending, instead) in ENDINGS {
        if let Some(base) = root.strip_suffix(ending)
            && base.len() + instead.len() >= MIN_ROOT
        {
            root = format!("{base}{instead}");
        }
    }
    // "fitted" and "fit", "planning" and "plan".
    let mut last = root.chars().rev();
    if let (Some(a), Some(b)) = (last.next(), last.next())
        && a == b
        && !matches!(a, 'a' | 'e' | 'i' | 'o' | 'u' | 's' | 'l')
    {
        root.pop();
    }
    root
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn fr_97_the_forms_of_one_word_share_a_root() {
        for family in [
            &["inspect", "inspects", "inspected", "inspection", "inspector"][..],
            &["certify", "certified", "certifies", "certificate", "certificates", "certification"],
            &["recertified", "recertifies", "recertify"],
            &["accredited", "accreditation"],
            &["mobilise", "mobilize", "mobilisation", "mobilization", "mobilising"],
            &["supervise", "supervisor", "supervising", "supervisors"],
            &["apprentice", "apprentices", "apprenticeship"],
            &["approve", "approval", "approved"],
            &["complete", "completed", "completes"],
            &["large", "larger"],
            &["paid", "payment", "payments"],
            &["supervision", "supervise"],
            &["licence", "licences", "license", "licenses", "licensed", "licensing"],
        ] {
            let roots: BTreeSet<String> = family.iter().map(|word| root(word)).collect();
            assert_eq!(roots.len(), 1, "{family:?} gives {roots:?}");
        }
    }

    #[test]
    fn t_wrong_met_words_that_name_different_things_keep_different_roots() {
        for (a, b) in [
            ("office", "officer"),
            ("complete", "completion"),
            ("engine", "engineer"),
            ("state", "statement"),
            ("form", "format"),
            ("person", "personal"),
            ("contract", "contact"),
            ("general", "generator"),
            ("form", "former"),
            ("intern", "internal"),
            ("substance", "substation"),
            ("received", "receivership"),
            ("port", "portal"),
            ("works", "workers"),
            ("procure", "procuration"),
            ("operating", "operator"),
            ("operation", "operator"),
        ] {
            assert_ne!(root(a), root(b), "{a} and {b}");
        }
    }
}
