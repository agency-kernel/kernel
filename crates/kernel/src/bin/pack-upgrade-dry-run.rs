//! Pack upgrade dry run on an export (row bo-packs-versions; `kernel::pack_upgrade`). Writes nothing.
//!
//! `pack-upgrade-dry-run --candidate <pack dir> --changes <tenant-changes.json> [--current <pack dir>]`
//!
//! The candidate is a pack directory as `AP_PACKS_PATH` lists them. The current pack is `--current`, or else the
//! built-in pack of the same id. Prints one JSON line per finding (`kind`, `code`, `params`) and exits 0 when no
//! stored value is refused, 2 when one is (the tenant must change it before the upgrade) or when the candidate's own
//! access policies do not translate (`upgrade.pack_access_refused`: it must not be deployed), 1 on a bad input.
use std::path::PathBuf;
use std::process::ExitCode;

use kernel::pack_upgrade::{Kind, TenantChanges, dry_run, pack_access};
use manifest::{Manifest, PackOrigin, load_packs, packs::load_external};

fn arg(args: &[String], name: &str) -> Option<PathBuf> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
}

fn fail(m: impl std::fmt::Display) -> ExitCode {
    eprintln!("pack-upgrade-dry-run: {m}");
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(cand), Some(changes)) = (arg(&args, "--candidate"), arg(&args, "--changes")) else {
        return fail(
            "usage: --candidate <pack dir> --changes <tenant-changes.json> [--current <pack dir>]",
        );
    };
    let candidate = match load_external(&cand) {
        Ok(m) => m,
        Err(e) => return fail(format!("candidate refused: {e}")),
    };
    let current: Manifest = match arg(&args, "--current") {
        Some(dir) => match load_external(&dir) {
            Ok(m) => m,
            Err(e) => return fail(format!("current pack refused: {e}")),
        },
        None => match load_packs(None).map(|ps| {
            ps.into_iter()
                .find(|p| p.origin == PackOrigin::BuiltIn && p.manifest.pack == candidate.pack)
        }) {
            Ok(Some(p)) => p.manifest,
            Ok(None) => {
                return fail(format!(
                    "no built-in pack {}: pass --current",
                    candidate.pack
                ));
            }
            Err(e) => return fail(e),
        },
    };
    let t: TenantChanges = match std::fs::read_to_string(&changes)
        .map_err(|e| e.to_string())
        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
    {
        Ok(t) => t,
        Err(e) => return fail(format!("{}: {e}", changes.display())),
    };
    match dry_run(&current, &candidate, &t) {
        Ok(mut found) => {
            // The candidate's own policies, as the operators' dry run checks them (rev7 #781).
            let own = pack_access(&current, &candidate);
            let unsafe_pack = own.is_some();
            found.extend(own);
            for f in &found {
                println!(
                    "{}",
                    serde_json::json!({
                        "kind": f.kind.as_str(),
                        "code": f.reason.code,
                        "params": f.reason.params,
                    })
                );
            }
            if unsafe_pack || found.iter().any(|f| f.kind == Kind::Refused) {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(r) => fail(format!("{}: {:?}", r.code, r.params)),
    }
}
