//! Folders beside a pack's shared files (owner plan 29 Dec 2026, merge conflicts): `automations.d/`, `messaging.d/`,
//! `packs/core/reasons.d/` and `i18n/<language>/`, the pattern of `access/policies.d/`. A branch that adds an entry
//! adds its own file there, never a line in a file other branches also append to. The shared file stays valid: the
//! entries of each folder are read after it, in file-name order, and an entry declared in two files is refused (by the
//! same check that refuses it twice in one file).
use std::collections::BTreeMap;

use crate::model::{AutomationsFile, MessagingFile, ReasonsFile};
use crate::{ManifestError, err, yaml};

/// The files of one folder, by file name: (path, text).
pub(crate) type Folder<'a> = BTreeMap<String, (&'a str, &'a str)>;

/// A file of a folder is a `.yaml` file: any other name is refused, never skipped (a skipped file would drop the
/// entries it holds without a word).
pub(crate) fn add<'a>(
    folder: &mut Folder<'a>,
    path: &'a str,
    name: &str,
    text: &'a str,
) -> Result<(), ManifestError> {
    if !name.ends_with(".yaml") {
        return Err(err(
            path,
            "unknown file: a file of a .d folder is <name>.yaml",
        ));
    }
    folder.insert(name.to_string(), (path, text));
    Ok(())
}

fn format(path: &str, got: &str, want: &str) -> Result<(), ManifestError> {
    if got == want {
        Ok(())
    } else {
        Err(err(path, format!("format {got}")))
    }
}

/// Adds `add` to `have`, refusing a name `have` already holds: the refusal names the folder file the entry is in.
fn add_named<T>(
    path: &str,
    what: &str,
    have: &mut Vec<T>,
    add: Vec<T>,
    name: impl Fn(&T) -> &str,
) -> Result<(), ManifestError> {
    for x in add {
        if have.iter().any(|h| name(h) == name(&x)) {
            return Err(err(path, format!("{what} {} declared twice", name(&x))));
        }
        have.push(x);
    }
    Ok(())
}

/// A `messaging.d` file of the message format (`format: message/...`, kmsg message entries, `entries.rs`); any other
/// `.yaml` file there is a part of `messaging.yaml`.
pub(crate) fn is_message_entry(text: &str) -> bool {
    text.lines()
        .any(|l| l.trim_start().starts_with("format: message/"))
}

/// `automations.yaml`, then each `automations.d/*.yaml`: their principals, automations and countings after its own.
/// An id named in two files is refused, naming the folder file.
pub(crate) fn automations(
    main: Option<AutomationsFile>,
    folder: &Folder<'_>,
) -> Result<Option<AutomationsFile>, ManifestError> {
    let mut out = main;
    for (path, text) in folder.values() {
        let AutomationsFile {
            format: fmt,
            principals,
            automations,
            counting,
        } = yaml(path, text)?;
        format(path, &fmt, "automations/1")?;
        let all = out.get_or_insert_with(|| AutomationsFile {
            format: fmt.clone(),
            ..Default::default()
        });
        add_named(path, "principal", &mut all.principals, principals, |p| {
            &p.id
        })?;
        add_named(path, "automation", &mut all.automations, automations, |a| {
            &a.id
        })?;
        add_named(path, "counting", &mut all.counting, counting, |c| &c.id)?;
    }
    Ok(out)
}

/// `messaging.yaml`, then each `messaging.d/*.yaml` that is not a message entry: their channels, purposes, templates
/// and audiences after its own. A name declared in two files is refused; the settings of the whole pack
/// (`recipient_locale`, `recipient_time_zone`, `person_names`) stay in `messaging.yaml`. The file is taken apart by
/// name, so a new field of `MessagingFile` stops the build here until it is merged too.
pub(crate) fn messaging(
    main: Option<MessagingFile>,
    folder: &Folder<'_>,
) -> Result<Option<MessagingFile>, ManifestError> {
    let mut out = main;
    for (path, text) in folder.values() {
        let MessagingFile {
            format: fmt,
            channels,
            purposes,
            templates,
            audiences,
            recipient_locale,
            recipient_time_zone,
            person_names,
        } = yaml(path, text)?;
        format(path, &fmt, "messaging/1")?;
        if recipient_locale.is_some() || recipient_time_zone.is_some() || person_names.is_some() {
            return Err(err(
                path,
                "recipient_locale, recipient_time_zone and person_names stay in messaging.yaml",
            ));
        }
        let all = out.get_or_insert_with(|| MessagingFile {
            format: fmt.clone(),
            ..Default::default()
        });
        add_named(path, "channel", &mut all.channels, channels, |c| c)?;
        add_named(path, "purpose", &mut all.purposes, purposes, |c| c)?;
        add_named(path, "template", &mut all.templates, templates, |t| &t.key)?;
        for (entity, sets) in audiences {
            let have = all.audiences.entry(entity.clone()).or_default();
            for (name, set) in sets {
                if have.contains_key(&name) {
                    return Err(err(
                        path,
                        format!("audience {entity}.{name} declared twice"),
                    ));
                }
                have.insert(name, set);
            }
        }
    }
    Ok(out)
}

/// `packs/core/reasons.yaml`, then each `reasons.d/*.yaml`: their reasons after its own. A code in two files is
/// refused, naming the folder file.
pub(crate) fn reasons(
    main: Option<ReasonsFile>,
    folder: &Folder<'_>,
) -> Result<Option<ReasonsFile>, ManifestError> {
    let mut out = main;
    for (path, text) in folder.values() {
        let ReasonsFile {
            format: fmt,
            reasons,
        } = yaml(path, text)?;
        format(path, &fmt, "reasons/1")?;
        let all = out.get_or_insert_with(|| ReasonsFile {
            format: fmt.clone(),
            reasons: vec![],
        });
        add_named(path, "reason", &mut all.reasons, reasons, |r| &r.code)?;
    }
    Ok(out)
}
