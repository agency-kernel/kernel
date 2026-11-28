//! ADR 027: the deploy workflow stays manual and off until the owner enables it. `deploy.yml` may only trigger on
//! `workflow_dispatch`, and every job that uses an `environment:` must be gated on `vars.DEPLOY_ENABLED == 'true'`
//! and on the `main` ref. Planted workflows prove each rule can fail.
use fitness::*;
use serde_yaml_ng::Value as Yaml;

fn problems(wf: &Yaml) -> Vec<String> {
    let mut out = vec![];
    // YAML 1.1 readers turn the key `on` into a boolean.
    let on = wf.get("on").or_else(|| wf.get(Yaml::Bool(true)));
    match on {
        Some(Yaml::Mapping(m)) => {
            for k in m.keys() {
                if k.as_str() != Some("workflow_dispatch") {
                    out.push(format!("trigger {k:?} is not workflow_dispatch"));
                }
            }
            if m.is_empty() {
                out.push("no workflow_dispatch trigger".into());
            }
        }
        _ => out.push("`on:` must be a map holding only workflow_dispatch".into()),
    }
    let jobs = wf.get("jobs").and_then(|j| j.as_mapping());
    for (name, job) in jobs.into_iter().flatten() {
        if job.get("environment").is_none() {
            continue;
        }
        let cond = job.get("if").and_then(|c| c.as_str()).unwrap_or("");
        for need in [
            "vars.DEPLOY_ENABLED == 'true'",
            "github.ref == 'refs/heads/main'",
        ] {
            if !cond.contains(need) {
                out.push(format!(
                    "job {:?} has an environment but its `if` lacks {need}",
                    name.as_str().unwrap_or("?")
                ));
            }
        }
    }
    out
}

fn parse(s: &str) -> Yaml {
    serde_yaml_ng::from_str(s).unwrap()
}

const GOOD: &str = "
on: { workflow_dispatch: }
jobs:
  build: { runs-on: x }
  dev:
    environment: dev
    if: vars.DEPLOY_ENABLED == 'true' && github.ref == 'refs/heads/main'
";

#[test]
fn deploy_workflow_is_manual_and_gated() {
    let p = problems(&yaml(&root().join(".github/workflows/deploy.yml")));
    assert!(p.is_empty(), "deploy.yml: {p:#?}");
}

#[test]
fn planted_cases_fail() {
    assert!(problems(&parse(GOOD)).is_empty());
    let push = GOOD.replace("{ workflow_dispatch: }", "{ workflow_dispatch: , push: }");
    assert_eq!(problems(&parse(&push)).len(), 1, "an extra trigger");
    let no_flag = GOOD.replace("vars.DEPLOY_ENABLED == 'true' && ", "");
    assert_eq!(problems(&parse(&no_flag)).len(), 1, "no DEPLOY_ENABLED");
    let no_main = GOOD.replace(" && github.ref == 'refs/heads/main'", "");
    assert_eq!(problems(&parse(&no_main)).len(), 1, "no main condition");
    let no_if = GOOD.replace(
        "    if: vars.DEPLOY_ENABLED == 'true' && github.ref == 'refs/heads/main'\n",
        "",
    );
    assert_eq!(problems(&parse(&no_if)).len(), 2, "no condition at all");
}
