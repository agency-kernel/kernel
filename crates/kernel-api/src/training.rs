//! People enrolled on an outside training platform (ADR 044). They go out with the least the platform needs to write
//! to them; what comes back is one signed message, "completed", through the entry of `inbound`.
use std::future::Future;

use crate::{PortResult, RequestCtx, Uuid};

/// One person to enrol.
#[derive(Clone, PartialEq, Eq)]
pub struct Trainee {
    /// The person's key on the platform: made for this enrolment alone, so it names no one here. The message that
    /// says they completed carries it.
    pub key: Uuid,
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    /// The modes they teach in: each has its group on the platform.
    pub modes: Vec<String>,
}

/// Its values are personal: none reaches a log or an error.
impl std::fmt::Debug for Trainee {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Trainee({}, {:?})", self.key, self.modes)
    }
}

/// The agency's training platform. Both may be repeated: the result is the same.
pub trait Training: Send + Sync {
    /// Enrols the person in the groups of their modes, and takes them out of the agency's other groups.
    /// `training.no_group`: none of their modes has one, and nothing is changed. A caller that had enrolled them
    /// before withdraws them.
    fn enrol(
        &self,
        ctx: &RequestCtx,
        person: &Trainee,
    ) -> impl Future<Output = PortResult<()>> + Send;

    /// Removes the person; a key the platform does not have is removed already. It works with enrolment switched off.
    fn withdraw(&self, ctx: &RequestCtx, key: Uuid) -> impl Future<Output = PortResult<()>> + Send;
}
