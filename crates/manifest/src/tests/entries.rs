//! A message in one file (`crate::entries`): it is exactly the automation, template and texts it stands for.
use super::*;

const PAIR: &str = "packs/tutoring/messaging.d/pair_matched.yaml";
const SEND: &str = "    channels: [in_app]\n";

/// What an older pack said in four files; the lock of its first version pins the same rule.
#[test]
fn a_message_in_one_file_is_the_rule_it_stands_for() {
    let m = tutoring();
    let a = m
        .automations
        .automations
        .iter()
        .find(|a| a.id == "pair_matched");
    assert_eq!(a.unwrap().fingerprint(), "5f795c1f46dad5eb");
    let t = m.template("message.pair.matched").unwrap();
    let want = [
        ("help_link", VarType::Text),
        ("pupil_name", VarType::Text),
        ("starts_on", VarType::Date),
        ("tutor_name", VarType::Text),
    ];
    let got: Vec<_> = t.variables.iter().map(|(v, t)| (v.as_str(), *t)).collect();
    assert_eq!(got, want);
    let name = |l| m.label_in(t.label.as_deref().unwrap(), Some(l));
    assert_eq!(name("fr"), Some("Nouveau binôme tuteur et élève"));
    assert_eq!(name("en"), Some("New tutor and pupil"));
}

/// A second message to other people takes from `each` only what its own words use, and is off until an agency asks.
#[test]
fn a_copy_takes_what_its_words_use() {
    let copy = "  - id: copy\n    to: [tutor]\n    offered: [email]\n    text: { en: \"With {pupil_name}\", fr: \"Avec {pupil_name}\" }\nsend:\n";
    let copy = copy.trim_end_matches("send:\n");
    let m = tutoring_with(PAIR, "send:\n", &format!("send:\n{copy}")).unwrap();
    let steps = m.flow_steps();
    let s = steps.iter().find(|s| s.step() == "v1.copy").unwrap().notify;
    let vars: Vec<_> = s
        .names
        .keys()
        .chain(s.payload.keys())
        .chain(s.settings.keys())
        .collect();
    assert_eq!(vars, ["pupil_name"], "a VARIABLE its words do not use");
    assert_eq!(
        (s.channel.as_str(), &s.offered),
        ("email", &vec!["email".to_string()])
    );
    let t = m.template("message.pair_matched.copy").unwrap();
    assert_eq!(t.variables.len(), 1);
    assert_eq!(
        m.label_in(t.label.as_deref().unwrap(), Some("en")),
        Some("A pair is made")
    );
}

#[test]
fn a_message_file_says_what_is_wrong_with_it() {
    for (from, to, needle) in [
        (
            "id: pair_matched",
            "id: pair_made",
            "message pair_made is in pair_made.yaml",
        ),
        ("format: message/1", "format: message/2", "format message/2"),
        (
            "[family_in_app, tutor]",
            "[family_in_app, tutors]",
            "engagement has no audience tutors",
        ),
        (
            SEND,
            "    offered: [email]\n",
            "email would reach beneficiary_id beside their guardians",
        ),
        (
            SEND,
            "    channels: [in_app, sms]\n",
            "sms would reach beneficiary_id beside their guardians",
        ),
        (SEND, "", "it goes out on no channel"),
        (
            SEND,
            "    offered: [in_app]\n    required: true\n",
            "is always sent, and every channel of it is only offered",
        ),
        (
            "Help: {help_link}",
            "Help: {nobody}",
            "nothing gives {nobody}",
        ),
        (
            "  payload: { starts_on: starts_on }",
            "  payload: { starts_on: nope }",
            "nope gives no variable",
        ),
        (
            "  payload: { starts_on: starts_on }",
            "  payload: { starts_on: starts_on, pupil_name: title }",
            "pupil_name is given twice",
        ),
        (
            "  purpose: session_updates",
            "  purpose: session_updates\n  channel: sms",
            "channel is not set in `step` or `each`",
        ),
        (
            "  purpose: session_updates",
            "  purpose: session_updates\n  to: provider_id",
            "to is not set in `step` or `each`",
        ),
        (
            "rule:\n",
            "rule:\n  version: 2\n",
            "rule: version is not set there",
        ),
        ("rule:\n", "rule:\n  whenn: x\n", "unknown field `whenn`"),
        (
            "template: message.pair.matched",
            "template: message.series.planned",
            "template message.series.planned is declared twice",
        ),
        ("      en: \"", "      de: \"", "has no text in English"),
        (
            "fr: \"Un binôme",
            "francais: \"Un binôme",
            "francais is no language",
        ),
    ] {
        refused(PAIR, from, to, needle);
    }
    refused(
        "packs/tutoring/messaging.yaml",
        "  engagement:\n",
        "  engagement:\n    neighbours: [{ field: referent_id }]\n",
        "audience neighbours of engagement is used by no message",
    );
    refused(
        OCC,
        "channel: in_app",
        "channel: in_app\n        offered: [email]",
        "channel email is offered and is no other channel of the step",
    );
    // A step that writes to the record's own address has nobody who could ask for it, required or not.
    let e = tutoring_with_all(&[
        (
            "packs/tutoring/automations.yaml",
            "    when: \"record.kind == 'online'\"\n    actions:\n      - notify:\n          id: tell\n          to: actor_id\n          address: email\n",
            "    when: \"record.kind == 'online'\"\n    actions:\n      - notify:\n          id: tell\n          to: actor_id\n          address: email\n          offered: [email]\n",
        ),
        (
            "packs/tutoring/messaging.yaml",
            "label: message_name.invitation.online\n    required: true\n",
            "label: message_name.invitation.online\n",
        ),
    ])
    .expect_err("no refusal: an ADDRESS step only offered");
    let needle = "template message.invitation.online is always sent, and every channel of it is only offered";
    assert!(e.to_string().contains(needle), "{e}");
}

/// The rule changes: the version in use has the file's name, the one it replaces stays beside it, without words.
#[test]
fn an_older_version_stays_beside_the_one_in_use() {
    let mut src = crate::tutoring_sources();
    let text = src.files.iter().find(|(p, _)| *p == PAIR).unwrap().1;
    let (head, _) = text.split_once("    name: {").unwrap();
    let old: String = head
        .lines()
        .filter(|l| !l.starts_with("name:"))
        .map(|l| format!("{l}\n"))
        .collect();
    let new = text
        .replace("version: 1", "version: 2")
        .replace("168h", "24h");
    for f in &mut src.files {
        if f.0 == PAIR {
            f.1 = &new;
        }
    }
    src.files
        .push(("packs/tutoring/messaging.d/pair_matched.v1.yaml", &old));
    let m = Manifest::from_sources(&src).unwrap();
    assert_eq!(
        m.automations
            .automations
            .iter()
            .filter(|a| a.id == "pair_matched")
            .count(),
        2
    );
    let missing = check_automation_lock(&m, &lock_text()).unwrap();
    assert_eq!(
        missing.len(),
        1,
        "only the new version is not locked: {missing:?}"
    );
    assert!(missing[0].starts_with("pair_matched 2 "));
}

/// The same words in two messages are written once, in whichever file: `a_first` is read before the one it names.
#[test]
fn a_message_may_have_the_words_of_another_file() {
    let mut src = crate::tutoring_sources();
    let text = src.files.iter().find(|(p, _)| *p == PAIR).unwrap().1;
    let (head, _) = text.split_once("    name: {").unwrap();
    let first = head.replace("id: pair_matched", "id: a_first");
    src.files
        .insert(0, ("packs/tutoring/messaging.d/a_first.yaml", &first));
    let m = Manifest::from_sources(&src).unwrap();
    let steps = m.flow_steps();
    let of = |flow: &str| {
        steps
            .iter()
            .find(|s| s.flow() == flow)
            .unwrap()
            .notify
            .clone()
    };
    assert_eq!(of("automation.a_first"), of("automation.pair_matched"));
}
