//! Plugin (a): pure matching score function. No imports: the component cannot call anything.
wit_bindgen::generate!({ world: "scorer", path: "../../wit" });

mod formula;
use exports::agency::plugin::matching::{Beneficiary, Candidate, Guest};

#[cfg(not(feature = "v2"))]
const W: formula::Weights = formula::V1;
#[cfg(feature = "v2")]
const W: formula::Weights = formula::V2;

struct Plugin;

impl Guest for Plugin {
    fn score(b: Beneficiary, candidates: Vec<Candidate>) -> Vec<f32> {
        candidates
            .iter()
            .map(|c| {
                formula::score(
                    W, b.level, b.subjects, b.preferred_gender, b.lat, b.lon,
                    c.level, c.subjects, c.gender, c.lat, c.lon, c.load, c.rating,
                )
            })
            .collect()
    }
}

export!(Plugin);
