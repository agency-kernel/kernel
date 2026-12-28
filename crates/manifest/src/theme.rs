//! An agency's own colours (ADR 012 point 5): what it may change in the pack's look, and whether every text stays
//! readable with it. The rules are the UI compiler's (`spikes/s4-ui/compiler/src/tokens.ts`, `validateTheme`), asked
//! here because a value set over the API never passes the compiler; both run `tests/theme.cases.json`. The core token
//! files are the UI's, copied by `tools/regen.sh` (`theme-tokens`).
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::model::Json;

type Values = BTreeMap<String, Json>;

/// Values for core token names: for every scheme, then for one. A pack also has values per size class.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
pub struct Theme {
    #[serde(default)]
    pub set: Values,
    #[serde(default)]
    pub schemes: BTreeMap<String, Values>,
    #[serde(default)]
    pub sizes: BTreeMap<String, SizeValues>,
}

/// One size class's values, with its own per scheme.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
pub struct SizeValues {
    #[serde(default)]
    pub schemes: BTreeMap<String, Values>,
    #[serde(flatten)]
    pub set: Values,
}

/// What an agency may set: colours of the palette, for every scheme and per scheme. Nothing else is a member.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    #[serde(default)]
    pub set: BTreeMap<String, String>,
    #[serde(default)]
    pub schemes: BTreeMap<String, BTreeMap<String, String>>,
}

/// Why an agency's colours are refused.
#[derive(Debug, Clone, PartialEq)]
pub enum ThemeRefusal {
    /// Not a colour of the palette.
    UnknownToken(String),
    UnknownScheme(String),
    /// Not `#rrggbb`: the value reaches a stylesheet, so nothing else may.
    NotAColour(String),
    /// A text too faint on its ground.
    Contrast {
        scheme: String,
        text: String,
        ground: String,
        ratio: f64,
    },
}

struct Token {
    value: Json,
    contrast: Vec<String>,
}

struct Core {
    tokens: BTreeMap<String, Token>,
    schemes: BTreeMap<String, Values>,
    min_contrast: f64,
}

/// The surfaces a pill, badge or tile's toned text sits on.
const TONE_GROUNDS: [&str; 3] = [
    "color.surface.base",
    "color.surface.raised",
    "pill.background",
];
/// The tones' colours besides the categories.
const TONES: [&str; 6] = [
    "color.status.success",
    "color.status.warning",
    "color.status.danger",
    "color.status.info",
    "color.text.muted",
    "color.brand.text",
];
/// What a part without a fill shows through to.
const CLEAR_GROUNDS: [&str; 3] = [
    "color.surface.base",
    "color.surface.raised",
    "panel.background",
];
const PALETTE: &str = "ref.color.";

static CORE: LazyLock<Core> = LazyLock::new(|| {
    core(
        include_str!("../generated/tokens.core.tokens.json"),
        include_str!("../generated/tokens.resolver.json"),
    )
    .expect("the core token files")
});

fn core(tokens: &str, resolver: &str) -> Option<Core> {
    let tree: Json = serde_json::from_str(tokens).ok()?;
    let r: Json = serde_json::from_str(resolver).ok()?;
    let mut out = BTreeMap::new();
    flatten(&tree, "", &mut out);
    Some(Core {
        tokens: out,
        schemes: serde_json::from_value(r["modifiers"]["scheme"].clone()).ok()?,
        min_contrast: r["constraints"]["min_contrast"]["text"].as_f64()?,
    })
}

fn flatten(tree: &Json, prefix: &str, out: &mut BTreeMap<String, Token>) {
    for (k, v) in tree.as_object().into_iter().flatten() {
        if k.starts_with('$') || !v.is_object() {
            continue;
        }
        let name = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        let Some(value) = v.get("$value") else {
            flatten(v, &name, out);
            continue;
        };
        let on = v["$extensions"]["org.s4.contrast"].as_array();
        let on = on.into_iter().flatten().filter_map(|x| x.as_str());
        let token = Token {
            value: value.clone(),
            contrast: on.map(String::from).collect(),
        };
        out.insert(name, token);
    }
}

fn alias(v: &Json) -> Option<&str> {
    v.as_str()?.strip_prefix('{')?.strip_suffix('}')
}

/// `#rrggbb` as its three channels.
fn channels(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?.to_be_bytes();
    Some([n[1], n[2], n[3]])
}

/// How a resolved colour is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ink {
    Solid([u8; 3]),
    Clear,
    /// Half see-through, or no colour: nothing can be said of a text on it.
    Unknown,
}

/// `rgb(...)` or `rgba(...)` with an alpha of 0, as the compiler reads it.
fn clear_function(t: &str) -> bool {
    let inside = t
        .strip_prefix("rgb")
        .map(|t| t.strip_prefix('a').unwrap_or(t));
    let inside = inside.and_then(|t| t.strip_prefix('(')?.strip_suffix(')'));
    let last = inside.and_then(|t| t.rsplit_once([',', '/']));
    last.is_some_and(|(_, a)| {
        let zeros = a.trim().strip_prefix('0');
        zeros.is_some_and(|z| {
            z.is_empty()
                || z.strip_prefix('.')
                    .is_some_and(|z| !z.is_empty() && z.bytes().all(|b| b == b'0'))
        })
    })
}

fn ink(v: Option<&Json>) -> Ink {
    let Some(v) = v else { return Ink::Unknown };
    let alpha = v.get("alpha").filter(|a| !a.is_null());
    let alpha = alpha.map_or(Some(1.0), Json::as_f64);
    let text = v.as_str().or_else(|| v.get("hex")?.as_str());
    let text = text.map(str::trim);
    match (text, alpha) {
        (Some(t), _) if t == "transparent" || clear_function(t) => Ink::Clear,
        (Some(_), Some(a)) if a <= 0.0 => Ink::Clear,
        (Some(t), Some(a)) if a >= 1.0 => {
            let hex = format!("#{}", t.strip_prefix('#').unwrap_or(t));
            channels(&hex).map_or(Ink::Unknown, Ink::Solid)
        }
        _ => Ink::Unknown,
    }
}

/// WCAG relative luminance.
fn luminance(c: [u8; 3]) -> f64 {
    let [r, g, b] = c.map(|c| {
        let s = f64::from(c) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Every text and the grounds it must stay readable on: what the core tokens declare, and each tone on every surface a
/// pill sits on.
fn pairs() -> BTreeSet<(String, String)> {
    let declared = CORE.tokens.iter();
    let mut out: BTreeSet<(String, String)> = declared
        .flat_map(|(t, d)| d.contrast.iter().map(move |g| (t.clone(), g.clone())))
        .collect();
    let categories = (1..=8).map(|n| format!("color.category.{n}"));
    for t in TONES.iter().map(|t| t.to_string()).chain(categories) {
        out.extend(TONE_GROUNDS.map(|g| (t.clone(), g.to_string())));
    }
    out
}

fn write<'a>(raw: &mut BTreeMap<&'a str, Json>, values: impl Iterator<Item = (&'a String, Json)>) {
    for (k, v) in values {
        if let Some(x) = raw.get_mut(k.as_str()) {
            *x = v;
        }
    }
}

/// The colour each token is drawn with: the core, the pack, the core's mapping for the scheme, the pack's own for it,
/// its size class, then the agency's, aliases followed.
fn drawn<'a>(
    pack: &'a Theme,
    own: &'a Palette,
    scheme: &str,
    size: Option<&str>,
) -> BTreeMap<&'a str, Ink> {
    let mut raw: BTreeMap<&str, Json> = BTreeMap::new();
    raw.extend(
        CORE.tokens
            .iter()
            .map(|(k, t)| (k.as_str(), t.value.clone())),
    );
    let json = |v: Option<&'a Values>| v.into_iter().flatten().map(|(k, v)| (k, v.clone()));
    let text = |v: &'a BTreeMap<String, String>| v.iter().map(|(k, v)| (k, Json::from(v.clone())));
    write(&mut raw, json(Some(&pack.set)));
    write(&mut raw, json(CORE.schemes.get(scheme)));
    write(&mut raw, json(pack.schemes.get(scheme)));
    if let Some(z) = size.and_then(|z| pack.sizes.get(z)) {
        write(&mut raw, json(Some(&z.set)));
        write(&mut raw, json(z.schemes.get(scheme)));
    }
    write(&mut raw, text(&own.set));
    if let Some(v) = own.schemes.get(scheme) {
        write(&mut raw, text(v));
    }
    let end = |k: &str| {
        let mut v = raw.get(k)?;
        // Longer than any chain without a cycle.
        for _ in 0..raw.len() {
            match alias(v) {
                Some(next) => v = raw.get(next)?,
                None => return Some(v),
            }
        }
        None
    };
    raw.keys().map(|k| (*k, ink(end(k)))).collect()
}

impl Palette {
    /// `v` as an agency's colours; none for any other shape.
    pub fn of(v: &Json) -> Option<Self> {
        // A list would fill the members in order.
        v.as_object()?;
        serde_json::from_value(v.clone()).ok()
    }

    /// The colours an agency may change: the palette's own, not the see-through ones.
    pub fn tokens() -> impl Iterator<Item = &'static str> {
        let palette = CORE.tokens.iter().filter(|(k, _)| k.starts_with(PALETTE));
        let solid = palette.filter(|(_, t)| matches!(ink(Some(&t.value)), Ink::Solid(_)));
        solid.map(|(k, _)| k.as_str())
    }

    /// Whether these colours may be set over `pack`'s look: known names and schemes, plain colours, and every text
    /// readable in every scheme and size class. The first refusal, names before colours before contrast.
    pub fn check(&self, pack: &Theme) -> Result<(), ThemeRefusal> {
        let known: BTreeSet<&str> = Self::tokens().collect();
        let layers = || {
            std::iter::once(&self.set)
                .chain(self.schemes.values())
                .flatten()
        };
        if let Some(s) = self.schemes.keys().find(|s| !CORE.schemes.contains_key(*s)) {
            return Err(ThemeRefusal::UnknownScheme(s.clone()));
        }
        if let Some((k, _)) = layers().find(|(k, _)| !known.contains(k.as_str())) {
            return Err(ThemeRefusal::UnknownToken(k.clone()));
        }
        if let Some((k, _)) = layers().find(|(_, v)| channels(v).is_none()) {
            return Err(ThemeRefusal::NotAColour(k.clone()));
        }
        let pairs = pairs();
        let sizes = pack.sizes.keys().map(|z| Some(z.as_str()));
        for size in std::iter::once(None).chain(sizes) {
            for scheme in CORE.schemes.keys() {
                self.readable(pack, scheme, size, &pairs)?;
            }
        }
        Ok(())
    }

    fn readable(
        &self,
        pack: &Theme,
        scheme: &str,
        size: Option<&str>,
        pairs: &BTreeSet<(String, String)>,
    ) -> Result<(), ThemeRefusal> {
        let drawn = drawn(pack, self, scheme, size);
        let of = |t: &str| drawn.get(t).copied().unwrap_or(Ink::Unknown);
        // A clear ground is checked on each surface it can show, but for one that is clear itself.
        let mut under: Vec<&str> = CLEAR_GROUNDS.to_vec();
        under.retain(|g| of(g) != Ink::Clear);
        if under.is_empty() {
            under = CLEAR_GROUNDS.to_vec();
        }
        for (text, ground) in pairs {
            let grounds = match of(ground) {
                Ink::Clear => under.clone(),
                _ => vec![ground.as_str()],
            };
            for g in grounds {
                let ratio = match (of(text), of(g)) {
                    (Ink::Solid(t), Ink::Solid(g)) => contrast(t, g),
                    _ => 0.0,
                };
                if ratio < CORE.min_contrast {
                    return Err(ThemeRefusal::Contrast {
                        scheme: scheme.to_string(),
                        text: text.clone(),
                        ground: g.to_string(),
                        ratio,
                    });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Cases {
        pairs: Vec<(String, String)>,
        cases: Vec<Case>,
    }

    #[derive(Deserialize)]
    struct Case {
        name: String,
        pack: Theme,
        own: Palette,
        /// The schemes the UI compiler refuses for low contrast; none: accepted.
        low: Vec<String>,
    }

    fn cases() -> Cases {
        serde_json::from_str(include_str!("../tests/theme.cases.json")).expect("cases")
    }

    #[test]
    fn the_server_and_the_ui_compiler_agree_on_what_is_readable() {
        let c = cases();
        assert_eq!(
            pairs(),
            c.pairs.into_iter().collect(),
            "OTHER PAIRS than the compiler"
        );
        assert_eq!(
            c.cases.len(),
            33,
            "a case left the file, or a new one is not counted"
        );
        for case in c.cases {
            let pairs = pairs();
            let low: Vec<String> = CORE
                .schemes
                .keys()
                .filter(|s| {
                    let sizes = case.pack.sizes.keys().map(|z| Some(z.as_str()));
                    std::iter::once(None)
                        .chain(sizes)
                        .any(|z| case.own.readable(&case.pack, s, z, &pairs).is_err())
                })
                .cloned()
                .collect();
            assert_eq!(low, case.low, "NOT THE COMPILER'S ANSWER: {}", case.name);
            assert_eq!(
                case.own.check(&case.pack).is_ok(),
                low.is_empty(),
                "{}",
                case.name
            );
        }
    }

    #[test]
    fn only_plain_colours_of_the_palette_are_taken() {
        let pack = &crate::tutoring().theme;
        // For every scheme, and for one: the same answer.
        let own = |k: &str, v: &str| {
            let [all, dark] = [
                serde_json::json!({ "set": { k: v } }),
                serde_json::json!({ "schemes": { "dark": { k: v } } }),
            ]
            .map(|p| Palette::of(&p).expect("shape").check(pack));
            assert_eq!(all, dark, "ONE SCHEME TAKES what all refuse: {k} {v}");
            all
        };
        // No text is drawn on or with it, so only this check stands between its value and a stylesheet.
        const P: &str = "ref.color.accent.600";
        assert_eq!(own(P, "#9c3a1a"), Ok(()));
        for v in [
            "red",
            "#fff",
            "9c3a1a",
            "#9c3a1a; } body { display: none",
            "{ref.color.red.700}",
            "url(https://example.test/x)",
            "#9c3a1\u{0661}",
            "",
            "#+c3a1a",
        ] {
            assert_eq!(
                own(P, v),
                Err(ThemeRefusal::NotAColour(P.into())),
                "TAKEN AS A COLOUR: {v}"
            );
        }
        for k in [
            "color.brand.primary",
            "ref.color.nope",
            "ref.color.transparent",
            "font.family.body",
            "x",
        ] {
            assert_eq!(
                own(k, "#9c3a1a"),
                Err(ThemeRefusal::UnknownToken(k.into())),
                "TAKEN AS A NAME: {k}"
            );
        }
        let scheme = serde_json::json!({ "schemes": { "sepia": {} } });
        let scheme = Palette::of(&scheme).expect("shape");
        assert_eq!(
            scheme.check(pack),
            Err(ThemeRefusal::UnknownScheme("sepia".into()))
        );
        for shape in [
            serde_json::json!({ "sizes": {} }),
            serde_json::json!({ "set": { P: 3 } }),
            serde_json::json!([]),
        ] {
            assert!(Palette::of(&shape).is_none(), "{shape}");
        }
    }
}
