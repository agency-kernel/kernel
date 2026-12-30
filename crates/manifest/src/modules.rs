//! Module dependency graph (gap 4). A tenant's enabled set is config; it is resolved when the pack is loaded (its
//! default set) and when a tenant publishes a new set (the kernel). Resolution refuses, in this order: a module that
//! is not declared, a missing dependency (a module that is off, or a capability the kernel does not offer), a
//! version outside the needed range, and a cycle. Each refusal is typed, so the kernel can answer it with a reason
//! code and its parameters.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::model::Manifest;

/// Why a module set does not resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleRefusal {
    /// `module` is not declared by the pack.
    Unknown { module: String },
    /// `module` needs `needs` (a module or a kernel capability), which is off or absent.
    MissingDependency { module: String, needs: String },
    /// `module` needs `needs` in `range`, but `found` is there.
    VersionConflict {
        module: String,
        needs: String,
        range: String,
        found: String,
    },
    /// The modules of `cycle` need each other (first and last are the same).
    Cycle { cycle: Vec<String> },
}

impl std::fmt::Display for ModuleRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown { module } => write!(f, "module {module} is not declared"),
            Self::MissingDependency { module, needs } => {
                write!(f, "module {module} needs {needs}, which is not on")
            }
            Self::VersionConflict {
                module,
                needs,
                range,
                found,
            } => write!(f, "module {module} needs {needs} {range}, found {found}"),
            Self::Cycle { cycle } => write!(f, "modules need each other: {}", cycle.join(" > ")),
        }
    }
}

/// Does `version` satisfy `range`? An unparseable range or version satisfies nothing (load refuses both).
pub fn in_range(range: &str, version: &str) -> bool {
    match (
        semver::VersionReq::parse(range),
        semver::Version::parse(version),
    ) {
        (Ok(r), Ok(v)) => r.matches(&v),
        _ => false,
    }
}

/// Resolves `enabled` against the declared `modules` and the kernel's `capabilities` (name, version). Returns the
/// enabled modules with every dependency before its dependents.
pub fn resolve<'m>(
    modules: &'m [Module],
    enabled: &[String],
    capabilities: &[(&str, &str)],
) -> Result<Vec<&'m Module>, ModuleRefusal> {
    let mut on: BTreeMap<&str, &Module> = BTreeMap::new();
    for id in enabled {
        let m = modules
            .iter()
            .find(|m| &m.id == id)
            .ok_or_else(|| ModuleRefusal::Unknown { module: id.clone() })?;
        on.insert(&m.id, m);
    }
    for m in on.values() {
        for (cap, range) in &m.needs.capabilities {
            let found = capabilities
                .iter()
                .find(|(c, _)| c == cap)
                .map(|(_, v)| *v)
                .ok_or_else(|| ModuleRefusal::MissingDependency {
                    module: m.id.clone(),
                    needs: cap.clone(),
                })?;
            check_version(m, cap, range, found)?;
        }
        for (dep, range) in &m.needs.modules {
            let d = on
                .get(dep.as_str())
                .ok_or_else(|| ModuleRefusal::MissingDependency {
                    module: m.id.clone(),
                    needs: dep.clone(),
                })?;
            check_version(m, dep, range, &d.version)?;
        }
    }
    // Depth-first order; a module met again while still on the path closes a cycle.
    let mut order: Vec<&Module> = vec![];
    let mut done: BTreeSet<&str> = BTreeSet::new();
    for m in on.values() {
        let mut path = vec![];
        visit(m, &on, &mut path, &mut done, &mut order)?;
    }
    Ok(order)
}

fn check_version(m: &Module, needs: &str, range: &str, found: &str) -> Result<(), ModuleRefusal> {
    if in_range(range, found) {
        Ok(())
    } else {
        Err(ModuleRefusal::VersionConflict {
            module: m.id.clone(),
            needs: needs.to_string(),
            range: range.to_string(),
            found: found.to_string(),
        })
    }
}

fn visit<'m>(
    m: &'m Module,
    on: &BTreeMap<&str, &'m Module>,
    path: &mut Vec<&'m str>,
    done: &mut BTreeSet<&'m str>,
    order: &mut Vec<&'m Module>,
) -> Result<(), ModuleRefusal> {
    if done.contains(m.id.as_str()) {
        return Ok(());
    }
    if let Some(i) = path.iter().position(|p| *p == m.id) {
        let mut cycle: Vec<String> = path[i..].iter().map(|s| s.to_string()).collect();
        cycle.push(m.id.clone());
        return Err(ModuleRefusal::Cycle { cycle });
    }
    path.push(&m.id);
    for dep in m.needs.modules.keys() {
        if let Some(d) = on.get(dep.as_str()) {
            visit(d, on, path, done, order)?;
        }
    }
    path.pop();
    done.insert(&m.id);
    order.push(m);
    Ok(())
}

/// A module manifest (`packs/<pack>/modules/<id>.yaml`): what the module provides, what it needs, and the
/// blueprint commands its code runs (`bindings`), so that no module code names a pack's command.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub format: String,
    pub id: String,
    /// Semver of the module's contract.
    pub version: String,
    pub label: String,
    #[serde(default)]
    pub provides: Provides,
    #[serde(default)]
    pub needs: Needs,
    /// Slot (the module's own name for a command it runs) → the blueprint command bound to it.
    #[serde(default)]
    pub bindings: BTreeMap<String, Binding>,
}

/// Everything that disappears for a tenant when the module is off. Each item belongs to one module at most.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provides {
    /// Blueprint entities: their records, commands and generic routes.
    #[serde(default)]
    pub entities: Vec<String>,
    /// `entity.command`, every command of the provided entities.
    #[serde(default)]
    pub commands: Vec<String>,
    /// Routes the host mounts for the module (`crates/server/routes.yaml`).
    #[serde(default)]
    pub routes: Vec<RouteDecl>,
    #[serde(default)]
    pub config_keys: Vec<String>,
    #[serde(default)]
    pub reasons: Vec<String>,
    /// UI blocks (block catalogue ids) the module ships; the UI compiler prunes them when it is off.
    #[serde(default)]
    pub blocks: Vec<String>,
    /// Kinds of the timer jobs the module's code schedules: an exact kind, or a prefix ending in `.`. A due job of
    /// a module that is off for its tenant is kept, not run.
    #[serde(default)]
    pub jobs: Vec<String>,
    /// Checks the module's code runs on the commands of its entities that name them (ADR 047).
    #[serde(default)]
    pub checks: Vec<CheckDecl>,
    /// Entities whose every create and change the module's code judges (`kernel_api::write_check`), on every write
    /// path. While the module is on, a write of one of them with no check registered by the host is refused.
    #[serde(default)]
    pub write_checks: Vec<String>,
}

/// A module's command check: its name (`<module>.<check>`) and the declared principal (`automations.yaml`
/// `principals`) it reads as. It reads nothing else, and writes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckDecl {
    pub name: String,
    pub principal: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteDecl {
    pub method: String,
    pub path: String,
}

/// Dependencies, each with a semver range (`^1.2`, `>=1.0, <3`).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    /// Other modules, by id.
    #[serde(default)]
    pub modules: BTreeMap<String, String>,
    /// Kernel capabilities (`kernel_api::CAPABILITIES`).
    #[serde(default)]
    pub capabilities: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub entity: String,
    pub command: String,
}

impl Module {
    /// The blueprint command bound to `slot`.
    pub fn binding(&self, slot: &str) -> Option<&Binding> {
        self.bindings.get(slot)
    }
}

impl Manifest {
    pub fn module(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.id == id)
    }

    /// The module that provides blueprint `entity`, if any (none: a platform contract, always on).
    pub fn module_of_entity(&self, entity: &str) -> Option<&Module> {
        self.modules
            .iter()
            .find(|m| m.provides.entities.iter().any(|e| e == entity))
    }

    /// The module that provides the entity named `name`, by blueprint name or by table name (edges take either; the
    /// kernel's catalog is keyed by table).
    pub fn module_of_name(&self, name: &str) -> Option<&Module> {
        self.module_of_entity(name).or_else(|| {
            self.blueprint_for_table(name)
                .and_then(|b| self.module_of_entity(&b.entity))
        })
    }

    /// The module that provides the route `method path` (path as mounted, with `{param}` segments).
    pub fn module_of_route(&self, method: &str, path: &str) -> Option<&Module> {
        self.modules.iter().find(|m| {
            m.provides
                .routes
                .iter()
                .any(|r| r.method == method && r.path == path)
        })
    }

    /// The module that provides UI block `block`, if any.
    pub fn module_of_block(&self, block: &str) -> Option<&Module> {
        self.modules
            .iter()
            .find(|m| m.provides.blocks.iter().any(|b| b == block))
    }

    /// The module whose code runs timer jobs of `kind`: the one that declares that very kind, else a prefix of it ending
    /// in `.`.
    pub fn module_of_job(&self, kind: &str) -> Option<&Module> {
        let by = |fits: &dyn Fn(&str) -> bool| {
            let mut all = self.modules.iter();
            all.find(|m| m.provides.jobs.iter().any(|j| fits(j)))
        };
        by(&|j| j == kind).or_else(|| by(&|j| j.ends_with('.') && kind.starts_with(j)))
    }

    /// Resolves a module set against this pack's modules and the kernel's capabilities: dependencies first.
    pub fn resolve_modules(
        &self,
        enabled: &[String],
        capabilities: &[(&str, &str)],
    ) -> Result<Vec<&Module>, ModuleRefusal> {
        resolve(&self.modules, enabled, capabilities)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::{Module, Needs, Provides};

    fn module(id: &str, version: &str, needs: &[(&str, &str)], caps: &[(&str, &str)]) -> Module {
        Module {
            format: "module/1".into(),
            id: id.into(),
            version: version.into(),
            label: format!("module.{id}"),
            provides: Provides::default(),
            needs: Needs {
                modules: needs
                    .iter()
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .collect(),
                capabilities: caps
                    .iter()
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .collect(),
            },
            bindings: Default::default(),
        }
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    const CAPS: [(&str, &str); 2] = [("records", "1.4.0"), ("timers", "2.0.0")];

    #[test]
    fn every_refusal_and_the_order() {
        let ms = vec![
            module("a", "1.2.0", &[("b", "^1.0")], &[("records", "^1.2")]),
            module("b", "1.0.0", &[], &[("timers", ">=2")]),
            module("new_records", "1.0.0", &[], &[("records", "^2")]),
            module("no_video", "1.0.0", &[], &[("video_rooms", "^1")]),
            module("needs_b2", "1.0.0", &[("b", "^2")], &[]),
            module("c1", "1.0.0", &[("c2", "^1")], &[]),
            module("c2", "1.0.0", &[("c3", "^1")], &[]),
            module("c3", "1.0.0", &[("c1", "^1")], &[]),
        ];
        let order: Vec<&str> = resolve(&ms, &ids(&["a", "b"]), &CAPS)
            .unwrap()
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(order, ["b", "a"]);
        assert!(resolve(&ms, &[], &CAPS).unwrap().is_empty());
        let cases = [
            (
                vec!["a", "ghost"],
                ModuleRefusal::Unknown {
                    module: "ghost".into(),
                },
            ),
            (
                vec!["a"],
                ModuleRefusal::MissingDependency {
                    module: "a".into(),
                    needs: "b".into(),
                },
            ),
            (
                vec!["no_video"],
                ModuleRefusal::MissingDependency {
                    module: "no_video".into(),
                    needs: "video_rooms".into(),
                },
            ),
            (
                vec!["new_records"],
                ModuleRefusal::VersionConflict {
                    module: "new_records".into(),
                    needs: "records".into(),
                    range: "^2".into(),
                    found: "1.4.0".into(),
                },
            ),
            (
                vec!["b", "needs_b2"],
                ModuleRefusal::VersionConflict {
                    module: "needs_b2".into(),
                    needs: "b".into(),
                    range: "^2".into(),
                    found: "1.0.0".into(),
                },
            ),
            (
                vec!["c2", "c3", "c1"],
                ModuleRefusal::Cycle {
                    cycle: ids(&["c1", "c2", "c3", "c1"]),
                },
            ),
        ];
        for (set, want) in cases {
            assert_eq!(resolve(&ms, &ids(&set), &CAPS).err(), Some(want), "{set:?}");
        }
    }

    #[test]
    fn ranges() {
        assert!(in_range("^1.0", "1.9.3"));
        assert!(!in_range("^1.0", "2.0.0"));
        assert!(in_range(">=1.0, <3", "2.5.0"));
        assert!(!in_range("not a range", "1.0.0"));
        assert!(!in_range("^1", "one"));
    }
}
