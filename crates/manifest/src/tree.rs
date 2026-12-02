//! `tree:` of a blueprint: the records are the nodes of a kernel closure (the org tree). Checked at load so the
//! kernel can rely on it: a known closure, one node blueprint per closure, a parent field that is a uuid `ref` to
//! the same entity (which needs an access map: `ref` targets do), and a parent no plain update and no command can set
//! (moves are not a write the closure follows, so they are refused by construction; the kernel refuses any other
//! writer, `tree.parent_fixed`). A blueprint whose records are a closure's nodes (an access attribute on `id` answered
//! by the closure) and that declares no `tree` keeps its create closed: a node created without its closure rows would
//! be in nobody's scope.
use crate::validate::CLOSURES;
use crate::{Blueprint, FieldType, Manifest, ManifestError, err};

pub(crate) fn check(m: &Manifest, b: &Blueprint) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let Some(t) = &b.tree else {
        return untracked_nodes(b);
    };
    if !CLOSURES.contains(&t.closure.as_str()) {
        return Err(err(f, format!("tree: unknown closure {}", t.closure)));
    }
    if let Some(o) = m
        .blueprints
        .iter()
        .find(|o| o.entity != b.entity && o.tree.as_ref().is_some_and(|x| x.closure == t.closure))
    {
        return Err(err(
            f,
            format!(
                "tree: {} already holds the nodes of {}",
                o.entity, t.closure
            ),
        ));
    }
    match b.field(&t.parent) {
        Some(p) if p.ty == FieldType::Uuid && p.ref_to.as_deref() == Some(f) => {}
        _ => {
            return Err(err(
                f,
                format!("tree: {} must be a uuid field with `ref: {f}`", t.parent),
            ));
        }
    }
    // The parent is set at create only: a closed update list without it, and no command sets it.
    let update = b.update.as_ref().and_then(|u| u.fields.as_ref());
    match update {
        Some(fields) if !fields.contains(&t.parent) => {}
        _ => {
            return Err(err(
                f,
                format!(
                    "tree: `update.fields` must be declared and leave {} out",
                    t.parent
                ),
            ));
        }
    }
    if let Some((name, _)) = b
        .commands
        .iter()
        .find(|(_, c)| c.set.contains_key(&t.parent))
    {
        return Err(err(f, format!("tree: command {name} sets {}", t.parent)));
    }
    Ok(())
}

/// A blueprint without `tree` whose `id` is answered by a closure (its records are the closure's nodes) must keep its
/// create closed (`create: { fields: [] }`): only a `tree` keeps the closure in step with created nodes.
fn untracked_nodes(b: &Blueprint) -> Result<(), ManifestError> {
    let Some(closure) = b.access.as_ref().and_then(|a| {
        a.attrs
            .values()
            .find(|x| x.field == "id" && x.closure.is_some())
            .and_then(|x| x.closure.clone())
    }) else {
        return Ok(());
    };
    let closed = b
        .create
        .as_ref()
        .is_some_and(|c| !c.module_only && c.fields.as_ref().is_some_and(Vec::is_empty));
    if closed {
        Ok(())
    } else {
        Err(err(
            &b.entity,
            format!(
                "its records are the nodes of {closure}: declare `tree` or keep `create: {{ fields: [] }}`"
            ),
        ))
    }
}
