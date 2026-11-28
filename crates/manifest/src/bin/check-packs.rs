//! Loads and validates every pack the server would load (built-in packs plus the `AP_PACKS_PATH` directories),
//! with the same code as server start-up, and exits non-zero on the first refusal. Used by the reusable pack checks
//! workflow (`.github/workflows/pack-checks.yml`, packs/README.md) so a private pack repo can check its packs.
fn main() {
    match manifest::load_packs(std::env::var_os("AP_PACKS_PATH").as_deref()) {
        Ok(packs) => {
            for p in &packs {
                println!(
                    "ok: pack {} ({}), {} blueprints, {} modules, {} automations",
                    p.manifest.pack,
                    p.origin,
                    p.manifest.blueprints.len(),
                    p.manifest.modules.len(),
                    p.manifest.automations.automations.len()
                );
            }
        }
        Err(e) => {
            eprintln!("refused: {e}");
            std::process::exit(1)
        }
    }
}
