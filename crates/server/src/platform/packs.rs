//! The packs this server runs and their candidates over HTTP (row bo-packs-versions, ADR 029): what each pack is
//! (id, origin, digest) beside the server's contract version, and the upgrade dry run of a candidate on one tenant.
use std::collections::BTreeMap;
use std::sync::LazyLock;

use axum::extract::{Path, Query, State};
use axum::{Extension, Json};
use kernel::platform::packs::{DryRun, PackEntry, Packs};
use kernel_api::{TenantId, Uuid};
use serde_json::{Value as J, json};

use super::By;
use super::tenants::no;
use crate::{Problem, Shared};

/// The newest frozen contract version this server was built with (`contracts/frozen.yaml`): the HTTP contract its
/// routes answer to.
pub(crate) static CONTRACT: LazyLock<u32> =
    LazyLock::new(|| contract_of(include_str!("../../../../contracts/frozen.yaml")));

fn contract_of(frozen: &str) -> u32 {
    frozen
        .lines()
        .filter_map(|l| l.trim().strip_prefix("- version:"))
        .filter_map(|v| v.trim().parse().ok())
        .max()
        .unwrap_or(0)
}

fn entry(p: &PackEntry) -> J {
    json!({ "id": p.id, "origin": p.origin, "digest": p.digest })
}

fn shown(p: &Packs) -> J {
    let candidates = p
        .candidates
        .as_ref()
        .map(|c| J::Array(c.iter().map(entry).collect()));
    json!({
        "contract": *CONTRACT,
        "items": p.loaded.iter().map(entry).collect::<Vec<_>>(),
        // `null`: AP_PACKS_CANDIDATE_PATH is unset, this server has no candidate.
        "candidates": candidates,
    })
}

pub(super) async fn list(State(s): State<Shared>, Extension(o): By) -> Result<Json<J>, Problem> {
    Ok(Json(shown(&s.kernel.platform_packs(&o)?)))
}

fn shown_run(d: &DryRun) -> J {
    let findings: Vec<J> = d
        .findings
        .iter()
        .map(|f| json!({ "kind": f.kind, "code": f.reason.code, "params": f.reason.params }))
        .collect();
    json!({
        "pack": d.pack, "tenant": d.tenant.0, "current": entry(&d.current),
        "candidate": entry(&d.candidate), "findings": findings,
    })
}

/// `?tenant=<uuid>`, required, and nothing else.
pub(super) async fn dry_run(
    State(s): State<Shared>,
    Extension(o): By,
    Path(id): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    if let Some(k) = p.keys().find(|k| k.as_str() != "tenant") {
        return Err(no("field.unknown", k));
    }
    let tenant = p
        .get("tenant")
        .ok_or_else(|| no("field.missing", "tenant"))?
        .parse::<Uuid>()
        .map_err(|_| no("field.wrong_type", "tenant"))?;
    let run = s
        .kernel
        .platform_pack_dry_run(&o, &id, TenantId(tenant))
        .await?;
    Ok(Json(shown_run(&run)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contract_is_the_newest_frozen_version() {
        let frozen = "versions:\n  - version: 9\n    files: {}\n  - version: 12\n  - version: 10\n";
        assert_eq!(contract_of(frozen), 12);
        assert!(*CONTRACT > 100, "{}", *CONTRACT);
    }
}
