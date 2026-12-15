//! Text equivalents from extract/lookup.py TEXT_ENTITIES, including
//! the headword and overstrike tables from extract/build_db.py.
use regex::Regex;
use std::sync::LazyLock;

static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&([^&<>.\s]+)\.").unwrap());

/// Decode once. Keep unknown tokens visible and leave stress handling to the caller.
pub fn decode(text: &str) -> String {
    ENTITY
        .replace_all(text, |caps: &regex::Captures<'_>| {
            match &caps[1] {
                "Aang" => "Å",
                "Ae" => "Æ",
                "Eacu" => "É",
                "Oe" => "Œ",
                "Pi" => "Π",
                "Uacu" => "Ú",
                "Uuml" => "Ü",
                "aacu" => "á",
                "aang" => "å",
                "abreve" => "ă",
                "acirc" => "â",
                "acu" => "\u{0301}",
                "ae" => "æ",
                "agrave" => "à",
                "alpha" => "α",
                "amac" => "ā",
                "amp" => "&",
                "and" => "and",
                "asg" => "ᵹ",
                "atilde" => "ã",
                "auml" => "ä",
                "beta" => "β",
                "breve" => "\u{0306}",
                "cacu" => "ć",
                "cced" => "ç",
                "cdil" => "\u{0327}",
                "chacek" => "č",
                "cprt" => "©",
                "cq" => "’",
                "dag" => "†",
                "dd" => "..",
                "ddd" => "…",
                "deg" => "°",
                "dotab" => "\u{0307}",
                "dotbl" => "\u{0323}",
                "dubh" => "~",
                "eacu" => "é",
                "ecirc" => "ê",
                "edh" => "ð",
                "egrave" => "è",
                "ehacek" => "ě",
                "em" => "–",
                "emem" => "—",
                "en" => "-",
                "es" => " ",
                "euml" => "ë",
                "hacek" => "\u{030c}",
                "iacu" => "í",
                "icirc" => "î",
                "imac" => "ī",
                "iuml" => "ï",
                "ntilde" => "ñ",
                "oacu" => "ó",
                "obar" => "ø",
                "ocirc" => "ô",
                "oe" => "œ",
                "ohook" => "ǫ",
                "omac" => "ō",
                "oq" => "‘",
                "or" => "or",
                "ouml" => "ö",
                "p" => "´",
                "pi" => "π",
                "psi" => "ψ",
                "pstlg" => "£",
                "recipe" => "℞",
                "reg" => "®",
                "shacek" => "š",
                "sm" => "'",
                "smm" => "\"",
                "sur" => "ʳ",
                "th" => "Þ",
                "trli" => "‖",
                "ts" => " ",
                "uacu" => "ú",
                "ucirc" => "û",
                "ugrave" => "ù",
                "umac" => "ū",
                "uuml" => "ü",
                "ygh" => "ȝ",
                "zeta" => "ζ",
                _ => &caps[0],
            }
            .to_owned()
        })
        .into_owned()
}

#[test]
fn converts_overstrikes_and_preserves_unknowns() {
    assert_eq!(
        decode("&sm.&ae.g&breve.&new.&amp.ae."),
        "'æg\u{306}&new.&ae."
    );
}
