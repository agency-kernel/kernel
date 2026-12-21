//! G-PCA-11: every language a pack ships is complete. The kernel falls back to English for a key a translation
//! lacks (a partial file still loads), so a missing French label never fails at run time: the demo showed
//! "Suspended", "Female", "Active" in a French screen. This repository check closes it: for each pack under
//! `packs/`, each `i18n/<lang>.yaml` other than `en.yaml` names every key `en.yaml` names, and only those. A named
//! label file (`registry.<lang>.yaml`, the registry's help texts) is held to its own English file the same way.

use std::collections::BTreeSet;
use std::path::Path;

fn keys(path: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let map: serde_yaml_ng::Mapping =
        serde_yaml_ng::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    map.keys()
        .map(|k| k.as_str().expect("a string key").to_string())
        .collect()
}

#[test]
fn every_language_a_pack_ships_covers_its_english_keys() {
    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let mut checked = 0;
    let mut problems = vec![];
    for pack in std::fs::read_dir(&packs)
        .unwrap()
        .map(|e| e.unwrap().path())
    {
        let dir = pack.join("i18n");
        if !dir.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
            let Some(stem) = file
                .file_name()
                .and_then(|x| x.to_str())
                .and_then(|n| n.strip_suffix(".yaml"))
            else {
                continue;
            };
            // `fr` is held to `en.yaml`, `registry.fr` to `registry.en.yaml`.
            let (english, lang) = match stem.rsplit_once('.') {
                Some((name, lang)) => (dir.join(format!("{name}.en.yaml")), lang),
                None => (dir.join("en.yaml"), stem),
            };
            if lang == "en" || !english.is_file() {
                continue;
            }
            let want = keys(&english);
            checked += 1;
            let got = keys(&file);
            let missing: Vec<_> = want.difference(&got).collect();
            let extra: Vec<_> = got.difference(&want).collect();
            if !missing.is_empty() || !extra.is_empty() {
                problems.push(format!(
                    "{}: {} missing {:?}, {} not in English {:?}",
                    file.display(),
                    missing.len(),
                    missing.iter().take(10).collect::<Vec<_>>(),
                    extra.len(),
                    extra.iter().take(10).collect::<Vec<_>>()
                ));
            }
        }
    }
    assert!(checked > 0, "no translation found under packs/");
    assert!(
        problems.is_empty(),
        "TRANSLATION INCOMPLETE: a pack's language lacks English keys:\n{}",
        problems.join("\n")
    );
}
