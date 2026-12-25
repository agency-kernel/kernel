//! The simulator: invented places, no network. What a form shows against it is what it shows against a real service.
use kernel_api::{Lookup, LookupKind, LookupQuery, PortResult, Suggestion};

/// Street, postcode, town: all invented.
const PLACES: [(&str, &str, &str); 8] = [
    ("1 Quay Street", "00100", "Rivertown"),
    ("2 Quay Street", "00100", "Rivertown"),
    ("14 Mill Lane", "00110", "Rivertown"),
    ("3 Station Road", "00200", "Hillford"),
    ("27 Station Road", "00200", "Hillford"),
    ("5 Orchard Lane", "00210", "Hillford Green"),
    ("8 Harbour Walk", "00300", "Port Ember"),
    ("61 Lighthouse Avenue", "00310", "Port Ember"),
];

pub struct SimulatedLookup;

impl Lookup for SimulatedLookup {
    async fn suggest(&self, q: &LookupQuery) -> PortResult<Vec<Suggestion>> {
        let words: Vec<String> = q.text.split_whitespace().map(str::to_lowercase).collect();
        let mut out: Vec<Suggestion> = vec![];
        for (street, postcode, town) in PLACES {
            let s = match q.kind {
                LookupKind::Address => {
                    let label = format!("{street}, {postcode} {town}");
                    let low = label.to_lowercase();
                    if !words.iter().all(|w| low.contains(w)) {
                        continue;
                    }
                    Suggestion {
                        label,
                        street: Some(street.into()),
                        postcode: Some(postcode.into()),
                        town: Some(town.into()),
                    }
                }
                LookupKind::Town => {
                    if words.is_empty() || !postcode.starts_with(&words.concat()) {
                        continue;
                    }
                    Suggestion {
                        label: format!("{postcode} {town}"),
                        street: None,
                        postcode: Some(postcode.into()),
                        town: Some(town.into()),
                    }
                }
            };
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out.truncate(q.limit);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn labels(kind: LookupKind, text: &str, limit: usize) -> Vec<String> {
        let q = LookupQuery {
            kind,
            text: text.into(),
            limit,
            timeout: Duration::from_secs(1),
            max_bytes: 0,
        };
        let found = SimulatedLookup.suggest(&q).await.unwrap();
        found.into_iter().map(|s| s.label).collect()
    }

    #[tokio::test]
    async fn addresses_by_words_and_towns_by_postcode() {
        let a = LookupKind::Address;
        assert_eq!(
            labels(a, "station hill", 5).await,
            [
                "3 Station Road, 00200 Hillford",
                "27 Station Road, 00200 Hillford"
            ]
        );
        assert_eq!(
            labels(a, "quay", 1).await.len(),
            1,
            "at most the page asked for"
        );
        assert_eq!(
            labels(LookupKind::Town, "00100", 5).await,
            ["00100 Rivertown"]
        );
        assert!(labels(LookupKind::Town, "Rivertown", 5).await.is_empty());
    }
}
