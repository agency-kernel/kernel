//! An agency's own colours (`brand.palette`, docs/ui-config.md): refused when they name what the core has not, are no
//! plain colour, or leave a text too faint over the pack's look (`manifest::theme`).
use kernel_api::Reason;
use manifest::theme::{Palette, Theme, ThemeRefusal};

use crate::{Kernel, KernelError};

/// A name as sent, cut at the longest one there is: the answer never repeats a whole document.
fn named(s: String) -> String {
    let all = Palette::tokens(&Theme::default());
    let longest = all.into_iter().map(str::len).max().unwrap_or_default();
    s.chars().take(longest).collect()
}

/// Why `v` may not be an agency's colours over `pack`'s look; none when it may.
pub(crate) fn palette_refusal(pack: &Theme, v: &serde_json::Value) -> Option<Reason> {
    match Palette::of(v) {
        Some(own) => own.check(pack).err().map(refusal),
        None => Some(Reason::new("config.bad_value")),
    }
}

/// A refusal as a reason code with its parameters.
fn refusal(r: ThemeRefusal) -> Reason {
    match r {
        ThemeRefusal::UnknownToken(t) => {
            Reason::new("theme.colour_unknown").with("colour", named(t))
        }
        ThemeRefusal::UnknownScheme(s) => {
            Reason::new("theme.scheme_unknown").with("scheme", named(s))
        }
        ThemeRefusal::NotAColour(t) => Reason::new("theme.not_a_colour").with("colour", named(t)),
        ThemeRefusal::Contrast {
            scheme,
            text,
            ground,
            ratio,
        } => Reason::new("theme.contrast_low")
            .with("scheme", scheme)
            .with("text", text)
            .with("ground", ground)
            // Cut, not rounded: 4.499 never reads as the 4.5 it misses.
            .with("ratio", format!("{:.2}", (ratio * 100.0).floor() / 100.0)),
    }
}

impl Kernel {
    pub(crate) fn check_palette(&self, v: &serde_json::Value) -> Result<(), KernelError> {
        let Some(pack) = self.config.as_ref().map(|c| &c.theme) else {
            return Err(KernelError::Config("no manifest: no look".into()));
        };
        match palette_refusal(pack, v) {
            Some(r) => Err(KernelError::Invalid(r)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_never_shows_the_least_contrast_nor_a_whole_document() {
        let low = |ratio| {
            let [scheme, text, ground] = ["light", "a", "b"].map(String::from);
            refusal(ThemeRefusal::Contrast {
                scheme,
                text,
                ground,
                ratio,
            })
            .params["ratio"]
                .clone()
        };
        assert_eq!(low(4.499), "4.49", "ROUNDED UP to what it misses");
        let long = refusal(ThemeRefusal::UnknownToken("x".repeat(9000)));
        let shown = long.params["colour"].as_str().map(str::len);
        assert!(shown < Some(80), "REPEATS WHAT WAS SENT: {shown:?}");
    }
}
