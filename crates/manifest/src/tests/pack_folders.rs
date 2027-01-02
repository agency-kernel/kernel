//! Folders beside the shared pack files (`pack_folders`): the same pack whether an entry sits in the shared file or in
//! its folder, and an entry declared in two files refused.

use crate::{Manifest, Sources, tutoring, tutoring_sources};

const AUTOMATIONS: &str = "packs/tutoring/automations.yaml";
const MESSAGING: &str = "packs/tutoring/messaging.yaml";
const REASONS: &str = "packs/core/reasons.yaml";
const EN: &str = "packs/core/i18n/en.yaml";
const FR: &str = "packs/tutoring/i18n/fr.yaml";

/// The pack's files with `edit` applied to their (path, text) list.
fn load(edit: impl FnOnce(&mut Vec<(String, String)>)) -> Result<Manifest, String> {
    let mut files: Vec<(String, String)> = (tutoring_sources().files.iter())
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    edit(&mut files);
    let files = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    Manifest::from_sources(&Sources { files }).map_err(|e| e.to_string())
}

/// One change to the pack's (path, text) list.
type Edit = Box<dyn FnOnce(&mut Vec<(String, String)>)>;

fn text<'a>(files: &'a mut [(String, String)], path: &str) -> &'a mut String {
    &mut files.iter_mut().find(|(p, _)| p == path).unwrap().1
}

/// The section `key:` of a shared file: where it starts and ends (the next top-level key, or the end).
fn section(t: &str, key: &str) -> (usize, usize) {
    let at = t.find(&format!("\n{key}:")).expect("the section") + 1;
    let end = (t[at + 1..].match_indices('\n'))
        .map(|(n, _)| at + 1 + n + 1)
        .find(|&n| t[n..].starts_with(|c: char| c.is_ascii_lowercase()))
        .unwrap_or(t.len());
    (at, end)
}

/// The last `  - ` entry of the list `key` in a shared file, and the file without it.
fn last_of(t: &str, key: &str) -> (String, String) {
    let (at, end) = section(t, key);
    let from = at + t[at..end].rfind("\n  - ").expect("a list entry") + 1;
    (
        format!("{}{}", &t[..from], &t[end..]),
        t[from..end].to_string(),
    )
}

/// The last entry of the list `key` of `path` moved to `folder`, under `head`.
fn moved(files: &mut Vec<(String, String)>, path: &str, key: &str, folder: &str, head: &str) {
    let (keep, last) = last_of(text(files, path), key);
    *text(files, path) = keep;
    files.push((folder.to_string(), format!("{head}{key}:\n{last}")));
}

/// The last name of the one-line list `key: [a, b]` of `path` moved to `folder`.
fn moved_name(files: &mut Vec<(String, String)>, path: &str, key: &str, folder: &str) {
    let t = text(files, path);
    let at = t.find(&format!("\n{key}: [")).expect("the list") + key.len() + 4;
    let end = at + t[at..].find(']').unwrap();
    let (keep, last) = t[at..end].rsplit_once(", ").expect("two names");
    let (keep, last) = (keep.to_string(), last.to_string());
    t.replace_range(at..end, &keep);
    files.push((
        folder.to_string(),
        format!("format: messaging/1\n{key}: [{last}]\n"),
    ));
}

/// The pack is the same, entry for entry and in the same order, when the countings and the last principal, automation,
/// channel, purpose, template, audience, reason and label of each shared file sit in its folder instead. Each part is
/// compared on its own, so a part lost names itself.
#[test]
fn a_pack_reads_the_same_from_its_folders() {
    let auto_d = |n: &str| format!("packs/tutoring/automations.d/{n}.yaml");
    let msg_d = |n: &str| format!("packs/tutoring/messaging.d/{n}.yaml");
    let split = load(|f| {
        let head = "format: automations/1\n";
        moved(f, AUTOMATIONS, "principals", &auto_d("principal"), head);
        moved(f, AUTOMATIONS, "automations", &auto_d("automation"), head);
        // What its triggers count, the whole section.
        let t = text(f, AUTOMATIONS);
        let (at, end) = section(t, "counting");
        let block = t[at..end].to_string();
        t.replace_range(at..end, "");
        f.push((auto_d("counting"), format!("{head}{block}")));
        moved_name(f, MESSAGING, "channels", &msg_d("channel"));
        moved_name(f, MESSAGING, "purposes", &msg_d("purpose"));
        let head = "format: messaging/1\n";
        moved(f, MESSAGING, "templates", &msg_d("template"), head);
        // The audiences, the whole section.
        let t = text(f, MESSAGING);
        let (at, end) = section(t, "audiences");
        let block = t[at..end].to_string();
        t.replace_range(at..end, "");
        f.push((msg_d("audiences"), format!("{head}{block}")));
        moved(
            f,
            REASONS,
            "reasons",
            "packs/core/reasons.d/moved.yaml",
            "format: reasons/1\n",
        );
        for (path, folder) in [
            (EN, "packs/core/i18n/en/moved.yaml"),
            (FR, "packs/tutoring/i18n/fr/moved.yaml"),
        ] {
            let t = text(f, path).trim_end().to_string();
            let (keep, last) = t.rsplit_once('\n').unwrap();
            *text(f, path) = format!("{keep}\n");
            f.push((folder.to_string(), format!("{last}\n")));
        }
    })
    .unwrap_or_else(|e| panic!("THE PACK READ FROM ITS FOLDERS DIFFERS: it does not load: {e}"));
    let whole = tutoring();
    let (a, b) = (&split.automations, &whole.automations);
    assert_eq!(
        a.principals, b.principals,
        "A PRINCIPAL OF A FOLDER FILE IS LOST"
    );
    assert_eq!(
        a.automations, b.automations,
        "AN AUTOMATION OF A FOLDER FILE IS LOST"
    );
    assert_eq!(
        a.counting, b.counting,
        "A COUNTING OF A FOLDER FILE IS LOST"
    );
    let (a, b) = (&split.messaging, &whole.messaging);
    assert_eq!(a.channels, b.channels, "A CHANNEL OF A FOLDER FILE IS LOST");
    assert_eq!(a.purposes, b.purposes, "A PURPOSE OF A FOLDER FILE IS LOST");
    assert_eq!(
        a.templates, b.templates,
        "A TEMPLATE OF A FOLDER FILE IS LOST"
    );
    assert_eq!(
        a.audiences, b.audiences,
        "AN AUDIENCE OF A FOLDER FILE IS LOST"
    );
    assert_eq!(
        split.reasons, whole.reasons,
        "A REASON OF A FOLDER FILE IS LOST"
    );
    assert_eq!(
        split.labels, whole.labels,
        "AN ENGLISH LABEL OF A FOLDER FILE IS LOST"
    );
    assert_eq!(
        split.translations, whole.translations,
        "A TRANSLATION OF A FOLDER FILE IS LOST"
    );
    assert!(&split == whole, "THE PACK READ FROM ITS FOLDERS DIFFERS");
}

/// Two branches that each add their own file: both entries are read, whatever the order of the files.
#[test]
fn two_folder_files_add_their_entries() {
    let m = load(|f| {
        for (name, code) in [("b.yaml", "test.from_b"), ("a.yaml", "test.from_a")] {
            f.push((
                format!("packs/core/reasons.d/{name}"),
                format!("format: reasons/1\nreasons:\n  - {{ code: {code}, status: 422 }}\n"),
            ));
            f.push((
                format!("packs/core/i18n/en/{name}"),
                format!("reason.{code}: \"Refused\"\n"),
            ));
        }
    })
    .unwrap_or_else(|e| panic!("{e}"));
    for code in ["test.from_a", "test.from_b"] {
        assert!(
            m.reason(code).is_some(),
            "THE ENTRY OF A FOLDER FILE IS LOST: {code}"
        );
    }
}

/// An entry declared in the shared file and again in its folder is refused, as twice in one file is.
#[test]
fn an_entry_in_two_files_is_refused() {
    let copied =
        |path: &'static str, key: &'static str, folder: &'static str, head: &'static str| {
            move |f: &mut Vec<(String, String)>| {
                let (_, last) = last_of(text(f, path), key);
                f.push((folder.to_string(), format!("{head}{key}:\n{last}")));
            }
        };
    let file = |folder: &'static str, body: &'static str| {
        move |f: &mut Vec<(String, String)>| f.push((folder.to_string(), body.to_string()))
    };
    let cases: [(&str, Edit, &str); 12] = [
        (
            "an automation",
            Box::new(copied(
                AUTOMATIONS,
                "automations",
                "packs/tutoring/automations.d/x.yaml",
                "format: automations/1\n",
            )),
            "automations.d/x.yaml: automation",
        ),
        (
            "a template",
            Box::new(copied(
                MESSAGING,
                "templates",
                "packs/tutoring/messaging.d/x.yaml",
                "format: messaging/1\n",
            )),
            "messaging.d/x.yaml: template",
        ),
        (
            "a reason",
            Box::new(copied(
                REASONS,
                "reasons",
                "packs/core/reasons.d/x.yaml",
                "format: reasons/1\n",
            )),
            "reasons.d/x.yaml: reason",
        ),
        (
            "a label",
            Box::new(|f: &mut Vec<(String, String)>| {
                let last = text(f, EN)
                    .trim_end()
                    .rsplit_once('\n')
                    .unwrap()
                    .1
                    .to_string();
                f.push(("packs/core/i18n/en/x.yaml".into(), format!("{last}\n")));
            }),
            "defined twice",
        ),
        (
            "a channel",
            Box::new(|f: &mut Vec<(String, String)>| {
                f.push((
                    "packs/tutoring/messaging.d/x.yaml".into(),
                    "format: messaging/1\nchannels: [email]\n".into(),
                ))
            }),
            "messaging.d/x.yaml: channel email declared twice",
        ),
        (
            "a principal",
            Box::new(copied(
                AUTOMATIONS,
                "principals",
                "packs/tutoring/automations.d/x.yaml",
                "format: automations/1\n",
            )),
            "automations.d/x.yaml: principal",
        ),
        (
            "a purpose",
            Box::new(file(
                "packs/tutoring/messaging.d/x.yaml",
                "format: messaging/1\npurposes: [billing]\n",
            )),
            "purpose billing declared twice",
        ),
        (
            "the recipient's language",
            Box::new(file(
                "packs/tutoring/messaging.d/x.yaml",
                "format: messaging/1\nrecipient_locale: { entity: individual, party: actor_id, field: locale }\n",
            )),
            "recipient_locale, recipient_time_zone",
        ),
        (
            "an automations.d file of another format",
            Box::new(file(
                "packs/tutoring/automations.d/x.yaml",
                "format: automations/2\n",
            )),
            "automations.d/x.yaml: format automations/2",
        ),
        (
            "a messaging.d file of another format",
            Box::new(file(
                "packs/tutoring/messaging.d/x.yaml",
                "format: messaging/2\n",
            )),
            "messaging.d/x.yaml: format messaging/2",
        ),
        (
            "a reasons.d file of another format",
            Box::new(file(
                "packs/core/reasons.d/x.yaml",
                "format: reasons/2\nreasons: []\n",
            )),
            "reasons.d/x.yaml: format reasons/2",
        ),
        (
            "a setting of the whole pack",
            Box::new(|f: &mut Vec<(String, String)>| {
                f.push((
                    "packs/tutoring/messaging.d/x.yaml".into(),
                    "format: messaging/1\nperson_names: { entity: individual, unknown: x }\n"
                        .into(),
                ))
            }),
            "stay in messaging.yaml",
        ),
    ];
    for (what, edit, why) in cases {
        let e = load(edit).err().unwrap_or_default();
        assert!(
            e.contains(why),
            "{what} IN TWO FILES LOADS, OR IS REFUSED FOR ANOTHER REASON: {e}"
        );
    }
}

/// A folder file with another name than `<name>.yaml`, or a language folder that is no BCP-47 tag, is refused, never
/// skipped (its entries would be lost without a word).
#[test]
fn a_misnamed_folder_file_is_refused() {
    use crate::pack_files::is_pack_file;
    for (dir, name) in [
        ("packs/tutoring/automations.d", "x.yml"),
        ("packs/tutoring/messaging.d", "notes.txt"),
        ("packs/core/reasons.d", "x.yaml.off"),
        ("packs/tutoring/i18n/fr", "x.yml"),
    ] {
        assert!(is_pack_file(dir, name), "{dir}/{name} IS SKIPPED");
        // A lock beside its file in the two folders that have locks; anywhere else a `.lock` file is a misnamed one.
        let lock = name.replace(".yaml", "").replace(".yml", "") + ".lock";
        let locked = dir.ends_with("/automations.d") || dir.ends_with("/messaging.d");
        if locked {
            assert!(
                !is_pack_file(dir, &lock),
                "A LOCK FILE IS READ AS A PACK FILE: {dir}/{lock}"
            );
        } else {
            assert!(
                is_pack_file(dir, &lock),
                "A LOCK FILE OUTSIDE automations.d AND messaging.d IS SKIPPED: {dir}/{lock}"
            );
        }
        let path = format!("{dir}/{name}");
        let e = load(|f| f.push((path.clone(), "format: automations/1\n".into())))
            .err()
            .unwrap_or_default();
        assert!(e.contains("unknown file"), "{path} LOADS: {e}");
    }
    let e = load(|f| f.push(("packs/tutoring/i18n/french/x.yaml".into(), "a: b\n".into())))
        .err()
        .unwrap_or_default();
    assert!(
        e.contains("i18n folders are <language>"),
        "A FOLDER OF NO LANGUAGE LOADS: {e}"
    );
}

/// An automation's lock line sits beside its file (`automations.d/<name>.lock`), so a branch that adds an automation
/// adds two files of its own and changes no shared lock: the lock check reads every folder's locks.
#[test]
fn a_folder_lock_is_read_beside_its_file() {
    let dir = std::env::temp_dir().join(format!("kgap-pack-locks-{}", std::process::id()));
    for (path, line) in [
        ("automations.lock", "shared 1 aaa"),
        ("automations.d/b.lock", "from_b 1 bbb"),
        ("automations.d/b.yaml", ""),
        ("automations.d/a.lock", "from_a 1 ccc"),
        ("automations.d/a.yaml", ""),
        ("messaging.d/m.lock", "message 1 ddd"),
        ("messaging.d/m.yaml", ""),
    ] {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, format!("{line}\n")).unwrap();
    }
    let out = crate::packs::locks(&dir).unwrap();
    // A lock whose file is gone is named, never read as if its automation were still there (rev8 #721 NIT).
    std::fs::write(dir.join("automations.d/gone.lock"), "gone 1 eee\n").unwrap();
    let gone = crate::packs::locks(&dir).err().map(|e| e.to_string());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.contains("from_a 1 ccc") && out.contains("from_b 1 bbb"),
        "THE LOCK OF AN automations.d FILE IS NOT READ: {out}"
    );
    assert!(
        out.contains("shared 1 aaa") && out.contains("message 1 ddd"),
        "the shared lock or a message's lock is no longer read: {out}"
    );
    assert!(
        out.find("from_a").unwrap() < out.find("from_b").unwrap(),
        "the folder locks are not read in file-name order: {out}"
    );
    // Last, so each mutation of the locks fails on its own line (rev6 #740).
    assert!(
        gone.as_deref()
            .is_some_and(|e| e.contains("gone.lock") && e.contains("a lock without its file")),
        "A LOCK WITHOUT ITS FILE IS READ: {gone:?}"
    );
}

/// An id and version locked twice is refused: a second line in a folder's lock file would let a published version
/// change without a new one, the edit hidden in a new file (rev8 #721).
#[test]
fn an_automation_locked_twice_is_refused() {
    let lock = super::lock_text();
    let first = lock
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .expect("the pack locks its automations");
    let mut parts = first.split_whitespace();
    let (id, version) = (parts.next().unwrap(), parts.next().unwrap());
    // The same id and version again, with another fingerprint: the edit a second lock file would hide.
    let twice = format!("{lock}\n{id} {version} fffffffffffffff\n");
    let e = crate::check_automation_lock(tutoring(), &twice).err();
    assert!(
        e.as_deref().is_some_and(|e| e.contains("locked twice")),
        "A VERSION LOCKED TWICE LOADS: {e:?}"
    );
    assert!(
        crate::check_automation_lock(tutoring(), &lock).is_ok(),
        "the pack's own lock is refused"
    );
}
