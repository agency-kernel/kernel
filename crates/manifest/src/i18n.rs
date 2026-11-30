//! Labels in more than one language. English (`i18n/en.yaml`) is the reference: every key the manifest names has an
//! English label (checked in `validate`). Another language is a file `i18n/<lang>.yaml` whose name is a BCP-47
//! language tag of the common shapes (`fr`, `pt-BR`, `zh-Hant`, `es-419`): each of its keys must have an English label
//! and use the same `{placeholders}`, so a translation never names a key nobody reads or drops a value. A key it
//! does not translate is read in English (`Manifest::label_in`). Any other file under `i18n/` is refused.
use std::collections::BTreeMap;

use crate::validate::placeholders;
use crate::{Manifest, ManifestError, err};

/// The reference language: its labels are `Manifest::labels`.
pub const ENGLISH: &str = "en";

/// The language of an `i18n/` file name (`fr.yaml` -> `fr`), when the name is `<BCP-47 tag>.yaml`.
pub fn language_of_file(name: &str) -> Option<&str> {
    let tag = name.strip_suffix(".yaml")?;
    is_language_tag(tag).then_some(tag)
}

/// A BCP-47 tag of the shapes a pack uses: a 2- or 3-letter lowercase language, then optionally a 4-letter script
/// (`Hant`) and a region (2 uppercase letters or 3 digits). Private-use and extension subtags are not label files.
pub fn is_language_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let Some(lang) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    let rest: Vec<&str> = parts.collect();
    let script = |s: &str| {
        s.len() == 4
            && s.as_bytes()[0].is_ascii_uppercase()
            && s.bytes().skip(1).all(|b| b.is_ascii_lowercase())
    };
    let region = |s: &str| {
        (s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()))
            || (s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
    };
    match rest.as_slice() {
        [] => true,
        [a] => script(a) || region(a),
        [a, b] => script(a) && region(b),
        _ => false,
    }
}

/// Adds one file's labels to its language's table; a key defined twice in one language (core and pack) is refused.
pub(crate) fn add(
    table: &mut BTreeMap<String, String>,
    path: &str,
    labels: BTreeMap<String, String>,
) -> Result<(), ManifestError> {
    for (k, v) in labels {
        if table.insert(k.clone(), v).is_some() {
            return Err(err(path, format!("label {k} defined twice")));
        }
    }
    Ok(())
}

/// Every translated key has an English label with the same placeholders.
pub(crate) fn check(m: &Manifest) -> Result<(), ManifestError> {
    for (lang, table) in &m.translations {
        let file = format!("i18n/{lang}.yaml");
        for (k, v) in table {
            let Some(en) = m.labels.get(k) else {
                return Err(err(&file, format!("label {k} has no English label")));
            };
            if placeholders(v) != placeholders(en) {
                return Err(err(
                    &file,
                    format!("label {k} does not use the English label's placeholders"),
                ));
            }
        }
    }
    Ok(())
}

impl Manifest {
    /// The label of `key` for a reader of `locale`: that language's text, else its primary language's (`fr-CA` reads
    /// `fr`), else English. `None` only when English has no label either. An unknown or malformed locale reads English.
    pub fn label_in(&self, key: &str, locale: Option<&str>) -> Option<&str> {
        let table = |lang: &str| self.translations.get(lang).and_then(|t| t.get(key));
        locale
            .filter(|l| *l != ENGLISH)
            .and_then(|l| table(l).or_else(|| l.split_once('-').and_then(|(p, _)| table(p))))
            .or_else(|| self.labels.get(key))
            .map(String::as_str)
    }

    /// The languages the manifest has labels in, English first.
    pub fn languages(&self) -> Vec<&str> {
        std::iter::once(ENGLISH)
            .chain(self.translations.keys().map(String::as_str))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Sources, tutoring_sources};

    /// The tutoring pack with extra files (path, text); an extra file replaces the pack's own at the same path (the
    /// pack ships its own `fr.yaml`).
    fn with(extra: &[(&'static str, &'static str)]) -> Result<Manifest, ManifestError> {
        let mut files = tutoring_sources().files;
        files.retain(|(p, _)| !extra.iter().any(|(e, _)| e == p));
        files.extend_from_slice(extra);
        Manifest::from_sources(&Sources { files })
    }

    const FR: &str = "packs/tutoring/i18n/fr.yaml";
    const FR_TEXT: &str =
        "entity.occurrence: \"Séance\"\noption.occurrence.delivery_mode.remote: \"À distance\"\n";

    #[test]
    fn a_pack_in_english_and_french_reads_both() {
        let m = with(&[(FR, FR_TEXT)]).unwrap();
        assert_eq!(m.languages(), ["en", "fr"]);
        assert_eq!(m.label_in("entity.occurrence", Some("fr")), Some("Séance"));
        assert_eq!(
            m.label_in("option.occurrence.delivery_mode.remote", Some("fr")),
            Some("À distance")
        );
        assert_eq!(m.label_in("entity.occurrence", Some("en")), Some("Session"));
        assert_eq!(m.label_in("entity.occurrence", None), Some("Session"));
        // A regional reader reads its language's labels.
        assert_eq!(
            m.label_in("entity.occurrence", Some("fr-CA")),
            Some("Séance")
        );
    }

    #[test]
    fn a_key_french_lacks_reads_english() {
        let m = with(&[(FR, FR_TEXT)]).unwrap();
        assert_eq!(
            m.label_in("option.occurrence.delivery_mode.in_person", Some("fr")),
            Some("In person"),
            "a missing French key falls back to English"
        );
        assert_eq!(m.label_in("no.such.key", Some("fr")), None);
    }

    #[test]
    fn an_unknown_locale_reads_english() {
        let m = with(&[(FR, FR_TEXT)]).unwrap();
        for l in ["de", "xx-YY", "", "FR", "../fr", "fr_FR"] {
            assert_eq!(
                m.label_in("entity.occurrence", Some(l)),
                Some("Session"),
                "locale {l:?} reads English"
            );
        }
    }

    #[test]
    fn an_unknown_file_in_i18n_is_refused() {
        for (path, what) in [
            ("packs/tutoring/i18n/notes.yaml", "not a language"),
            ("packs/tutoring/i18n/FR.yaml", "upper-case language"),
            ("packs/tutoring/i18n/fr_FR.yaml", "underscore"),
            ("packs/tutoring/i18n/fr.yml", "not .yaml"),
            ("packs/tutoring/i18n/fr-fr.yaml", "lower-case region"),
            ("packs/core/i18n/readme.yaml", "core, not a language"),
        ] {
            let e = with(&[(path, "entity.occurrence: \"x\"\n")]).expect_err(what);
            assert!(e.to_string().contains("unknown file"), "{what}: {e}");
        }
    }

    #[test]
    fn a_translation_must_match_an_english_label() {
        let e = with(&[(FR, "entity.nothing: \"Rien\"\n")]).unwrap_err();
        assert!(e.to_string().contains("has no English label"), "{e}");
        let e = with(&[(
            FR,
            "reason.membership.too_many_children: \"Trop d'enfants\"\n",
        )])
        .unwrap_err();
        assert!(e.to_string().contains("placeholders"), "{e}");
        assert!(
            with(&[(
                FR,
                "reason.membership.too_many_children: \"Au plus {max} enfants\"\n"
            )])
            .is_ok()
        );
        let e = with(&[
            (FR, FR_TEXT),
            ("packs/core/i18n/fr.yaml", "entity.occurrence: \"Cours\"\n"),
        ])
        .unwrap_err();
        assert!(e.to_string().contains("defined twice"), "{e}");
    }

    #[test]
    fn language_tags() {
        for t in [
            "en",
            "fr",
            "pt-BR",
            "zh-Hant",
            "zh-Hant-TW",
            "es-419",
            "ast",
        ] {
            assert!(is_language_tag(t), "{t}");
        }
        for t in [
            "",
            "f",
            "fren",
            "FR",
            "fr-",
            "fr-fr",
            "fr_FR",
            "fr-Latn-fr",
            "x-private",
            "en-US-x-y",
        ] {
            assert!(!is_language_tag(t), "{t}");
        }
    }
}
