//! The look a pack chooses (`look:` in `ui/theme.yaml`, ds-foundations): what the UI compiler's `look.ts` computes, for
//! the server, which draws an agency's colours over it and asks whether they stay readable there. Both run the `looks`
//! of `tests/theme.cases.json`. A pack that names no look, or one the core does not have, keeps its own values.
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::model::Json;
use crate::theme::{SizeValues, Theme, Values, alias, channels, contrast};

/// What a pack gives a look of the core's: its colour, a second one, its font.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
pub struct LookBrand {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
}

/// One look of `looks` in the token resolver.
#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Look {
    brand: LookBrand,
    set: Values,
    #[serde(default)]
    schemes: BTreeMap<String, Values>,
    #[serde(default)]
    sizes: BTreeMap<String, SizeValues>,
}

/// `$tone`: a share of the agency's colour in another colour, moved towards that one until it is readable on `on`.
#[derive(Debug, Deserialize)]
struct Tone {
    of: Of,
    part: u32,
    with: String,
    #[serde(default)]
    on: Vec<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Of {
    Color,
    Second,
}

fn tone(v: &Json) -> Option<Tone> {
    serde_json::from_value(v.get("$tone")?.clone()).ok()
}

type Rgb = [u8; 3];
type Lab = [f64; 3];

fn lab(c: Rgb) -> Lab {
    let [r, g, b] = c.map(|c| {
        let s = f64::from(c) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    let [l, m, s] = [
        0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b,
        0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b,
        0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b,
    ]
    .map(f64::cbrt);
    [
        0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
    ]
}

fn rgb([l, a, b]: Lab) -> Rgb {
    let [l, m, s] = [
        l + 0.3963377774 * a + 0.2158037573 * b,
        l - 0.1055613458 * a - 0.0638541728 * b,
        l - 0.0894841775 * a - 1.291485548 * b,
    ]
    .map(|x| x.powi(3));
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ]
    .map(|c| {
        let c = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (255.0 * c.clamp(0.0, 1.0)).round() as u8
    })
}

/// `part` percent of `a` in `b`, as CSS `color-mix(in oklab, a part%, b)`.
fn mix(a: Rgb, part: u32, b: Rgb) -> Rgb {
    let (x, y, p) = (lab(a), lab(b), f64::from(part));
    rgb([0, 1, 2].map(|i| (x[i] * p + y[i] * (100.0 - p)) / 100.0))
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The brand's two colours.
struct Brand {
    color: Rgb,
    second: Rgb,
}

impl Brand {
    /// The colour of `t` among `all` the values of its scheme.
    fn drawn(&self, t: &Tone, all: &Values, min: f64) -> String {
        let own = match t.of {
            Of::Color => self.color,
            Of::Second => self.second,
        };
        let Some(with) = channels(&t.with) else {
            return t.with.clone();
        };
        let ground = |g: &String| -> Option<Rgb> {
            if let Some(c) = channels(g) {
                return Some(c);
            }
            let v = all.get(g)?;
            match tone(v) {
                Some(t) => channels(&self.drawn(&t, all, min)),
                None => channels(v.as_str()?),
            }
        };
        let grounds: Vec<Option<Rgb>> = t.on.iter().map(ground).collect();
        let readable = |c: Rgb| {
            let on = |g: &Option<Rgb>| g.is_some_and(|g| contrast(c, g) >= min);
            grounds.iter().all(on)
        };
        let shares = (1..=t.part).rev().step_by(2);
        let first = shares.map(|p| mix(own, p, with)).find(|c| readable(*c));
        first.map_or_else(|| t.with.clone(), hex)
    }

    fn all_drawn(&self, values: &Values, all: &Values, min: f64) -> Values {
        let one = |(k, v): (&String, &Json)| {
            let v = tone(v).map_or_else(|| v.clone(), |t| self.drawn(&t, all, min).into());
            (k.clone(), v)
        };
        values.iter().map(one).collect()
    }
}

/// Where the classic look takes its two brand colours from (`CLASSIC_BRAND` of `look.ts`): the system token, and the
/// palette's it stands for.
const CLASSIC_COLOR: [&str; 2] = ["color.brand.primary", "ref.color.primary.600"];
const CLASSIC_SECOND: [&str; 2] = ["color.brand.secondary", "ref.color.secondary.700"];

/// The colour `pack`'s own values draw in light for a token of the classic look, as `classicBrand` of `look.ts`: set on
/// the token or on the palette, by another token's name too. None when the pack sets none of them.
fn classic(pack: &Theme, [token, palette]: [&str; 2]) -> Option<Rgb> {
    let light = pack.schemes.get("light");
    let own = |k: &str| {
        let v = light.and_then(|l| l.get(k)).or_else(|| pack.set.get(k));
        v.filter(|v| !v.is_null())
    };
    let mut v = own(token).or_else(|| own(palette))?;
    for _ in 0..64 {
        match alias(v) {
            Some(name) => v = own(name)?,
            None => break,
        }
    }
    let hex = v.get("hex").unwrap_or(v).as_str()?;
    match hex.strip_prefix('#').map(|h| h.chars().collect::<Vec<_>>()) {
        Some(h) if h.len() == 3 => {
            let twice: String = h.iter().flat_map(|c| [*c, *c]).collect();
            channels(&format!("#{twice}"))
        }
        _ => channels(hex),
    }
}

impl Look {
    /// The tokens this look mixes from the agency's colour.
    pub(crate) fn mixed(&self) -> BTreeSet<&str> {
        let all = std::iter::once(&self.set).chain(self.schemes.values());
        let tones = all.flatten().filter(|(_, v)| tone(v).is_some());
        tones.map(|(k, _)| k.as_str()).collect()
    }

    /// This look with the brand of `pack`: the colour it names, else those of its own values, else the look's. Its
    /// colours only: the brand's font stays with the build.
    fn over(&self, pack: &Theme, min: f64) -> Theme {
        let given = &pack.brand;
        let solid = |v: Option<&str>| channels(v?);
        let second = given.second.as_deref();
        let (color, second) = match given.color.as_deref() {
            // A colour that is named stands alone; one that is not leaves both to the pack's values.
            Some(c) if !c.is_empty() => (solid(Some(c)), solid(second)),
            c => (
                c.map_or_else(|| classic(pack, CLASSIC_COLOR), |_| None),
                second.map_or_else(|| classic(pack, CLASSIC_SECOND), |s| solid(Some(s))),
            ),
        };
        let color = color.or_else(|| solid(self.brand.color.as_deref()));
        let color = color.unwrap_or_default();
        let brand = Brand {
            color,
            second: second.unwrap_or(color),
        };
        let scheme = |(s, own): (&String, &Values)| {
            let mut all = self.set.clone();
            all.extend(own.clone());
            (s.clone(), brand.all_drawn(own, &all, min))
        };
        Theme {
            set: brand.all_drawn(&self.set, &self.set, min),
            schemes: self.schemes.iter().map(scheme).collect(),
            sizes: self.sizes.clone(),
            ..Theme::default()
        }
    }
}

/// The values `pack` is drawn with: its look's, else its own.
pub(crate) fn drawn_from<'a>(
    pack: &'a Theme,
    looks: &BTreeMap<String, Look>,
    min: f64,
) -> Cow<'a, Theme> {
    match pack.look.as_ref().and_then(|l| looks.get(l)) {
        Some(look) => Cow::Owned(look.over(pack, min)),
        None => Cow::Borrowed(pack),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What today's look does not use yet: a tone on a ground its scheme changes, and values for one size.
    #[test]
    fn a_scheme_is_mixed_on_its_own_grounds_and_a_size_keeps_its_values() {
        let tone = |on: &str| serde_json::json!({ "$tone": { "of": "color", "part": 100, "with": "#ffffff", "on": [on] } });
        let look = serde_json::json!({
            "brand": { "color": "#1f55c9" },
            "set": { "ground": "#ffffff", "text": tone("ground") },
            "schemes": { "dark": { "ground": "#000000", "text": tone("ground") } },
            "sizes": { "large": { "set": { "ground": "#eeeeee" } } },
        });
        let look: Look = serde_json::from_value(look).expect("look");
        let pack = |v| serde_json::from_value::<Theme>(v).expect("pack");
        let named = pack(serde_json::json!({ "look": "l", "brand": { "color": "#0a1a4a" } }));
        let drawn = look.over(&named, 4.5);
        assert_eq!(drawn.set["text"], "#0a1a4a");
        let dark = channels(drawn.schemes["dark"]["text"].as_str().expect("text")).expect("colour");
        assert!(
            contrast(dark, [0, 0, 0]) >= 4.5,
            "MIXED ON ANOTHER SCHEME'S GROUND"
        );
        assert_eq!(drawn.sizes, look.sizes, "NO VALUES for a size");
    }
}
