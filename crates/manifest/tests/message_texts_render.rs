//! Every message a shipped pack declares renders with sample data, in every language: no placeholder is left, no
//! declared variable is unused by all of its texts, and it has a name staff can read (f-message-texts).
use kernel_api::messaging::{TextFormat, render};
use manifest::{Manifest, VarType, placeholders, tutoring};
use serde_json::{Map, Value, json};

fn sample(ty: VarType) -> Value {
    match ty {
        VarType::Int => json!(3),
        VarType::Bool => json!(true),
        VarType::Time => json!("2026-12-01T16:00:00Z"),
        VarType::Date => json!("2026-12-01"),
        VarType::Link => json!("https://app.example.test/#/x"),
        VarType::Text | VarType::Uuid => json!("Sample"),
    }
}

/// What is wrong with the pack's message texts, one line each.
fn problems(m: &Manifest) -> Vec<String> {
    let mut out = vec![];
    for t in &m.messaging.templates {
        let key = &t.key;
        let data: Map<String, Value> = (t.variables.iter())
            .map(|(k, ty)| (k.clone(), sample(*ty)))
            .collect();
        let data = Value::Object(data);
        let mut used = std::collections::BTreeSet::new();
        if t.label.is_none() {
            out.push(format!("{key}: no name"));
        }
        for (v, l) in
            (t.variants.iter()).flat_map(|v| m.languages().into_iter().map(move |l| (v, l)))
        {
            let text = m.label_in(&v.text, Some(l)).unwrap_or_default();
            used.extend(placeholders(text));
            let sent = render(text, &data, TextFormat::Plain);
            if sent.trim().is_empty() || sent.contains(['{', '}']) {
                out.push(format!("{key} {} {l}: not finished: {sent:?}", v.id));
            }
        }
        for v in t.variables.keys().filter(|v| !used.contains(*v)) {
            out.push(format!("{key}: no text uses {v}"));
        }
    }
    out
}

#[test]
fn every_message_renders_with_sample_data_in_every_language() {
    let m = tutoring();
    assert!(m.languages().len() > 1);
    assert_eq!(problems(m), Vec::<String>::new());
}

/// The check can fail: a variable nobody gives stays in the text.
#[test]
fn a_missing_variable_is_found() {
    let mut m = tutoring().clone();
    let t = &mut m.messaging.templates[0];
    let (key, var) = (t.key.clone(), t.variables.keys().next().unwrap().clone());
    t.variables.remove(&var);
    let found = problems(&m);
    assert!(
        found
            .iter()
            .any(|p| p.starts_with(&key) && p.contains(&var)),
        "{var} of {key} is missing and nothing says so: {found:?}"
    );
}

/// What a person cannot get in without is never switched off by an agency.
#[test]
fn sign_in_and_invitation_messages_are_required() {
    for t in &tutoring().messaging.templates {
        let must = [
            "message.account.",
            "message.identity.",
            "message.invitation.",
        ];
        let must = must.iter().any(|p| t.key.starts_with(p));
        assert_eq!(t.required, must, "{}", t.key);
    }
}
