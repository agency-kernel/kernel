//! A school the agency suspended or closed takes no new session (k-session-planning-rights): a create, a series, an
//! extension, a move and a longer session are refused (`occurrence.site_closed`) while its profile is in another state
//! than its open one. What is planned there already stays, and is held, cancelled, shortened or edited where it stands;
//! time added to a session under way (`add_time`) is part of holding it. A site without a profile is
//! open. Read as the declared principal `calendar`, like the holidays: whoever plans may see no profile.
use kernel_api::{ListQuery, Op, PortError, PortResult, Records, TenantId, Uuid, Value, read};

use crate::holidays::{PROFILES, Reader};

const OPEN: &str = "active";

/// Refuses a session at `site` when the agency does not work there now.
pub(crate) async fn check(
    records: &impl Records,
    reader: Reader,
    tenant: TenantId,
    site: Uuid,
) -> PortResult<()> {
    let q = ListQuery::default()
        .filter("org_unit_id", Op::Eq, Value::Uuid(site))
        .limit(1);
    let rows = records.list(&reader(tenant), PROFILES, q).await?;
    match rows.first() {
        Some(p) if read::text(p, "status")? != OPEN => {
            Err(PortError::refused("occurrence.site_closed"))
        }
        _ => Ok(()),
    }
}
