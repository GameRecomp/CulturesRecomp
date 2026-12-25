// SPDX-License-Identifier: MIT
//! The language of an install. Several games ship the same executable in every language, so
//! its hash does not tell them apart: GOG's `goggame-*.info` does ("language").

use rc_manifest::Manifest;

/// (GOG's name, the variants' code, the language's own name)
pub const LANGUAGES: [(&str, &str, &str); 6] = [
    ("english", "en", "English"),
    ("german", "de", "Deutsch"),
    ("spanish", "es", "Español"),
    ("french", "fr", "Français"),
    ("italian", "it", "Italiano"),
    ("polish", "pl", "Polski"),
];

/// The file of an install that names its language.
pub fn is_info_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("goggame-") && name.ends_with(".info")
}

/// The code of the language a `goggame-*.info` names.
pub fn code_in(info: &[u8]) -> Option<&'static str> {
    let text = String::from_utf8_lossy(info).to_ascii_lowercase();
    let (_, rest) = text.split_once("\"language\"")?;
    let (_, rest) = rest.split_once(':')?;
    let (_, rest) = rest.split_once('"')?;
    let (said, _) = rest.split_once('"')?;
    LANGUAGES.iter().find(|l| l.0 == said).map(|l| l.1)
}

/// The language's own name for a variant ("gog-de": Deutsch).
pub fn name_of(variant: &str) -> Option<&'static str> {
    let code = variant.rsplit('-').next()?;
    LANGUAGES.iter().find(|l| l.1 == code).map(|l| l.2)
}

/// `variant` as the install's language has it: the same edition in that language, if the
/// manifest knows one.
pub fn variant(manifest: &Manifest, variant: String, info: Option<&[u8]>) -> String {
    let Some(code) = info.and_then(code_in) else {
        return variant;
    };
    let edition = variant.split('-').next().unwrap_or_default();
    let spoken = format!("{edition}-{code}");
    if manifest.variants.iter().any(|v| v.id == spoken) {
        spoken
    } else {
        variant
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gog_writes_the_language_either_way() {
        for (info, code) in [
            (&b"{ \"language\"   : \"German\", }"[..], "de"),
            (b"{\n\t\"language\" : \"german\"\n}", "de"),
            (b"{ \"language\": \"Spanish\" }", "es"),
        ] {
            assert_eq!(code_in(info), Some(code));
        }
        assert_eq!(code_in(b"{}"), None);
        assert_eq!(name_of("gold-de"), Some("Deutsch"));
    }
}
