//! The date a document gives after one of some words.
use chrono::NaiveDate;

/// How far after its word a date may stand, in characters ("issued in <a town>, on <date>").
const NEAR: usize = 80;
/// Room for the rest of that date and one beside it.
const BESIDE: usize = 60;
/// How far back a head is read for the day it speaks of, in characters.
const HEADS: usize = 400;
/// What a paper says of a birth besides its date, as in `nom de naissance`: no date comes after it.
const NAMES: &[&str] = &["nom", "name"];
/// The same before the word of the paper's date, where `lieu de naissance` holds no date either. After that word it may
/// (`lieu de naissance : Metz, 01/02/1990`).
const NAMES_AND_PLACES: &[&str] = &[
    "nom", "name", "lieu", "place", "ville", "city", "commune", "pays", "country",
];

/// What a head calls a day: `date et lieu de naissance`, `jour et lieu de naissance`.
const DAYS: &[&str] = &["date", "jour", "day"];
/// What stands before the day a paper was given.
const ON: &[&str] = &["le", "on"];

/// The months as documents write them, in the platform's languages, without accents.
const MONTHS: [[&str; 2]; 12] = [
    ["janvier", "january"],
    ["fevrier", "february"],
    ["mars", "march"],
    ["avril", "april"],
    ["mai", "may"],
    ["juin", "june"],
    ["juillet", "july"],
    ["aout", "august"],
    ["septembre", "september"],
    ["octobre", "october"],
    ["novembre", "november"],
    ["decembre", "december"],
];

/// Small letters without accents, each run of blanks one space, and one before a number printed against its label.
fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'û' | 'ù' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            // An accent written apart from its letter.
            '\u{300}'..='\u{36F}' => continue,
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if c.is_ascii_digit() && out.ends_with(char::is_alphabetic) {
            out.push(' ');
        }
        if c != ' ' || !out.ends_with(' ') {
            out.push(c);
        }
    }
    out
}

/// The words and the numbers of `text`.
fn parts(text: &str) -> Vec<&str> {
    (text.split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|p| !p.is_empty())
        .collect()
}

/// Whether the word `at` says that the date after it is a birth: `born`, `date of birth`, `naissance`, `né le`, `née à`.
/// `née` before a name says nothing of a date, nor does a birth that is [`beside`] one.
fn born(parts: &[&str], at: usize, since: usize, besides: &[&str]) -> bool {
    let next = parts.get(at + 1).copied().unwrap_or_default();
    match parts[at] {
        "born" | "dob" | "ddn" => true,
        "ne" | "nee" => matches!(next, "le" | "a" | "au" | "en" | "e"),
        p => birth(p) && !beside(parts, at, since, besides),
    }
}

/// Whether the word is one of a birth.
fn birth(p: &str) -> bool {
    p.starts_with("naiss") || p.starts_with("birth")
}

/// Whether the birth `at` is only what one of `besides` is of (`nom de naissance`): nothing before it, as far back as the
/// last date printed (`since`), speaks of a day (`date, heure et lieu de naissance`).
fn beside(parts: &[&str], at: usize, since: usize, besides: &[&str]) -> bool {
    let before = &parts[since..at];
    birth(parts[at])
        && matches!(before, [.., what, "de" | "of"] if besides.contains(what))
        && !before.iter().any(|p| DAYS.contains(p))
}

/// The date that stands `at`: `12/11/2026`, `12.11.2026` or `12-11-2026` (the day first), `2026-11-12`, or with the
/// month's name.
fn date(parts: &[&str], at: usize) -> Option<NaiveDate> {
    let [a, b, c] = parts.get(at..at + 3)?.try_into().ok()?;
    let year = |p: &str| p.parse().ok().filter(|_| p.len() == 4);
    let short = |p: &str| {
        let p = p.strip_suffix("er").unwrap_or(p);
        p.parse::<u32>().ok().filter(|_| p.len() <= 2)
    };
    let month = |p: &str| {
        let named = MONTHS.iter().zip(1..).find(|(m, _)| m.contains(&p));
        short(p).or(named.map(|(_, n)| n))
    };
    let (y, m, d) = match (year(c), year(a)) {
        (Some(y), _) => (y, month(b)?, short(a)?),
        (_, Some(y)) => (y, short(b)?, short(c)?),
        _ => return None,
    };
    NaiveDate::from_ymd_opt(y, m, d)
}

/// Whether `text` ends on a birth, among its last `near` parts, whose date has not come: the heads of a table, its cells
/// further on.
fn birth_to_come(text: &str, near: usize) -> bool {
    let parts = parts(text);
    let from = parts.len().saturating_sub(near);
    let (mut at, mut since, mut birth) = (0, 0, false);
    while at < parts.len() {
        birth = birth || (at >= from && born(&parts, at, since, NAMES_AND_PLACES));
        if date(&parts, at).is_some() {
            (birth, at) = (false, at + 2);
            since = at + 1;
        }
        at += 1;
    }
    birth
}

/// The first date of `text` that is no birth date, among those that start in its first `near` parts. None when another
/// date stands beside it, since nothing says which is which (the cells of a table), nor when it is older than the birth, nor when it follows a name of
/// birth and no `le` says that it is the paper's.
fn first(text: &str, near: usize) -> Option<NaiveDate> {
    let parts = parts(text);
    let (mut at, mut since, mut birth, mut birthday) = (0, 0, false, None);
    let mut named = false;
    while at < near {
        birth = birth || born(&parts, at, since, NAMES);
        named = named || beside(&parts, at, since, NAMES);
        let Some(day) = date(&parts, at) else {
            at += 1;
            continue;
        };
        if date(&parts, at + 3).is_some_and(|beside| beside != day) {
            return None;
        }
        if !birth {
            if named && !parts[..at].last().is_some_and(|p| ON.contains(p)) {
                return None;
            }
            return Some(day).filter(|d| birthday.is_none_or(|b| b < *d));
        }
        (birth, birthday, at) = (false, Some(day), at + 3);
        since = at;
    }
    None
}

/// The date `text` gives soon after one of `words` (capitals and accents do not count, and a word may be the start of a
/// longer one): the first after a word that is no birth date ("valid until" may follow). Nothing when it gives none,
/// when it may be a birth date, or when two words give two different ones: a guess would be worse than an empty field.
pub fn date_after(text: &str, words: &[String]) -> Option<NaiveDate> {
    let text = plain(text);
    let mut found = None;
    for word in words {
        let word = plain(word);
        for (at, _) in text.match_indices(word.as_str()) {
            let own = text[..at].chars().next_back();
            if own.is_some_and(char::is_alphanumeric) {
                continue;
            }
            let back = |n: usize| {
                let start = text[..at].char_indices().rev().take(n).last();
                &text[start.map_or(at, |(i, _)| i)..at]
            };
            if birth_to_come(back(HEADS), parts(back(NEAR)).len()) {
                continue;
            }
            // A date that starts near its word is read whole, with the one beside it.
            let after = &text[at + word.len()..];
            let end = |n: usize| after.char_indices().nth(n).map_or(after.len(), |(i, _)| i);
            let near = parts(&after[..end(NEAR)]).len();
            match (first(&after[..end(NEAR + BESIDE)], near), found) {
                (Some(d), Some(f)) if d != f => return None,
                (Some(d), _) => found = Some(d),
                (None, _) => {}
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_read_after_its_word_alone() {
        let words = ["Délivr", "établi le", "issued"].map(String::from);
        let read = |t: &str| date_after(t, &words).map(|d| d.to_string());
        let day = Some("2026-11-12".to_string());
        for t in [
            "Délivré le 12/11/2026",
            "DATE DE DÉLIVRANCE :\n  12.11.2026",
            "De\u{301}livre\u{301} a\u{300} Metz, le 12 novembre 2026",
            "Issued on 12 November 2026",
            "issued: 2026-11-12",
            "Née le 01/02/1990. Délivré le 12-11-2026. Issued 12/11/2026",
            "Délivré le 12/11/2026, valable jusqu'au 12/11/2029",
            "Délivré le12/11/2026",
            "Délivré le 12/11/2026 12/11/2026",
            "Délivré à Mme Ana Field, née Stone, à Metz, le 12/11/2026",
        ] {
            assert_eq!(read(t), day, "NOT READ: {t}");
        }
        for t in [
            "Délivré à Mme Ana Field, née le 01/02/1990, à Metz, le 12/11/2026",
            "Délivré à Ben Field, né à Metz le 1er février 1990, le 12/11/2026",
            "Délivré à Ana (date de naissance : 01/02/1990) le 12/11/2026",
            "Issued to Ana Field, born 1 February 1990, on 12/11/2026",
            "Issued to Ana Field, date of birth 1990-02-01, on 12/11/2026",
            "Issued to Ana Field, DOB 01/02/1990, on 12/11/2026",
        ] {
            assert_eq!(read(t), day, "A BIRTH DATE: {t}");
        }
        assert_eq!(
            read("délivré le 1er août 2026").as_deref(),
            Some("2026-08-01")
        );
        for t in [
            "",
            "Née le 01/02/1990",
            "Délivré le 31/02/2026",
            "Délivré le 12/11/26",
            "Délivré à Metz",
            "Délivré à Ana Field, née le 01/02/1990",
            "Établissement : lycée du Parc, rentrée du 01/09/2025",
            "undelivr 12/11/2026",
            "reissued on 12/11/2026",
        ] {
            assert_eq!(read(t), None, "READ: {t}");
        }
        for t in [
            "Délivré à Ana Field née le 01/02/1990\n12/11/2026",
            "Date de naissance | Date de délivrance\n01/02/1990 | 12/11/2026",
            "Date de délivrance | Date de naissance\n12/11/2026 | 01/02/1990",
            "Valable jusqu'au | Date de délivrance\n12/11/2029 | 12/11/2026",
        ] {
            assert_eq!(read(t), None, "TWO DATES SIDE BY SIDE: {t}");
        }
        let apart =
            "Date de naissance | Date de délivrance | Lieu\nAna 01/02/1990 | Metz 12/11/2026";
        assert_eq!(read(apart), None, "A BIRTH ANNOUNCED BEFORE THE WORD");
        for t in [
            "Nom de naissance : Stone\nDélivré le 12/11/2026",
            "Date de naissance : 01/02/1990\nLieu de naissance : Metz\nDélivré le 12/11/2026",
            "Place of birth: Metz\nIssued on 12/11/2026",
            "Délivré à Ana Field, nom de naissance Stone, le 12/11/2026",
        ] {
            assert_eq!(read(t), day, "A NAME OR A PLACE OF BIRTH: {t}");
        }
        for t in [
            "Délivré à Ana Field\nDate et nom de naissance : 01/02/1990 Stone",
            "Délivré à Ana Field\nDate et lieu de naissance : 01/02/1990 à Metz",
            "Délivré à Ana Field\nLieu de naissance : Metz, 01/02/1990",
            "Délivré à Ana Field\nNom : Stone, naissance : 01/02/1990",
            "Lieu et date de naissance | Délivré le\nMetz 01/02/1990",
            "Date et lieu de naissance | Délivré le\n01/02/1990 Metz",
            "Date, heure et lieu de naissance | Délivré le\n01/02/1990 10h Metz",
            "Jour et lieu de naissance | Délivré le\n01/02/1990 Metz",
            "Day and place of birth | Issued on\n01/02/1990 Metz",
            "Date (jj/mm/aaaa) et lieu de naissance | Délivré le\n01/02/1990 Metz",
            "Délivré à Ana Field\nDate, heure et nom de naissance : 01/02/1990 Stone",
        ] {
            assert_eq!(
                read(t),
                None,
                "THE BIRTH DATE BESIDE A NAME OR A PLACE: {t}"
            );
        }
        let named = "Délivré à Ana Field\nNom de naissance : Stone, 01/02/1990";
        assert_eq!(read(named), None, "A DATE AFTER A NAME OF BIRTH");
        let wide = format!(
            "Date, {}et lieu de naissance | Délivré le\n01/02/1990 Metz",
            "heure ".repeat(NEAR / 6)
        );
        assert_eq!(read(&wide), None, "A HEAD LONGER THAN THE LOOK BACK");
        let turned = "Date de délivrance | Date de naissance\nAna 12/11/2026 | Metz 01/02/1990";
        assert_eq!(read(turned), None, "OLDER THAN THE BIRTH");
        let cut = format!("Délivré {}2026-11-12", "x ".repeat(NEAR / 2 - 5));
        assert_eq!(read(&cut), day, "A DATE CUT SHORT");
        let two = "Délivré le 12/11/2026. Délivré le 13/11/2026";
        assert_eq!(read(two), None, "ONE OF TWO DATES");
        let far = format!("Délivré {} 12/11/2026", "x ".repeat(NEAR));
        assert_eq!(read(&far), None, "A DATE FAR FROM ITS WORD");
    }
}
