//! Embeds every file of the core pack and of the tutoring pack (blueprints, i18n, access, config), so adding a
//! blueprint is a YAML change only (back-office finding B20: the list used to be written by hand).
use std::path::Path;

#[allow(dead_code)]
#[path = "src/pack_files.rs"]
mod pack_files;

fn walk(root: &Path, rel: &str, out: &mut Vec<String>) {
    // Every directory walked, not just the pack root: a file added to a subdirectory (`ui/pages/`) changes only that
    // directory, and the embedded list must be rebuilt for it.
    println!("cargo:rerun-if-changed=../../{rel}");
    let dir = root.join(rel);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let r = format!("{rel}/{name}");
        if e.path().is_dir() {
            walk(root, &r, out);
        } else if pack_files::is_pack_file(rel, &name) {
            out.push(r);
        }
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    for p in ["packs/core", "packs/tutoring"] {
        walk(&root, p, &mut files);
    }
    let body: String = files
        .iter()
        .map(|f| format!("    ({f:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../{f}\"))),\n"))
        .collect();
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("pack_files.rs");
    std::fs::write(out, format!("&[\n{body}]")).unwrap();
}
