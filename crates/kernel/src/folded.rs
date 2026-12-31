//! Text compared as a person types it: without its accents, its ligatures or its curly apostrophe. A search and a filter
//! by words look for a pattern that holds every way to write each letter, so "helene" finds Hélène and "coeur" finds
//! Cœur, and the other way round. The stored text is read as it is: folding it instead cost 1.8 s over 40,000 names,
//! where this costs what a plain search does (0.06 s). The pattern is a bound value, not a database extension or
//! function: nothing to install or to grant. Case is the operator's work.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::ops::RangeInclusive;
use std::sync::LazyLock;

use unicode_normalization::UnicodeNormalization;

/// The accented letters and the ligatures of the Latin script. What each is read as comes from its Unicode decomposition.
const LATIN: [RangeInclusive<char>; 3] = [
    '\u{c0}'..='\u{24f}',
    '\u{1e00}'..='\u{1eff}',
    '\u{fb00}'..='\u{fb06}',
];
/// The letters Unicode does not take apart, and the signs with a plain twin.
const READ_AS: &[(char, &str)] = &[
    ('đ', "d"),
    ('ħ', "h"),
    ('ı', "i"),
    ('ł', "l"),
    ('ø', "o"),
    ('ŧ', "t"),
    ('æ', "ae"),
    ('œ', "oe"),
    ('ß', "ss"),
    ('\u{2019}', "'"),
    ('\u{2bc}', "'"),
    ('\u{2010}', "-"),
    ('\u{2011}', "-"),
    ('\u{a0}', " "),
    ('\u{202f}', " "),
];
/// The accents written as a character of its own, after its letter (a file name or a paste from some systems); not
/// U+0345, whose upper case is a Greek letter.
const MARKS: [RangeInclusive<char>; 2] = ['\u{300}'..='\u{344}', '\u{346}'..='\u{36f}'];
/// A longer text is compared as it is written: a pattern costs the database time by its length.
const MOST: usize = 100;

fn is_mark(c: char) -> bool {
    MARKS.iter().any(|m| m.contains(&c))
}

/// The plain letters `c` is read as, in lower case; `None`: it is plain, or of another script.
fn read_as(c: char) -> Option<String> {
    let own = |c: char| {
        READ_AS
            .iter()
            .find(|(from, _)| *from == c)
            .map(|(_, to)| *to)
    };
    if let Some(to) = own(c) {
        return Some(to.into());
    }
    if !LATIN.iter().any(|r| r.contains(&c)) {
        return None;
    }
    let mut out = String::new();
    for x in c.to_lowercase().nfkd().filter(|x| !is_mark(*x)) {
        match own(x) {
            Some(to) => out.push_str(to),
            None => out.push(x),
        }
    }
    let plain = !out.is_empty() && out.chars().all(|x| x.is_ascii_lowercase());
    plain.then_some(out)
}

/// The plain letters, and every other character read as them.
static WRITTEN: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
    let mut all = BTreeMap::<String, String>::new();
    let signs = (READ_AS.iter().map(|(c, _)| *c)).filter(|c| !LATIN.iter().any(|r| r.contains(c)));
    for c in LATIN.iter().cloned().flatten().chain(signs) {
        if let Some(to) = read_as(c) {
            all.entry(to).or_default().push(c);
        }
    }
    all
});

/// The characters read as `letters`; and, where the words asked for begin (`first`) or end (`last`) with them, those
/// read as more than them: "co" finds Cœur.
fn written(letters: &[char], first: bool, last: bool) -> String {
    let asked: String = letters.iter().map(char::to_ascii_lowercase).collect();
    let holds = |all: &str| match (first, last) {
        (true, true) => all.contains(&asked),
        (true, false) => all.ends_with(&asked),
        (false, true) => all.starts_with(&asked),
        (false, false) => all == asked,
    };
    let mut out = String::new();
    for (_, w) in WRITTEN.iter().filter(|(all, _)| holds(all)) {
        out.push_str(w);
    }
    out
}

/// `chars` between brackets, those that follow each other as a range.
fn class(chars: &str) -> String {
    let mut all: Vec<char> = chars.chars().collect();
    all.sort_unstable();
    let mut runs: Vec<(char, char)> = vec![];
    for c in all {
        match runs.last_mut() {
            Some((_, to)) if (*to..=c).eq([*to, c]) => *to = c,
            _ => runs.push((c, c)),
        }
    }
    let mut out = String::from("[");
    for (from, to) in runs {
        let _ = match from == to {
            true => write!(out, "{from}"),
            false => write!(out, "{from}-{to}"),
        };
    }
    out + "]"
}

/// `text` in plain letters; as it is written where nothing would be left of it (an accent alone).
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.nfc().filter(|c| !is_mark(*c)) {
        match read_as(c) {
            Some(to) => out.push_str(&to),
            None => out.push(c),
        }
    }
    match out.trim().is_empty() {
        true => text.into(),
        false => out,
    }
}

/// How many letters `text` asks for: an accent of its own is none.
pub(crate) fn letters(text: &str) -> usize {
    text.trim().nfc().filter(|c| !is_mark(*c)).count()
}

/// The pattern of [`like`] for a text that holds `text` (or, `from_start`, begins with it). Every character of `text`
/// stands for itself: none is read as an operator.
pub(crate) fn pattern(text: &str, from_start: bool) -> String {
    let mut out = String::from(if from_start { "^" } else { "" });
    let literal = |out: &mut String, c: char| {
        if c.is_ascii() && !c.is_ascii_alphanumeric() {
            out.push('\\');
        }
        out.push(c);
    };
    if text.chars().count() > MOST {
        text.chars().for_each(|c| literal(&mut out, c));
        return out;
    }
    let letters: Vec<char> = plain(text).chars().collect();
    let marks: String = (MARKS.iter())
        .map(|m| format!("{}-{}", m.start(), m.end()))
        .collect();
    // The ways to write `part`, which starts at `at`, as one character.
    let joined = |part: &[char], at: usize| {
        let last = at + part.len() == letters.len();
        written(part, at == 0 && !from_start, last)
    };
    let one = |c: char, at: usize| {
        let others = joined(&[c], at);
        let mut out = String::new();
        if others.is_empty() {
            literal(&mut out, c);
        } else {
            out.push_str("(?:");
            literal(&mut out, c);
            let _ = write!(out, "|{})", class(&others));
        }
        let _ = write!(out, "[{marks}]*");
        out
    };
    let two = |a: char, b: char, at: usize| {
        let apart = one(a, at) + &one(b, at + 1);
        match joined(&[a, b], at) {
            lig if lig.is_empty() => apart,
            lig => format!("(?:{apart}|{}[{marks}]*)", class(&lig)),
        }
    };
    let mut at = 0;
    while let Some(rest) = letters.get(at..).filter(|r| !r.is_empty()) {
        at += match rest {
            // Letters that may be joined in more than one way: "sss" finds "sß" and "ßs", "ffi" finds "ﬃ".
            // Four are two pairs.
            &[a, b, c, ref more @ ..]
                if !joined(&[a, b], at).is_empty()
                    && !joined(&[b, c], at + 1).is_empty()
                    && !(more.first()).is_some_and(|d| !joined(&[c, *d], at + 2).is_empty()) =>
            {
                let _ = write!(out, "(?:{}{}", one(a, at), two(b, c, at + 1));
                let _ = write!(out, "|{}[{marks}]*", class(&joined(&[a, b], at)));
                out.push_str(&one(c, at + 2));
                let all = joined(&[a, b, c], at);
                if !all.is_empty() {
                    let _ = write!(out, "|{}", class(&all));
                }
                out.push(')');
                [a, b, c].len()
            }
            &[a, b, ..] if !joined(&[a, b], at).is_empty() => {
                out.push_str(&two(a, b, at));
                [a, b].len()
            }
            &[a, ..] => {
                out.push_str(&one(a, at));
                [a].len()
            }
            [] => break,
        };
    }
    out
}

/// `expr` holds what the bound `pattern` (of [`pattern`]) asks for, in any case.
pub(crate) fn like(expr: &str, pattern: &str) -> String {
    format!("{expr} ~* {pattern}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_reads_without_its_accents() {
        for (written, read) in [
            ("Hélène", "Helene"),
            ("ÉLOÏSE", "eLOiSE"),
            ("He\u{301}le\u{300}ne", "Helene"),
            ("Sacré-Cœur", "Sacre-Coeur"),
            ("L\u{2019}Haÿ", "L'Hay"),
            ("Ștefan Țepeș", "stefan tepes"),
            ("Nguyễn Thị", "Nguyen Thi"),
            ("Ľubica", "lubica"),
            ("İstanbul", "istanbul"),
            ("ﬁn", "fin"),
            ("Ĳsselmeer", "ijsselmeer"),
            ("Ǿre Ħal", "ore hal"),
            ("100%_\\", "100%_\\"),
            ("日本", "日本"),
            // another script keeps its letters whole, an accent of its own included
            ("Андре\u{438}\u{306}", "Андрей"),
            // nothing would be left
            ("\u{301}", "\u{301}"),
            (" \u{301}\u{323}", " \u{301}\u{323}"),
        ] {
            assert_eq!(plain(written), read, "{written}");
        }
    }

    /// Every Latin letter whose decomposition is a plain letter and accents is read as that letter, in both cases.
    #[test]
    fn every_accented_letter_is_read_as_its_plain_one() {
        let mut seen = 0;
        for c in LATIN.iter().cloned().flatten() {
            let mut apart = c.nfd();
            let (Some(base), true) = (apart.next(), apart.all(is_mark)) else {
                continue;
            };
            if base.is_ascii_alphabetic() {
                let low = base.to_ascii_lowercase().to_string();
                assert_eq!(read_as(c), Some(low.clone()), "{c} NOT READ as {low}");
                assert!(WRITTEN[&low].contains(c), "{c} NOT LOOKED FOR by {low}");
                seen += 1;
            }
        }
        assert!(seen > MOST, "{seen}");
    }

    /// No way to write a letter is listed twice, or could end the brackets it is written in.
    #[test]
    fn each_letter_is_listed_once() {
        let mut from: Vec<char> = WRITTEN.values().flat_map(|w| w.chars()).collect();
        let n = from.len();
        assert!(from.iter().all(|c| !c.is_ascii() && !is_mark(*c)));
        from.sort_unstable();
        from.dedup();
        assert_eq!(from.len(), n);
        assert_eq!(class("éàèëá"), "[à-áè-éë]");
    }

    /// The operators of a pattern are letters to look for, and a long text is no costlier than its length.
    #[test]
    fn a_pattern_holds_its_text_as_letters() {
        for c in (' '..='~').filter(|c| !c.is_ascii_alphanumeric()) {
            let p = pattern(&format!("a{c}b"), false);
            assert!(p.contains(&format!("\\{c}")), "{c} IS AN OPERATOR: {p}");
        }
        // an escape the database knows is a backslash and a letter
        for word in ["\\y", "\\m", "\\d", "\\1"] {
            let p = pattern(word, false);
            assert!(p.starts_with("\\\\"), "{word} IS AN ESCAPE: {p}");
        }
        let most = "é".repeat(MOST);
        assert_ne!(
            pattern(&most, false),
            most,
            "A TEXT OF {MOST} is not widened"
        );
        let long = most + "é";
        assert_eq!(pattern(&long, false), long, "A LONG TEXT is widened");
        assert!(pattern("ann", true).starts_with('^'));
    }

    #[test]
    fn an_accent_alone_is_no_letter() {
        assert_eq!(
            pattern("\u{301}", false),
            "\u{301}[\u{300}-\u{344}\u{346}-\u{36f}]*"
        );
        for (text, n) in [("\u{301}\u{302}", 0), (" e\u{301} ", 1), ("é\u{323}a", 2)] {
            assert_eq!(letters(text), n, "{text}");
        }
    }
}
