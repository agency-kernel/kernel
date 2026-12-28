//! The session assistant's context (f-ai-assistant, part 1): what a person in a session's call may tell the AI about
//! that session, and nothing more.
//!
//! - **Who may ask.** A person in the call under the join rules (crate::join), always as themself, holding a way
//!   `video.assistant.ways` lists (by default none; the pack lists the provider and the organiser), in a session that
//!   is live. Anyone else gets the answer an unknown session gets (`NotFound`), at any time.
//! - **What is told.** Only the fields `video.assistant.context` lists, and of those only a closed choice (a text field
//!   with options: the kind, the delivery mode) whose value `video.assistant.allowed` lists as `<field>.<value>`, or a
//!   time. A choice from a closed list can still say something about a pupil (an absence's reason: `illness`), so the
//!   agency names each value it lets the AI read, none by default (the owner's choice, 28 Dec); a value it does not
//!   name leaves the field out. Any other listed field (a title, a person, a free text, a reference) is left out: its
//!   value could name a pupil. So is a field the blueprint marks internal, of any type.
//!   Each is sent as `field: value`, the option's value or the time in RFC 3339 in the agency's zone
//!   (`tenant.time_zone`, with its offset from UTC), and when a time is told, a first line `time_zone: <zone>` names
//!   that zone (the owner's choice, 27 Dec: the AI reads the agency's clock). The zone is the agency's setting, not
//!   the session's: the session's own zone is a free text, never told.
use chrono_tz::Tz;
use kernel_api::{
    ConfigKey, PortError, PortResult, RecordId, Records, RequestCtx, Settings, Value, settings,
};
use manifest::FieldType;

use crate::derived::Derivation;
use crate::join::Joiner;

pub(crate) const WAYS: ConfigKey = ConfigKey("video.assistant.ways");
const CONTEXT: ConfigKey = ConfigKey("video.assistant.context");
const ALLOWED: ConfigKey = ConfigKey("video.assistant.allowed");
const ZONE: ConfigKey = ConfigKey("tenant.time_zone");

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
        let allowed: Vec<String> = self
            .settings
            .setting(ctx, ALLOWED)
            .await?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let zone = settings::text(&self.settings, ctx, ZONE).await?;
        // a stored zone is checked when written (config.unknown_time_zone): one that does not parse is the platform's
        // fault, and its value is not echoed to the tutor
        let tz: Tz = zone
            .parse()
            .map_err(|_| PortError::Internal("config tenant.time_zone: not a time zone".into()))?;
        let names = listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str());
        Ok(facts(
            &self.blueprint,
            names,
            |n| seat.o.get(n),
            &allowed,
            &zone,
            tz,
        ))
    }
}

/// The `field: value` lines of the fields `names` lists, as [`told`] reads them with the values `allowed` names, and
/// first, when a time is among them, `time_zone: <zone>`: the zone the times are in.
fn facts<'a>(
    b: &manifest::Blueprint,
    names: impl Iterator<Item = &'a str>,
    get: impl Fn(&str) -> Option<&'a Value>,
    allowed: &[String],
    zone: &str,
    tz: Tz,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut timed = false;
    for name in names {
        if let Some((v, time)) = told(b, name, get(name), allowed, tz) {
            timed |= time;
            lines.push(format!("{name}: {v}"));
        }
    }
    if timed {
        lines.insert(0, format!("time_zone: {zone}"));
    }
    lines
}

/// The value of field `name` as the assistant may read it, and whether it is a time: a closed choice whose value
/// `allowed` names (`<field>.<value>`), or a time in `tz`, else nothing. A field the blueprint marks internal is never
/// told: an organiser's seat reads the session as the flow principal, unmasked.
fn told(
    b: &manifest::Blueprint,
    name: &str,
    v: Option<&Value>,
    allowed: &[String],
    tz: Tz,
) -> Option<(String, bool)> {
    if b.access
        .as_ref()
        .is_some_and(|a| a.internal.iter().any(|n| n == name))
    {
        return None;
    }
    let f = b.field(name)?;
    match (f.ty, v?) {
        (FieldType::Text, Value::Text(t))
            if f.ref_to.is_none()
                && f.rules.options.contains(t)
                && allowed
                    .iter()
                    .any(|a| a.split_once('.') == Some((name, t.as_str()))) =>
        {
            Some((t.clone(), false))
        }
        (FieldType::Timestamp, Value::Time(t)) => Some((t.with_timezone(&tz).to_rfc3339(), true)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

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
    fn the_zone_is_told_with_a_time_only() {
        let b = blueprint();
        let paris: Tz = "Europe/Paris".parse().unwrap();
        let kind = Value::Text("tutorial".into());
        let at = Value::Time(
            chrono::DateTime::parse_from_rfc3339("2027-07-01T16:00:00Z")
                .unwrap()
                .to_utc(),
        );
        let get = |n: &str| match n {
            "kind" => Some(&kind),
            "starts_at" => Some(&at),
            _ => None,
        };
        let allowed = ok(&["kind.tutorial"]);
        assert_eq!(
            facts(
                &b,
                ["kind", "starts_at"].into_iter(),
                get,
                &allowed,
                "Europe/Paris",
                paris
            ),
            [
                "time_zone: Europe/Paris",
                "kind: tutorial",
                "starts_at: 2027-07-01T18:00:00+02:00"
            ],
            "THE TIMES' ZONE IS NOT TOLD"
        );
        assert_eq!(
            facts(
                &b,
                ["kind"].into_iter(),
                get,
                &allowed,
                "Europe/Paris",
                paris
            ),
            ["kind: tutorial"],
            "A ZONE IS TOLD WITHOUT A TIME"
        );
    }

    #[test]
    fn only_a_closed_choice_or_a_time_is_told() {
        let b = blueprint();
        let at = chrono::DateTime::parse_from_rfc3339("2027-02-01T16:00:00Z")
            .unwrap()
            .to_utc();
        let paris: Tz = "Europe/Paris".parse().unwrap();
        // every value of every field allowed: what is still never told is never told for its type
        let all = ok(&[
            "kind.tutorial",
            "kind.meeting",
            "kind.not an option",
            "level.a",
            "title.Maths with Lea Martin",
            "review.flagged",
        ]);
        assert_eq!(
            told(
                &b,
                "kind",
                Some(&Value::Text("tutorial".into())),
                &all,
                paris
            ),
            Some(("tutorial".into(), false))
        );
        assert_eq!(
            told(&b, "starts_at", Some(&Value::Time(at)), &[], paris),
            Some(("2027-02-01T17:00:00+01:00".into(), true)),
            "A TIME IS NOT TOLD IN THE AGENCY'S ZONE"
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
                told(&b, name, Some(&v), &all, paris),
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
                told(&b, name, Some(&v), &all, paris),
                None,
                "AN INTERNAL FIELD IS TOLD: {name}"
            );
        }
    }

    #[test]
    fn a_closed_choice_is_told_only_when_its_value_is_allowed() {
        let b = blueprint();
        let paris: Tz = "Europe/Paris".parse().unwrap();
        let meeting = Value::Text("meeting".into());
        let allowed = ok(&["kind.tutorial", "delivery_mode.meeting", "kind"]);
        assert_eq!(
            told(&b, "kind", Some(&meeting), &allowed, paris),
            None,
            "A CLOSED CHOICE THE AGENCY DID NOT ALLOW IS TOLD"
        );
        assert_eq!(
            told(&b, "kind", Some(&meeting), &[], paris),
            None,
            "A CLOSED CHOICE IS TOLD WITH NOTHING ALLOWED"
        );
        assert_eq!(
            told(&b, "kind", Some(&meeting), &ok(&["kind.meeting"]), paris),
            Some(("meeting".into(), false))
        );
    }
}
