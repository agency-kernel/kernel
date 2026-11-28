//! The SQL lint catches each hazard it exists for, and passes the shapes the kernel builds.
use std::collections::BTreeSet;

use kernel::guardrails::lint::{Rule, lint, lint_tokens};

fn tenant() -> BTreeSet<String> {
    ["occurrences", "org_closure"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn rules(sql: &str) -> Vec<Rule> {
    let mut r: Vec<Rule> = lint(sql, &tenant()).into_iter().map(|v| v.rule).collect();
    r.sort();
    r.dedup();
    r
}

#[test]
fn missing_tenant_predicate_is_caught() {
    use Rule::MissingTenantPredicate as M;
    let bad = [
        "SELECT * FROM occurrences WHERE id = $1",
        "SELECT * FROM occurrences",
        "SELECT * FROM occurrences WHERE tenant_id = tenant_id",
        "SELECT * FROM occurrences WHERE tenant_id = '00000000-0000-0000-0000-000000000000'",
        "SELECT * FROM occurrences WHERE tenant_id = $1 OR id = $2",
        "SELECT * FROM occurrences o JOIN org_closure c ON c.descendant = o.site_id WHERE o.tenant_id = $1",
        "SELECT * FROM occurrences o WHERE o.tenant_id = $1 AND o.site_id IN (SELECT descendant FROM org_closure)",
        "SELECT id FROM occurrences WHERE tenant_id = $1 UNION SELECT id FROM occurrences",
        "WITH x AS (SELECT * FROM occurrences) SELECT * FROM x",
        "UPDATE occurrences SET title = $2 WHERE id = $1",
        "DELETE FROM occurrences WHERE id = $1",
        "INSERT INTO occurrences (id, title) VALUES ($1, $2)",
        "INSERT INTO occurrences (tenant_id, id) VALUES ('x', $1)",
        "INSERT INTO occurrences (tenant_id, id) SELECT tenant_id, id FROM occurrences WHERE tenant_id = $1",
        "SELECT * FROM public.occurrences WHERE id = $1",
        // Only `$1` is checked against the transaction's tenant at run time; another parameter could carry any id.
        "SELECT * FROM occurrences WHERE tenant_id = $2",
        "SELECT * FROM occurrences WHERE id = $1 AND tenant_id = $2",
        "UPDATE occurrences SET title = $1 WHERE tenant_id = $2",
        "DELETE FROM occurrences WHERE tenant_id = $3",
        "INSERT INTO occurrences (tenant_id, id) VALUES ($2, $1)",
        "SELECT * FROM occurrences o JOIN org_closure c ON c.descendant = o.site_id WHERE o.tenant_id = $1 AND c.tenant_id = $2",
    ];
    for s in bad {
        assert!(rules(s).contains(&M), "{s} => {:?}", rules(s));
    }
    let good = [
        "SELECT * FROM occurrences WHERE tenant_id = $1 AND id = $2",
        "SELECT * FROM occurrences WHERE id = $2 AND (tenant_id = $1)",
        "SELECT * FROM occurrences o JOIN org_closure c ON c.descendant = o.site_id WHERE o.tenant_id = $1 AND c.tenant_id = $1",
        "SELECT * FROM occurrences WHERE tenant_id = $1 AND site_id IN (SELECT descendant FROM org_closure WHERE tenant_id = $1)",
        "UPDATE occurrences SET title = $2 WHERE tenant_id = $1 AND id = $3",
        "DELETE FROM occurrences WHERE tenant_id = $1 AND id = $2",
        "INSERT INTO occurrences (tenant_id, id) VALUES ($1, $2)",
        "SELECT id, placement FROM tenants",
    ];
    for s in good {
        assert!(rules(s).is_empty(), "{s} => {:?}", lint(s, &tenant()));
    }
}

#[test]
fn session_settings_are_caught() {
    for s in [
        "SET search_path = x",
        "SET SESSION app.tenant_id = 'x'",
        "select 1; set app.tenant_id = 'x'",
        "DO $$ BEGIN SET search_path = x; END $$",
    ] {
        assert!(
            rules(s).contains(&Rule::SetWithoutLocal),
            "{s} => {:?}",
            rules(s)
        );
    }
    for s in [
        "SELECT set_config('app.tenant_id', $1, false)",
        "SELECT set_config('app.tenant_id', $1, $2)",
        "SELECT set_config('app.tenant_id', $1)",
        "SELECT SET_CONFIG('search_path', 'x', FALSE)",
        "CREATE FUNCTION f() RETURNS void LANGUAGE sql AS $$ SELECT set_config('a.b', 'x', false) $$",
    ] {
        assert!(
            lint_tokens(s)
                .iter()
                .any(|v| v.rule == Rule::SessionSetConfig),
            "{s}"
        );
    }
    for s in [
        "SET LOCAL search_path = x",
        "SELECT set_config('app.tenant_id', $1, true), set_config('search_path', $2, true)",
        "SELECT set_config('app.tenant_at', extract(epoch FROM now())::text, true)",
        "UPDATE occurrences SET title = $2 WHERE tenant_id = $1",
    ] {
        assert!(lint_tokens(s).is_empty(), "{s} => {:?}", lint_tokens(s));
    }
}

#[test]
fn unhandled_statements_fail_closed() {
    assert!(rules("TRUNCATE occurrences").contains(&Rule::Unchecked));
    assert!(rules("SELEC broken").contains(&Rule::Unchecked));
    assert!(rules("TRUNCATE tenants").is_empty());
}
