//! The closed list of connection kinds (ADR 037 decision 1): `packs/core/connections.yaml`. A tenant has at most one
//! connection per kind; a provider belongs to exactly one kind. kernel-api names no kind: they live here.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{ManifestError, err};

pub const PATH: &str = "packs/core/connections.yaml";
const FORMAT: &str = "connections/1";

/// One kind.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionKind {
    pub id: String,
    /// It sends to people (email, sms, push, calendar): in `testing` it sends only to the test recipients. A kind
    /// with no recipients runs only the connection check until it is `on`.
    pub recipients: bool,
    /// The i18n key of its name.
    pub label: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectionsFile {
    format: String,
    kinds: Vec<ConnectionKind>,
}

/// The kinds of `f`, checked: the format, ids that are lower-case words, no kind twice, an English label each.
pub(crate) fn kinds(
    f: ConnectionsFile,
    labels: &BTreeMap<String, String>,
) -> Result<Vec<ConnectionKind>, ManifestError> {
    let bad = |m: String| err(PATH, m);
    if f.format != FORMAT {
        return Err(bad(format!("format {}", f.format)));
    }
    let mut seen = BTreeSet::new();
    for k in &f.kinds {
        if k.id.is_empty() || !k.id.chars().all(|c| c.is_ascii_lowercase()) {
            return Err(bad(format!("kind {:?}: lower-case letters only", k.id)));
        }
        if !seen.insert(k.id.as_str()) {
            return Err(bad(format!("kind {} declared twice", k.id)));
        }
        if !labels.contains_key(&k.label) {
            return Err(bad(format!(
                "kind {}: label {} has no English text",
                k.id, k.label
            )));
        }
    }
    Ok(f.kinds)
}
