//! The tenant's glossary (ADR 030 decision 10): its own word for a term the pack declares, per language, replaced as
//! a whole word in the pack's texts on the surfaces the term's `uses` name. A per-screen override still wins.
use std::collections::BTreeMap;

use kernel_api::Reason;
use manifest::Manifest;
use manifest::i18n::{ENGLISH, TERM_FORMS, canonical_tag};
use serde::{Deserialize, Serialize};

use super::doc::{Labels, NOT_LABELS, override_in};

/// Where a text is shown; a glossary entry applies only on the surfaces its `uses` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// `/v1/meta` and the console.
    BackOffice,
    /// The screens payload a renderer reads.
    App,
    Onboarding,
    Messages,
}

/// A term's words in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    pub one: String,
    pub other: String,
}

impl Words {
    fn forms(&self) -> [(&'static str, &str); 2] {
        [(TERM_FORMS[0], &self.one), (TERM_FORMS[1], &self.other)]
    }
}

/// One glossary entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TermEntry {
    pub uses: Vec<Surface>,
    /// Language (a pack language tag) to the tenant's words.
    pub words: BTreeMap<String, Words>,
}

/// The glossary: term id to entry.
pub type Terms = BTreeMap<String, TermEntry>;

/// The publish refusals of a glossary against the pack `m`, with `max` the longest word.
pub(super) fn check(terms: &Terms, m: &Manifest, max: usize) -> Vec<Reason> {
    let mut out = vec![];
    let langs = m.languages();
    for (id, e) in terms {
        if !m.terms.iter().any(|t| t == id) {
            out.push(Reason::new("ui.overlay.unknown_term").with("term", id.as_str()));
            continue;
        }
        let repeated = e
            .uses
            .iter()
            .enumerate()
            .any(|(i, u)| e.uses[..i].contains(u));
        if e.uses.is_empty() || repeated {
            out.push(Reason::new("ui.overlay.format").with("path", format!("terms.{id}.uses")));
        }
        if e.words.is_empty() {
            out.push(Reason::new("ui.overlay.format").with("path", format!("terms.{id}.words")));
        }
        for (lang, w) in &e.words {
            for (form, word) in w.forms() {
                let key = format!("term.{id}.{form}");
                if !langs.contains(&lang.as_str()) {
                    out.push(
                        Reason::new("ui.overlay.unknown_label")
                            .with("lang", lang.as_str())
                            .with("key", key),
                    );
                    continue;
                }
                let n = word.trim().chars().count();
                if n == 0 || word.chars().count() > max || word.chars().any(char::is_control) {
                    out.push(
                        Reason::new("ui.overlay.label_length")
                            .with("lang", lang.as_str())
                            .with("key", key)
                            .with("max", max),
                    );
                }
            }
        }
    }
    out
}

/// What the glossary names that the pack `m` no longer has: `terms.<id>` or `terms.<id>.words.<lang>`.
pub(super) fn stale(terms: &Terms, m: &Manifest) -> Vec<String> {
    let langs = m.languages();
    let mut out = vec![];
    for (id, e) in terms {
        if !m.terms.contains(id) {
            out.push(format!("terms.{id}"));
            continue;
        }
        out.extend(
            e.words
                .keys()
                .filter(|l| !langs.contains(&l.as_str()))
                .map(|l| format!("terms.{id}.words.{l}")),
        );
    }
    out
}

/// The tenant's texts as a reader gets them: per-screen overrides, then the glossary over the pack's text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Texts {
    pub labels: Labels,
    pub terms: Terms,
}

impl Texts {
    /// The text of `key` for a reader of `locale` on `surface`: the tenant's override as written, else the pack's
    /// text with the glossary's words in place of the pack's (`reason.*` texts stay the pack's). `None`: no label.
    pub fn text(
        &self,
        m: &Manifest,
        key: &str,
        locale: Option<&str>,
        surface: Surface,
    ) -> Option<String> {
        if let Some(v) = override_in(m, &self.labels, key, locale) {
            return Some(v.to_string());
        }
        let (lang, pack) = pack_text(m, key, locale)?;
        if key.starts_with(NOT_LABELS) {
            return Some(pack.to_string());
        }
        Some(replace_words(pack, &self.pairs(m, &lang, surface)))
    }

    /// The (pack word, tenant word) pairs that apply in `lang` on `surface`, each also with a leading capital and
    /// in capitals (an uppercase heading), longest pack word first so `learners` is tried before `learner`.
    pub fn pairs(&self, m: &Manifest, lang: &str, surface: Surface) -> Vec<(String, String)> {
        if !m.languages().contains(&lang) {
            return vec![];
        }
        let mut out = vec![];
        for (id, e) in self
            .terms
            .iter()
            .filter(|(id, e)| m.terms.contains(id) && e.uses.contains(&surface))
        {
            let Some(w) = e.words.get(lang) else { continue };
            for (form, word) in w.forms() {
                if let Some(from) = pack_word(m, lang, &format!("term.{id}.{form}")) {
                    out.push((from.to_uppercase(), word.to_uppercase()));
                    out.push((capital(from), capital(word)));
                    out.push((from.to_string(), word.to_string()));
                }
            }
        }
        out.retain(|(f, _)| !f.is_empty());
        out.sort_by_key(|(f, _)| std::cmp::Reverse(f.chars().count()));
        out
    }
}

/// The pack's text of `key` and the language it is in, along the same lookup chain as [`Manifest::label_in`].
fn pack_text<'a>(m: &'a Manifest, key: &str, locale: Option<&str>) -> Option<(String, &'a str)> {
    let mut tag = locale.and_then(canonical_tag);
    while let Some(t) = tag.take().filter(|t| t != ENGLISH) {
        if let Some(v) = m.translations.get(&t).and_then(|l| l.get(key)) {
            return Some((t, v));
        }
        tag = t.rsplit_once('-').map(|(rest, _)| rest.to_string());
    }
    m.labels.get(key).map(|v| (ENGLISH.to_string(), v.as_str()))
}

/// The pack's word of a term key in exactly `lang` (no fallback: an English word never stands in a French text).
fn pack_word<'a>(m: &'a Manifest, lang: &str, key: &str) -> Option<&'a str> {
    if lang == ENGLISH {
        m.labels.get(key)
    } else {
        m.translations.get(lang).and_then(|l| l.get(key))
    }
    .map(String::as_str)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// Whether a word ends where `after` starts (its first character is not a letter or a digit).
fn word_ends(after: &str) -> bool {
    !after.chars().next().is_some_and(char::is_alphanumeric)
}

/// `text` with each whole-word occurrence of a pair's first word replaced by its second, in one pass (a replaced
/// word is never matched again). A word boundary is any character that is not a letter or a digit.
pub fn replace_words(text: &str, pairs: &[(String, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut prev_word = false;
    while i < text.len() {
        let rest = &text[i..];
        if !prev_word {
            let hit = pairs.iter().find(|(from, _)| {
                rest.starts_with(from.as_str()) && word_ends(&rest[from.len()..])
            });
            if let Some((from, to)) = hit {
                out.push_str(to);
                i += from.len();
                prev_word = true;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        prev_word = c.is_alphanumeric();
        i += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn only_whole_words_are_replaced_and_never_twice() {
        let p = pairs(&[
            ("Learners", "Students"),
            ("learners", "students"),
            ("Learner", "Student"),
            ("learner", "student"),
        ]);
        assert_eq!(replace_words("Add a learner", &p), "Add a student");
        assert_eq!(
            replace_words("Learners and learner's notes", &p),
            "Students and student's notes"
        );
        assert_eq!(
            replace_words("learnership, xlearner, learner2", &p),
            "learnership, xlearner, learner2",
            "a glossary word replaces whole words only"
        );
        let swap = pairs(&[("tutor", "learner"), ("learner", "tutor")]);
        assert_eq!(
            replace_words("tutor meets learner", &swap),
            "learner meets tutor"
        );
    }

    #[test]
    fn the_glossary_applies_on_its_surfaces_and_an_override_wins() {
        let m = manifest::tutoring();
        let words = |one: &str, other: &str| Words {
            one: one.into(),
            other: other.into(),
        };
        let mut t = Texts::default();
        t.terms.insert(
            "learner".into(),
            TermEntry {
                uses: vec![Surface::BackOffice],
                words: BTreeMap::from([
                    ("en".into(), words("student", "students")),
                    ("fr".into(), words("apprenant", "apprenants")),
                ]),
            },
        );
        let key = "entity.learner";
        assert_eq!(
            t.text(m, key, None, Surface::BackOffice).as_deref(),
            Some("Student")
        );
        assert_eq!(
            t.text(m, key, Some("fr"), Surface::BackOffice).as_deref(),
            Some("Apprenant")
        );
        for s in [Surface::App, Surface::Onboarding, Surface::Messages] {
            assert_eq!(
                t.text(m, key, None, s).as_deref(),
                Some("Learner"),
                "{s:?} is not in uses"
            );
        }
        let en = t.pairs(m, "en", Surface::BackOffice);
        assert_eq!(
            replace_words("NEW LEARNERS, a learnership", &en),
            "NEW STUDENTS, a learnership",
            "capitals keep their case; a word inside another stays"
        );
        t.terms.insert(
            "session".into(),
            TermEntry {
                uses: vec![Surface::BackOffice],
                words: BTreeMap::from([("en".into(), words("lesson", "lessons"))]),
            },
        );
        assert_eq!(
            t.text(
                m,
                "reason.occurrence.ends_before_start",
                None,
                Surface::BackOffice
            )
            .as_deref(),
            Some("The session ends before it starts"),
            "a reason text stays the pack's"
        );
        t.terms.remove("session");
        t.labels.insert(
            "en".into(),
            BTreeMap::from([(key.to_string(), "Pupil".to_string())]),
        );
        assert_eq!(
            t.text(m, key, None, Surface::BackOffice).as_deref(),
            Some("Pupil"),
            "the override wins"
        );
        assert!(check(&t.terms, m, 120).is_empty());
        t.terms.insert("wizard".into(), t.terms["learner"].clone());
        let codes: Vec<_> = check(&t.terms, m, 3).into_iter().map(|r| r.code).collect();
        assert!(
            codes.contains(&"ui.overlay.unknown_term".to_string())
                && codes.contains(&"ui.overlay.label_length".to_string()),
            "{codes:?}"
        );
        assert_eq!(stale(&t.terms, m), vec!["terms.wizard".to_string()]);
    }
}
