//! Which files of a pack directory are read: shared by `build.rs` (the embedded built-in packs, through `#[path]`)
//! and `packs.rs` (external packs), so the two can never pick different files.

/// Whether the file `name` in the pack directory `dir` (relative, `/`-separated) is read. Every `.yaml` and `.cedar`
/// file, and EVERY file under an `access/policies.d/`, `access/grants.d/` or `access/offers.d/` directory whatever its name (dot-files aside): a rules block
/// saved as `inbox.ceder` or `x.cedar.off` must reach the loader and be refused as an unknown file, never be skipped
/// silently (a skipped block can hold a `forbid`, so skipping it would widen access).
pub(crate) fn is_pack_file(dir: &str, name: &str) -> bool {
    name.ends_with(".yaml")
        || name.ends_with(".cedar")
        || (!name.starts_with('.')
            && ["policies.d", "grants.d", "offers.d"]
                .iter()
                .any(|d| format!("/{dir}/").contains(&format!("/access/{d}/"))))
}
