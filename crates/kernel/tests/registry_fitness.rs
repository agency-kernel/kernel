//! Fitness checks for the config registry and the reason codes (ADR 014, 024), over every crate's sources:
//! - every `ConfigKey("...")` is declared, and every declared key is read by each crate listed as its consumer
//!   (literally, or through a blueprint timer's `offset_key` or a matcher rule's `weight_key` that the consumer
//!   interprets);
//! - every reason code built in code is declared, every declared code is used, and every code has a label.
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Source text of one crate's `src`, test modules included (they run the same code paths), without comment lines.
fn crate_src(name: &str) -> String {
    let mut v = vec![];
    rs_files(&crates_dir().join(name).join("src"), &mut v);
    v.iter()
        .flat_map(|f| {
            fs::read_to_string(f)
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn all_crates() -> Vec<String> {
    fs::read_dir(crates_dir())
        .unwrap()
        .flatten()
        .filter(|e| e.path().join("Cargo.toml").exists())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect()
}

/// String literals that follow one of `calls`, allowing whitespace and newlines (rustfmt wraps long calls).
fn literal_args(text: &str, calls: &[&str]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for c in calls {
        let mut rest = text;
        while let Some(i) = rest.find(c) {
            let after = rest[i + c.len()..].trim_start();
            if let Some(body) = after.strip_prefix('"')
                && let Some(end) = body.find('"')
            {
                out.insert(body[..end].to_string());
            }
            rest = &rest[i + c.len()..];
        }
    }
    out
}

#[test]
fn config_keys_are_declared_and_consumed() {
    let m = manifest::tutoring();
    for c in all_crates() {
        if c == "manifest" {
            continue; // its tests use undeclared keys on purpose
        }
        for k in literal_args(&crate_src(&c), &["ConfigKey("]) {
            assert!(m.key(&k).is_some(), "{c} reads undeclared config key {k}");
        }
    }
    let offset_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| {
            b.timers
                .iter()
                .filter_map(|t| t.offset_key.as_deref())
                .chain(b.instants.iter().map(|i| i.offset_key.as_str()))
        })
        .collect();
    let weight_keys: BTreeSet<&str> = m
        .matching
        .matchers
        .iter()
        .flat_map(|mt| mt.scoring.iter().map(|s| s.weight_key.as_str()))
        .collect();
    // Named by a matcher's compatibility rule (`setting`), read by the matching module through `r.setting`.
    let rule_keys: BTreeSet<&str> = m
        .matching
        .matchers
        .iter()
        .filter_map(|mt| mt.compatibility.as_ref())
        .flat_map(|c| c.rules.iter().map(|r| r.setting.as_str()))
        .collect();
    // Named by a matcher's `compatibility.params`, read by the matching module through `&k.params`.
    let param_keys: BTreeSet<&str> = m
        .matching
        .matchers
        .iter()
        .filter_map(|mt| mt.compatibility.as_ref())
        .flat_map(|c| c.params.values().map(String::as_str))
        .collect();
    // Named by an input's `choices` (G66), read by the kernel's command path through `choices`.
    let choice_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| b.commands.values())
        .flat_map(|c| &c.inputs)
        .filter_map(|i| i.choices.as_ref().map(|ch| ch.setting.as_str()))
        .collect();
    // Named by a blueprint's `create.from_settings`, read by the kernel's create path.
    let stamp_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .filter_map(|b| b.create.as_ref())
        .flat_map(|c| c.from_settings.values())
        .map(String::as_str)
        .collect();
    // Named by a blueprint's `shorten`, read by the kernel's write path through `setting_in_str`.
    let shorten_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| &b.shorten)
        .flat_map(|sh| [Some(&sh.values), Some(&sh.letters), sh.mixed.as_ref()])
        .flatten()
        .map(String::as_str)
        .collect();
    // Named by a blueprint's `coded`, read the same way.
    let coded_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| &b.coded)
        .map(|c| c.setting.as_str())
        .collect();
    // Named by a blueprint's `at_most`, read by the kernel's `placed` on the write that adds one.
    let most_keys: BTreeSet<&str> = (m.blueprints.iter())
        .flat_map(|b| &b.at_most)
        .map(|a| a.setting.as_str())
        .collect();
    // Named by a lookup's `shown_to`, read by the kernel when the record is read.
    let named_keys: BTreeSet<&str> = (m.blueprints.iter())
        .flat_map(|b| &b.read_model.lookups)
        .flat_map(|l| &l.shown_to)
        .flat_map(|w| {
            let edges = w.from.iter().chain(&w.until).map(|e| e.key.as_str());
            edges.chain(w.setting.iter().map(|l| l.key.as_str()))
        })
        .collect();
    // Named by a `create` cascade: the spans it makes one record of each for.
    let span_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| &b.cascades)
        .filter_map(|c| c.create.as_ref().map(|x| x.setting.as_str()))
        .collect();
    // Named by `access.set_by`: the roles that set a field.
    let role_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .filter_map(|b| b.access.as_ref())
        .flat_map(|a| a.set_by.values().map(String::as_str))
        .collect();
    // Named by a command, read by the kernel's command path.
    let command_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| b.commands.values())
        .flat_map(|c| {
            let forms = c
                .requires_when
                .iter()
                .filter_map(|w| w.fields_key.as_deref());
            let pause = c.not_again.iter().map(|p| p.within_key.as_str());
            forms.chain(c.roles_key.as_deref()).chain(pause)
        })
        .collect();
    // Named by an effect of a derived state, read by the consumer through `states_key`, `listed` and
    // `setting`.
    let effect_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| {
            b.derived.iter().chain(
                b.variants
                    .iter()
                    .flat_map(|v| &v.list)
                    .filter_map(|v| v.derived.as_ref()),
            )
        })
        .flat_map(|d| &d.on_enter)
        .flat_map(|e| {
            let keyed = e.listed.iter().chain(&e.setting);
            let keyed = keyed.map(|l| l.key.as_str());
            e.states_key.as_deref().into_iter().chain(keyed)
        })
        .collect();
    // Named by a form rule's `settings`, read by the kernel's `form_setting`.
    let form_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| {
            let inputs = b.commands.values().flat_map(|c| &c.form_rules);
            b.form_rules.iter().chain(inputs)
        })
        .flat_map(|r| r.settings.values())
        .map(String::as_str)
        .collect();
    // Named by an automation's delay (`before`, `after`), read by the kernel's `offset_in`.
    let delay_keys: BTreeSet<&str> = m
        .live_automations()
        .into_iter()
        .filter_map(|a| match &a.trigger {
            manifest::Trigger::RelativeTime { offset, .. } => offset.key(),
            _ => None,
        })
        .collect();
    // Named by an automation's `settings`, read by its condition when a job runs.
    let condition_keys: BTreeSet<&str> = m
        .live_automations()
        .into_iter()
        .flat_map(|a| a.settings.values())
        .map(String::as_str)
        .collect();
    // Named by a schedule's `settings`, read by the kernel's `schedule_settings`.
    let schedule_keys: BTreeSet<&str> = m
        .live_automations()
        .into_iter()
        .flat_map(|a| a.trigger.settings().values())
        .map(String::as_str)
        .collect();
    // Named by a `staff` set of a message's recipients, read by the kernel's `recipient_sets`.
    let told_keys: BTreeSet<&str> = m
        .live_automations()
        .into_iter()
        .flat_map(|a| &a.actions)
        .flat_map(|x| match x {
            manifest::Action::Notify(n) => n.recipients.as_slice(),
            _ => &[],
        })
        .filter_map(|r| match r {
            manifest::RecipientSet::Staff(s) => s.roles_key.as_deref(),
            _ => None,
        })
        .collect();
    // Named by a blueprint's `create.by_role`, read by the kernel's `creators`.
    let creator_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .filter_map(|b| b.create.as_ref()?.by_role.as_ref())
        .flat_map(|r| r.roles.values())
        .map(String::as_str)
        .collect();
    // Named by the onboarding profile checks' `in_person_hours`, read by the onboarding module's `hand_in`.
    let hand_in_keys: BTreeSet<&str> = m
        .onboarding
        .hand_in
        .iter()
        .flat_map(|h| h.in_person_hours.iter())
        .flat_map(|x| [x.start.as_str(), x.end.as_str()])
        .collect();
    // Named by a sign step's `version` (ADR 050), read by the onboarding module's `sign`.
    let sign_keys: BTreeSet<&str> = (m.onboarding.journeys.iter())
        .flat_map(|j| &j.steps)
        .filter_map(|s| s.sign.as_ref())
        .map(|s| s.version.as_str())
        .collect();
    // Named by a blueprint's `unique_contacts`, `history` or `import`, read by the kernel's `contacts`, `history` and
    // `bulk`.
    let person_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| {
            let i = b.import.as_ref();
            [
                b.unique_contacts.as_ref().map(|u| u.setting.as_str()),
                (b.unique_contacts.as_ref())
                    .and_then(|u| u.free.as_ref().map(|x| x.setting.as_str())),
                b.history.as_ref().map(|h| h.roles_key.as_str()),
                i.map(|i| i.columns.as_str()),
                i.map(|i| i.duplicates.as_str()),
            ]
        })
        .flatten()
        .collect();
    // Named by a record rule's `settings`, read by the kernel's `rule_settings`.
    let record_rule_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| &b.rules)
        .flat_map(|r| r.settings.values())
        .map(String::as_str)
        .collect();
    // Named by a command's `settings`, read by the kernel when it works out the command's `set`.
    let command_set_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| b.commands.values())
        .flat_map(|c| c.settings.values())
        .map(String::as_str)
        .collect();
    // Named by a blueprint's `access.readers`, read by the kernel's `readers`.
    let reader_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .filter_map(|b| b.access.as_ref()?.readers.as_ref())
        .flat_map(|r| [r.roles.as_str(), r.lists.as_str()])
        .collect();
    // Named by a blueprint's `access.doers`, read by the kernel's `doers` with the lists of a session.
    let doer_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .filter_map(|b| b.access.as_ref()?.doers.as_ref())
        .flat_map(|d| d.keys())
        .map(String::as_str)
        .collect();
    // Named by `access.values_from`: the options of a field a writer may add.
    let option_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .filter_map(|b| b.access.as_ref())
        .flat_map(|a| a.values_from.values().map(String::as_str))
        .collect();
    // Named by a timer's or a mark's `listed`, read by the module's `wants`.
    let listed_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .flat_map(|b| {
            let timers = b.timers.iter().filter_map(|t| t.listed.as_ref());
            timers.chain(b.marks.iter().filter_map(|k| k.listed.as_ref()))
        })
        .map(|l| l.key.as_str())
        .collect();
    // Named by an automation's `repeated`, read by the kernel's `reaches`.
    let repeated_keys: BTreeSet<&str> = m
        .live_automations()
        .into_iter()
        .filter_map(|a| a.repeated.as_ref())
        .flat_map(|r| [r.count.as_str(), r.days.as_str()])
        .collect();
    // Named by the rules of a `counting`, read when a run of the `counted` trigger counts.
    let counting_keys: BTreeSet<&str> = (m.automations.counting.iter())
        .flat_map(|c| &c.rules)
        .flat_map(|r| [Some(r.count.as_str()), r.among_last.as_deref()])
        .flatten()
        .collect();
    let left_out_keys: BTreeSet<&str> = m
        .live_automations()
        .into_iter()
        .filter_map(|a| a.repeated.as_ref()?.except.as_ref())
        .map(|x| x.key.as_str())
        .collect();
    // Named by `access.self_update.until.open`: the answers a person gives themself.
    let answer_keys: BTreeSet<&str> = m
        .blueprints
        .iter()
        .filter_map(|b| {
            b.access
                .as_ref()?
                .self_update
                .as_ref()?
                .until
                .as_ref()?
                .open
                .as_deref()
        })
        .collect();
    for k in &m.registry {
        for consumer in &k.consumers {
            let src = crate_src(consumer);
            assert!(
                !src.is_empty(),
                "{}: consumer {consumer} is not a crate",
                k.key
            );
            let literal = src.contains(&format!("ConfigKey(\"{}\")", k.key));
            // Named by a blueprint timer or instant, read by the consumer through `offset_key`.
            let via_timer = offset_keys.contains(k.key.as_str()) && src.contains("offset_key");
            let via_weight = weight_keys.contains(k.key.as_str()) && src.contains("weight_key");
            let via_choices = choice_keys.contains(k.key.as_str()) && src.contains("ch.setting");
            let via_rule = rule_keys.contains(k.key.as_str()) && src.contains("r.setting");
            let via_params = param_keys.contains(k.key.as_str()) && src.contains("in &k.params");
            let via_stamp =
                stamp_keys.contains(k.key.as_str()) && src.contains("&t.create_from_settings");
            let via_coded = coded_keys.contains(k.key.as_str()) && src.contains("&c.setting");
            let via_most = most_keys.contains(k.key.as_str()) && src.contains("&a.setting");
            let via_shorten = shorten_keys.contains(k.key.as_str()) && src.contains("&sh.values");
            let via_named = named_keys.contains(k.key.as_str()) && src.contains("&c.until");
            let via_spans = span_keys.contains(k.key.as_str()) && src.contains("&x.setting");
            let via_roles = role_keys.contains(k.key.as_str()) && src.contains("&t.set_by");
            let via_effect = effect_keys.contains(k.key.as_str()) && src.contains("states_key");
            let via_form =
                form_keys.contains(k.key.as_str()) && src.contains("rules.settings.get(name)");
            let via_creators =
                creator_keys.contains(k.key.as_str()) && src.contains("create_by_role");
            let via_record_rule =
                record_rule_keys.contains(k.key.as_str()) && src.contains("&r.settings");
            let via_command_set =
                command_set_keys.contains(k.key.as_str()) && src.contains("cmd.settings.iter()");
            let via_readers =
                reader_keys.contains(k.key.as_str()) && src.contains("[&r.roles, &r.lists]");
            let via_doers = doer_keys.contains(k.key.as_str()) && src.contains("in d.keys()");
            let via_hand_in =
                hand_in_keys.contains(k.key.as_str()) && src.contains("&h.in_person_hours");
            let via_sign =
                sign_keys.contains(k.key.as_str()) && src.contains("sign.version.as_str()");
            let via_person = person_keys.contains(k.key.as_str())
                && src.contains("&u.setting")
                && src.contains("&u.free")
                && src.contains("&i.duplicates");
            let via_options =
                option_keys.contains(k.key.as_str()) && src.contains("&t.values_from");
            let via_delay = delay_keys.contains(k.key.as_str()) && src.contains("offset.key()");
            let via_listed =
                listed_keys.contains(k.key.as_str()) && src.contains("&l.key, &l.value");
            let via_repeated =
                repeated_keys.contains(k.key.as_str()) && src.contains("[&r.count, &r.days]");
            let via_counting = counting_keys.contains(k.key.as_str())
                && src.contains("&r.count)")
                && src.contains("match &r.among_last");
            let via_left_out = left_out_keys.contains(k.key.as_str()) && src.contains("&x.key");
            let via_condition =
                condition_keys.contains(k.key.as_str()) && src.contains("&spec.settings");
            let via_told = told_keys.contains(k.key.as_str()) && src.contains("match roles_key");
            let via_command = command_keys.contains(k.key.as_str()) && src.contains("fields_key");
            let via_answers = answer_keys.contains(k.key.as_str()) && src.contains("&u.open");
            let via_schedule =
                schedule_keys.contains(k.key.as_str()) && src.contains("spec.trigger.settings()");
            assert!(
                via_answers
                    || via_doers
                    || via_schedule
                    || via_delay
                    || via_condition
                    || via_told
                    || via_creators
                    || via_hand_in
                    || via_sign
                    || via_person
                    || via_record_rule
                    || via_command_set
                    || literal
                    || via_timer
                    || via_weight
                    || via_choices
                    || via_rule
                    || via_params
                    || via_shorten
                    || via_coded
                    || via_most
                    || via_stamp
                    || via_named
                    || via_spans
                    || via_roles
                    || via_effect
                    || via_form
                    || via_readers
                    || via_options
                    || via_listed
                    || via_repeated
                    || via_counting
                    || via_left_out
                    || via_command,
                "{} is declared with consumer {consumer}, which never reads it",
                k.key
            );
        }
    }
}

#[test]
fn reason_codes_are_declared_used_and_labelled() {
    let m = manifest::tutoring();
    let calls = [
        "Reason::new(",
        "PortError::refused(",
        "PortError::invalid(",
        "refused(",
        "invalid(",
    ];
    let mut used = BTreeSet::new();
    let mut all_src = String::new();
    for c in all_crates() {
        if c == "manifest" {
            continue;
        }
        let src = crate_src(&c);
        used.extend(literal_args(&src, &calls));
        all_src.push_str(&src);
    }
    // Constants for the commonest codes (kernel-api).
    used.extend(
        literal_args(&crate_src("kernel-api"), &[": &str = "])
            .into_iter()
            .filter(|s| s.contains('.')),
    );
    for code in &used {
        assert!(
            m.reason(code).is_some(),
            "reason code {code} is used but not declared in reasons.yaml"
        );
    }
    // Codes a blueprint gives its commands (`refused`), its guards, its record rules, its locks and its partial indexes are returned by the kernel for
    // them; a lock without its own code returns the default lock code.
    let mut from_blueprints: BTreeSet<&str> = BTreeSet::new();
    for b in &m.blueprints {
        for c in b.commands.values() {
            from_blueprints.extend(c.refused.as_deref());
            from_blueprints.extend(c.guards.iter().map(|g| g.refused.as_str()));
            from_blueprints.extend(c.not_again.iter().map(|p| p.refused.as_str()));
            from_blueprints.extend(c.honours.iter().map(|h| h.refused.as_str()));
        }
        for l in &b.locks {
            from_blueprints.insert(l.refused.as_deref().unwrap_or(manifest::LOCKED));
        }
        from_blueprints.extend(b.rules.iter().map(|r| r.refused.as_str()));
        from_blueprints.extend(b.conflicts.iter().map(|c| c.refused.as_str()));
        from_blueprints.extend(b.shorten.iter().map(|sh| sh.refused.as_str()));
        from_blueprints.extend(b.coded.iter().map(|c| c.refused.as_str()));
        from_blueprints.extend(b.at_most.iter().map(|a| a.refused.as_str()));
        from_blueprints.extend(b.unique_contacts.iter().map(|u| u.refused.as_str()));
        from_blueprints.extend(b.import.iter().map(|i| i.refused.as_str()));
        // Someone still expected at a session is not archived (kernel `leaving`).
        let status = b.access.iter().filter_map(|a| a.person_status.as_ref());
        from_blueprints.extend(status.flat_map(|p| p.open.iter().map(|o| o.refused.as_str())));
        // A partial unique index answers its own code when the database refuses a write (`TenantTx::write`).
        from_blueprints.extend(b.indexes.iter().filter_map(|i| i.refused.as_deref()));
    }
    for r in &m.reasons {
        assert!(
            all_src.contains(&format!("\"{}\"", r.code))
                || from_blueprints.contains(r.code.as_str()),
            "reason {} is declared but no code returns it",
            r.code
        );
        assert!(
            m.labels.contains_key(&r.label()),
            "reason {} has no label",
            r.code
        );
    }
    assert!(
        used.len() >= 40,
        "the scan found too few codes: {}",
        used.len()
    );
}
