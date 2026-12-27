//! The session assistant's context (f-ai-assistant, part 1): what a person in a session's call may tell the AI about
//! that session, and nothing more.
//!
//! - **Who may ask.** A person in the call under the join rules (crate::join), always as themself, holding a way
//!   `video.assistant.ways` lists (by default none; the pack lists the provider and the organiser), in a session that
//!   is live. Anyone else gets the answer an unknown session gets (`NotFound`), at any time.
//! - **What is told.** Only the fields `video.assistant.context` lists, and of those only a closed choice (a text field
//!   with options: the kind, the delivery mode) or a time. Any other listed field (a title, a person, a free text, a
//!   reference) is left out: its value could name a pupil. So is a field the blueprint marks internal, of any type.
//!   Each is sent as `field: value`, the option's value or the time in RFC 3339 in UTC (the AI is told so: the
//!   session's own zone is a free text, never told).
use kernel_api::{
    ConfigKey, PortError, PortResult, RecordId, Records, RequestCtx, Settings, Value,
};
use manifest::FieldType;

use crate::derived::Derivation;
use crate::join::Joiner;

const WAYS: ConfigKey = ConfigKey("video.assistant.ways");
const CONTEXT: ConfigKey = ConfigKey("video.assistant.context");

impl<R: Records, S: Settings> Derivation<R, S> {
    /// The session's facts the person signed in behind `ctx` may give the assistant about `occurrence`, as
    /// `field: value` lines in the order `video.assistant.context` lists them. See the module doc.
    pub async fn assistant_context(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        who: &Joiner,
    ) -> PortResult<Vec<String>> {
        let seat = self.seated(ctx, occurrence, who).await?;
        if !seat.granted(&self.settings.setting(ctx, WAYS).await?) || !self.live(&seat.o)? {
            return Err(PortError::NotFound);
        }
        let listed = self.settings.setting(ctx, CONTEXT).await?;
        let mut lines = Vec::new();
        for name in listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            if let Some(v) = told(&self.blueprint, name, seat.o.get(name)) {
                lines.push(format!("{name}: {v}"));
            }
        }
        Ok(lines)
    }
}

/// The value of field `name` as the assistant may read it: a closed choice or a time, else nothing. A field the
/// blueprint marks internal is never told: an organiser's seat reads the session as the flow principal, unmasked.
fn told(b: &manifest::Blueprint, name: &str, v: Option<&Value>) -> Option<String> {
    if b.access
        .as_ref()
        .is_some_and(|a| a.internal.iter().any(|n| n == name))
    {
        return None;
    }
    let f = b.field(name)?;
    match (f.ty, v?) {
        (FieldType::Text, Value::Text(t)) if f.ref_to.is_none() && f.rules.options.contains(t) => {
            Some(t.clone())
        }
        (FieldType::Timestamp, Value::Time(t)) => Some(t.to_rfc3339()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blueprint() -> manifest::Blueprint {
        serde_json::from_value(serde_json::json!({
            "format": "blueprint/1", "entity": "occurrence", "table": "occurrences", "label": "x",
            "fields": [
                { "name": "id", "type": "uuid", "label": "x" },
                { "name": "title", "type": "text", "label": "x" },
                { "name": "kind", "type": "text", "label": "x", "rules": { "options": ["tutorial", "meeting"] } },
                { "name": "starts_at", "type": "timestamp", "label": "x" },
                { "name": "beneficiary_id", "type": "uuid", "label": "x" },
                { "name": "level", "type": "text", "label": "x", "ref": "level", "rules": { "options": ["a", "b"] } },
                { "name": "notes", "type": "json", "label": "x" },
                { "name": "review", "type": "text", "label": "x", "rules": { "options": ["flagged", "fine"] } },
                { "name": "reviewed_at", "type": "timestamp", "label": "x" },
            ],
            "access": { "entity_type": "Occurrence", "attrs": {}, "internal": ["review", "reviewed_at"] },
        }))
        .expect("blueprint")
    }

    #[test]
    fn only_a_closed_choice_or_a_time_is_told() {
        let b = blueprint();
        let at = chrono::DateTime::parse_from_rfc3339("2027-02-01T16:00:00Z")
            .unwrap()
            .to_utc();
        assert_eq!(
            told(&b, "kind", Some(&Value::Text("tutorial".into()))).as_deref(),
            Some("tutorial")
        );
        assert_eq!(
            told(&b, "starts_at", Some(&Value::Time(at))).as_deref(),
            Some("2027-02-01T16:00:00+00:00")
        );
        for (name, v) in [
            ("title", Value::Text("Maths with Lea Martin".into())),
            ("kind", Value::Text("not an option".into())),
            ("beneficiary_id", Value::Uuid(kernel_api::Uuid::nil())),
            ("notes", Value::Json(serde_json::json!({ "said": "Lea" }))),
            ("missing", Value::Text("x".into())),
            ("level", Value::Text("a".into())),
        ] {
            assert_eq!(
                told(&b, name, Some(&v)),
                None,
                "A FIELD THAT COULD NAME A PUPIL IS TOLD: {name}"
            );
        }
        // a closed choice and a time, each of a type told, but masked by the blueprint: never told
        for (name, v) in [
            ("review", Value::Text("flagged".into())),
            ("reviewed_at", Value::Time(at)),
        ] {
            assert_eq!(
                told(&b, name, Some(&v)),
                None,
                "AN INTERNAL FIELD IS TOLD: {name}"
            );
        }
    }
}
