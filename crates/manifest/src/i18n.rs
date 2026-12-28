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
    for (i, t) in m.terms.iter().enumerate() {
        let id_ok = !t.is_empty() && t.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
        if !id_ok || m.terms[..i].contains(t) {
            return Err(err(
                "pack.yaml",
                format!("term {t} is not a new lower-case id"),
            ));
        }
        for form in TERM_FORMS {
            let key = format!("term.{t}.{form}");
            if !m.labels.get(&key).is_some_and(|v| !v.trim().is_empty()) {
                return Err(err(
                    "i18n/en.yaml",
                    format!("term {t} has no English label {key}"),
                ));
            }
        }
    }
    let tables = std::iter::once((ENGLISH, &m.labels))
        .chain(m.translations.iter().map(|(l, t)| (l.as_str(), t)));
    for (lang, table) in tables {
        if let Some(p) = table.get(MESSAGE_DATE)
            && message_date_format(p).is_none()
        {
            return Err(err(
                &format!("i18n/{lang}.yaml"),
                format!(
                    "{MESSAGE_DATE} {p:?} is not YYYY, MM and DD, each once, joined by -, ., / or spaces"
                ),
            ));
        }
    }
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

/// A reader's locale in the canonical case of BCP-47 (`FR` -> `fr`, `zh-hant-tw` -> `zh-Hant-TW`), when it is a tag of
/// the shapes `is_language_tag` accepts; `None` (read as English) otherwise. Tags are case-insensitive, file names are
/// canonical: this is what lets `?locale=FR` read `fr.yaml`.
pub fn canonical_tag(locale: &str) -> Option<String> {
    let tag = locale
        .split('-')
        .enumerate()
        .map(|(i, sub)| match (i, sub.len()) {
            (0, _) => sub.to_ascii_lowercase(),
            (_, 4) => {
                let mut c = sub.to_ascii_lowercase();
                c[..1].make_ascii_uppercase();
                c
            }
            _ => sub.to_ascii_uppercase(),
        })
        .collect::<Vec<_>>()
        .join("-");
    is_language_tag(&tag).then_some(tag)
}

/// The i18n key of a message's date pattern (k-reader-time-zone part 3): `YYYY`, `MM` and `DD`, each once, joined by
/// `-`, `.`, `/` or spaces (`DD/MM/YYYY`). A language without it writes `YYYY-MM-DD`.
pub const MESSAGE_DATE: &str = "format.message_date";

/// A message date pattern as a chrono format (`DD/MM/YYYY` -> `%d/%m/%Y`); `None` unless it holds each of `YYYY`,
/// `MM` and `DD` once and nothing but separators besides.
pub fn message_date_format(pattern: &str) -> Option<String> {
    let mut rest = pattern;
    let mut out = String::new();
    let mut seen = [false; 3];
    while !rest.is_empty() {
        if let Some((i, (tok, f))) = [("YYYY", "%Y"), ("MM", "%m"), ("DD", "%d")]
            .iter()
            .enumerate()
            .find(|(_, (tok, _))| rest.starts_with(tok))
        {
            if std::mem::replace(&mut seen[i], true) {
                return None;
            }
            out.push_str(f);
            rest = &rest[tok.len()..];
        } else {
            let c = rest.chars().next()?;
            if !matches!(c, '-' | '.' | '/' | ' ') {
                return None;
            }
            out.push(c);
            rest = &rest[1..];
        }
    }
    (seen == [true; 3]).then_some(out)
}

/// The forms of a declared term, each an i18n key `term.<id>.<form>` (ADR 030 decision 10).
pub const TERM_FORMS: [&str; 2] = ["one", "other"];

/// The text of a tenant's own `labels` (by language) for a reader of `locale`: the tag, then each shorter one, then
/// English.
pub fn own_text<'a>(labels: &'a BTreeMap<String, String>, locale: Option<&str>) -> Option<&'a str> {
    let mut tag = locale.and_then(canonical_tag);
    while let Some(t) = tag {
        if let Some(v) = labels.get(&t) {
            return Some(v);
        }
        tag = t.rsplit_once('-').map(|(rest, _)| rest.to_string());
    }
    labels.get(ENGLISH).map(String::as_str)
}

impl Manifest {
    /// The label of `key` for a reader of `locale`, by RFC 4647 lookup: the canonical tag's text, else the tag with its
    /// last subtag dropped, and so on (`zh-Hant-TW`, `zh-Hant`, `zh`), else English. `None` only when English has no
    /// label either. A malformed locale, or one no file matches, reads English.
    pub fn label_in(&self, key: &str, locale: Option<&str>) -> Option<&str> {
        let mut tag = locale.and_then(canonical_tag);
        while let Some(t) = tag.take().filter(|t| t != ENGLISH) {
            if let Some(v) = self.translations.get(&t).and_then(|m| m.get(key)) {
                return Some(v);
            }
            tag = t.rsplit_once('-').map(|(rest, _)| rest.to_string());
        }
        self.labels.get(key).map(String::as_str)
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
    const CORE_FR: &str = "packs/core/i18n/fr.yaml";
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
        for l in [
            "de",
            "xx-YY",
            "",
            "../fr",
            "fr_FR",
            "fr-",
            "fr--CA",
            "f",
            "fr-Latn-CA-x",
        ] {
            assert_eq!(
                m.label_in("entity.occurrence", Some(l)),
                Some("Session"),
                "locale {l:?} reads English"
            );
        }
    }

    /// Tags are case-insensitive: any case reads the canonical file.
    #[test]
    fn a_locale_in_any_case_reads_its_language() {
        let m = with(&[(FR, FR_TEXT)]).unwrap();
        for l in ["FR", "Fr", "fr-ca", "FR-CA"] {
            assert_eq!(
                m.label_in("entity.occurrence", Some(l)),
                Some("Séance"),
                "{l:?}"
            );
        }
        assert_eq!(canonical_tag("zh-hant-tw").as_deref(), Some("zh-Hant-TW"));
        assert_eq!(canonical_tag("ES-419").as_deref(), Some("es-419"));
        assert_eq!(canonical_tag("fr_FR"), None);
    }

    /// RFC 4647 lookup: drop the last subtag until a language file has the key, then English.
    #[test]
    fn lookup_drops_one_subtag_at_a_time() {
        let m = with(&[
            (
                "packs/tutoring/i18n/zh-Hant.yaml",
                "entity.occurrence: \"課堂\"\n",
            ),
            (
                "packs/tutoring/i18n/zh.yaml",
                "entity.occurrence: \"课\"\nentity.membership: \"成员\"\n",
            ),
        ])
        .unwrap();
        assert_eq!(
            m.label_in("entity.occurrence", Some("zh-Hant-TW")),
            Some("課堂"),
            "zh-Hant-TW reads zh-Hant before zh"
        );
        assert_eq!(
            m.label_in("entity.membership", Some("zh-Hant-TW")),
            Some("成员"),
            "then zh"
        );
        assert_eq!(m.label_in("entity.occurrence", Some("zh-Hans")), Some("课"));
        assert_eq!(
            m.label_in("command.occurrence.cancel", Some("zh-Hant-TW")),
            Some("Cancel the session")
        );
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
        let e = with(&[(FR, "entity.nothing: \"Rien\"\n")])
            .expect_err("no refusal: a translation with no English label");
        assert!(e.to_string().contains("has no English label"), "{e}");
        // a core reason is translated in the core's own French file (a pack's would define it twice)
        let e = with(&[(
            CORE_FR,
            "reason.membership.too_many_children: \"Trop d'enfants\"\n",
        )])
        .expect_err("no refusal: a translation that drops a placeholder");
        assert!(e.to_string().contains("placeholders"), "{e}");
        assert!(
            with(&[(
                CORE_FR,
                "reason.membership.too_many_children: \"Au plus {max} enfants\"\n"
            )])
            .is_ok()
        );
        let e = with(&[(FR, FR_TEXT), (CORE_FR, "entity.occurrence: \"Cours\"\n")]).unwrap_err();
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
