// Broken on purpose: read by crates/fitness/tests (never compiled). A comment naming tutor is not reported.
fn decide(p: &Principal, r: &Record) -> bool {
    if p.role == "coordinator" {
        return true;
    }
    if r.status != "planned" {
        return false;
    }
    let kind = "Occurrence";
    let who = "provider";
    let sql = "SELECT actor_id FROM memberships WHERE tenant_id = $1";
    matches!(p.entity_type.as_str(), "Report") || p.roles.contains(&"some_future_role")
}

#[cfg(test)]
mod tests {
    fn t() {
        assert_eq!(super::state(), "cancelled");
    }
}
