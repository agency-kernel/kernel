//! G-PCA-11: every language a pack ships is complete. The kernel falls back to English for a key a translation
//! lacks (a partial file still loads), so a missing French label never fails at run time: the demo showed
//! "Suspended", "Female", "Active" in a French screen. This repository check closes it: for each pack under
//! `packs/`, each `i18n/<lang>.yaml` other than `en.yaml` names every key `en.yaml` names, and only those. A named
//! label file (`registry.<lang>.yaml`, the registry's help texts) is held to its own English file the same way. A
//! language's folder (`i18n/<lang>/*.yaml`, manifest `pack_folders`) counts with its file: `fr.yaml` and `fr/` together
//! name what `en.yaml` and `en/` name.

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

/// The keys of a language: its file `<lang>.yaml`, if any, and each file of its folder `<lang>/`.
fn language_keys(dir: &Path, lang: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let file = dir.join(format!("{lang}.yaml"));
    if file.is_file() {
        out.extend(keys(&file));
    }
    if let Ok(rd) = std::fs::read_dir(dir.join(lang)) {
        for f in rd.map(|e| e.unwrap().path()) {
            out.extend(keys(&f));
        }
    }
    out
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
        // Each language once, whether it has a file, a folder or both.
        let mut stems = BTreeSet::new();
        for file in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
            let name = file
                .file_name()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_string();
            if file.is_dir() {
                stems.insert(name);
            } else if let Some(stem) = name.strip_suffix(".yaml") {
                stems.insert(stem.to_string());
            }
        }
        for stem in stems {
            let file = dir.join(&stem);
            // `fr` (with `fr/`) is held to `en.yaml` with `en/`, `registry.fr` to `registry.en.yaml`.
            let (want, got, lang) = match stem.rsplit_once('.') {
                Some((name, lang)) => {
                    let english = dir.join(format!("{name}.en.yaml"));
                    if !english.is_file() {
                        continue;
                    }
                    (
                        keys(&english),
                        keys(&dir.join(format!("{stem}.yaml"))),
                        lang,
                    )
                }
                None => (
                    language_keys(&dir, "en"),
                    language_keys(&dir, &stem),
                    stem.as_str(),
                ),
            };
            if lang == "en" || want.is_empty() {
                continue;
            }
            checked += 1;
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
