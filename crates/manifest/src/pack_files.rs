//! Which files of a pack directory are read: shared by `build.rs` (the embedded built-in packs, through `#[path]`)
//! and `packs.rs` (external packs), so the two can never pick different files.

/// The folders of `pack_folders` beside shared files whose every file is read, whatever its name (`i18n/<language>/`
/// is matched by its parent); `access/policies.d/`, `access/grants.d/` and `access/offers.d/` are read whole too,
/// below.
const READ_WHOLE: [&str; 4] = ["/automations.d/", "/messaging.d/", "/reasons.d/", "/i18n/"];

/// The folders whose files have a lock beside them (`<name>.lock`, read by `packs::locks`, never a pack file). Only
/// these, and never under `access/`: anywhere else a `.lock` file is read like any other, so `access/policies.d/block.lock`
/// and `access/policies.d/automations.d/block.lock` are refused as unknown files, never skipped with the `forbid` they
/// may hold.
const LOCKED: [&str; 2] = ["/automations.d/", "/messaging.d/"];

/// Whether the file `name` in the pack directory `dir` (relative, `/`-separated) is read. Every `.yaml` and `.cedar`
/// file, and EVERY file under an `access/policies.d/`, `access/grants.d/` or `access/offers.d/` directory or another
/// folder of [`READ_WHOLE`] whatever its name (dot-files aside, and the `.lock` files of a [`LOCKED`] folder): a rules block
/// saved as `inbox.ceder`, `x.cedar.off` or `x.lock` must reach the loader and be refused as an unknown file, never be
/// skipped silently (a skipped block can hold a `forbid`, so skipping it would widen access; a skipped message file
/// would drop its entries without a word).
pub(crate) fn is_pack_file(dir: &str, name: &str) -> bool {
    let d = format!("/{dir}/");
    let lock =
        name.ends_with(".lock") && !d.contains("/access/") && LOCKED.iter().any(|w| d.ends_with(w));
    name.ends_with(".yaml")
        || name.ends_with(".cedar")
        || (!name.starts_with('.')
            && !lock
            && (["policies.d", "grants.d", "offers.d"]
                .iter()
                .any(|a| d.contains(&format!("/access/{a}/")))
                || READ_WHOLE.iter().any(|w| d.contains(w))))
}
