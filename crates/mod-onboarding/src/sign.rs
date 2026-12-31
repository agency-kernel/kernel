//! A `sign` step (ADR 050): the person signs the commitments with their initials, and, in person, the place and
//! whether they give image rights. The signature is a new row of the step's signature entity, which nothing changes
//! afterwards; the step's date is set in the same unit of work, so neither is ever written without the other.
use kernel_api::{
    ConfigKey, NaiveDate, PortError, PortResult, Reason, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, Write, settings,
};
use manifest::StepKind;

use crate::{
    Dossier, Onboarding, Phase, STEP_DONE, STEP_KIND, STEP_LOCKED, SUBJECT_ONLY, internal, is_own,
};

/// Initials are 1 to 4 letters.
pub const INITIALS: &str = "onboarding.sign.initials";
/// Signed in person without a place.
pub const PLACE: &str = "onboarding.sign.place_required";
/// A place or image rights sent where the signing is not in person.
pub const NOT_IN_PERSON: &str = "onboarding.sign.not_in_person";

/// What the person writes when they sign.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signing {
    pub initials: String,
    pub place: Option<String>,
    pub image_rights: Option<bool>,
}

impl<R: Records, S: Settings> Onboarding<R, S> {
    /// The person signs step `step` of their journey on `on` and gets the new dossier. Only they do, never someone
    /// acting for them nor staff (`onboarding.subject_only`), and only once the step is open. The row and the date
    /// are written as the caller in one unit of work: the kernel judges both (the person's create on the signature
    /// entity, their own step command), and a refusal of either writes neither.
    pub async fn sign(
        &self,
        ctx: &RequestCtx,
        person: Uuid,
        step: &str,
        body: &Signing,
        on: NaiveDate,
    ) -> PortResult<Dossier> {
        let read = self.read(ctx, person).await?;
        let (j, raw, d) = self.of(&read)?;
        let unknown = || PortError::Invalid(Reason::new(crate::UNKNOWN_STEP).with("step", step));
        let decl = j.steps.iter().find(|s| s.id == step).ok_or_else(unknown)?;
        let state = d.steps.iter().find(|s| s.id == step).ok_or_else(unknown)?;
        let (StepKind::Sign, Some(sign)) = (decl.kind, &decl.sign) else {
            return Err(PortError::refused(STEP_KIND));
        };
        match state.phase {
            Phase::Completed => return Err(PortError::refused(STEP_DONE)),
            Phase::Locked => return Err(PortError::refused(STEP_LOCKED)),
            Phase::Available => {}
        }
        if !is_own(ctx, j, raw) {
            return Err(PortError::refused(SUBJECT_ONLY));
        }
        let initials = body.initials.trim();
        let letters = initials.chars().count();
        if !(1..=4).contains(&letters) || !initials.chars().all(char::is_alphabetic) {
            return Err(PortError::Invalid(Reason::new(INITIALS).with("max", 4)));
        }
        let place = body
            .place
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty());
        if sign.in_person && place.is_none() {
            return Err(PortError::Invalid(Reason::new(PLACE)));
        }
        if !sign.in_person && (body.place.is_some() || body.image_rights.is_some()) {
            return Err(PortError::Invalid(Reason::new(NOT_IN_PERSON)));
        }
        let version = settings::int(&self.settings, ctx, ConfigKey(sign.version.as_str())).await?;
        let row = Record::from([
            (sign.record.clone(), Value::Uuid(person)),
            ("person_id".into(), Value::Uuid(ctx.actor.0)),
            ("commitments_version".into(), Value::Int(version)),
            ("initials".into(), Value::Text(initials.to_string())),
            (
                "place".into(),
                place.map_or(Value::Null, |p| Value::Text(p.to_string())),
            ),
            (
                "image_rights".into(),
                body.image_rights.map_or(Value::Null, Value::Bool),
            ),
            ("signed_on".into(), Value::Date(on)),
        ]);
        let entity = self
            .man
            .blueprint(&sign.entity)
            .ok_or_else(|| internal(&format!("{} is not an entity", sign.entity)))?;
        let b = self.blueprint(j)?;
        let cmd = manifest::onboarding::step_command(b, &decl.done).map_err(|e| internal(&e))?;
        let mut fields = Record::from([(decl.done.clone(), Value::Date(on))]);
        if let Some(v) = raw.get("version") {
            fields.insert("version".into(), v.clone());
        }
        let writes = vec![
            Write::Create {
                entity: entity.table.clone(),
                fields: row,
            },
            Write::Command {
                entity: b.table.clone(),
                id: RecordId(person),
                command: cmd.to_string(),
                inputs: Record::new(),
                fields,
            },
        ];
        self.records.batch(ctx, writes).await?;
        self.dossier(ctx, person).await
    }
}
