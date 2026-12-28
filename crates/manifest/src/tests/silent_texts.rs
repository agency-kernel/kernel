//! Message texts nothing sends are listed, each with what it waits for.

use std::collections::BTreeSet;

use crate::tutoring;

/// Every message text is sent by a step, or is listed in docs/messaging.md with what it waits for. A text that gets its
/// step leaves the list; a new one nothing sends is noticed here, not by the person who never hears.
#[test]
fn every_message_text_is_sent_or_says_what_it_waits_for() {
    let m = tutoring();
    let steps = m.flow_steps();
    let sent: BTreeSet<&str> = steps.iter().map(|s| s.notify.template.as_str()).collect();
    let texts = m.messaging.templates.iter().map(|t| t.key.as_str());
    let silent: BTreeSet<&str> = texts.filter(|t| !sent.contains(t)).collect();
    let doc = include_str!("../../../../docs/messaging.md");
    let (_, table) = doc.split_once("## Texts no step sends\n").unwrap();
    let table = table.split("\n## ").next().unwrap();
    let rows = table.lines().filter_map(|l| l.strip_prefix("| `message."));
    let mut listed = BTreeSet::new();
    for row in rows {
        let (key, waits) = row.split_once("` | ").unwrap();
        assert!(waits.len() > 5, "{key} does not say what it waits for");
        let key = format!("message.{key}");
        // One replaced by another names a text that is sent.
        if let Some((_, by)) = waits.split_once("`message.") {
            let by = format!("message.{}", by.split('`').next().unwrap());
            assert!(sent.contains(by.as_str()), "{key}: {by} IS NOT SENT either");
        }
        assert!(listed.insert(key), "listed twice: {row}");
    }
    let listed: BTreeSet<&str> = listed.iter().map(String::as_str).collect();
    let missing: Vec<_> = silent.difference(&listed).collect();
    assert!(missing.is_empty(), "NOTHING SENDS: {missing:?}");
    let stale: Vec<_> = listed.difference(&silent).collect();
    assert!(stale.is_empty(), "listed, yet SENT OR GONE: {stale:?}");
}
