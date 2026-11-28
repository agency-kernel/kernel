// Broken on purpose: read by crates/fitness/tests (never compiled).
const MAX_PAGE: u32 = 200;

pub struct Report {
    pub id: Uuid,
    pub body: serde_json::Value,
    pub extra: Option<Json>,
}

async fn of_series(r: &R, s: Uuid) -> Vec<Occurrence> {
    let q = ListQuery::default().filter("series_id", Op::Eq, s).limit(500);
    let one = ListQuery::default().limit(1);
    let sql = "SELECT id FROM t WHERE tenant_id = $1 LIMIT 20";
    let page = n.clamp(1, 200);
    rows.iter().take(50).collect()
}
