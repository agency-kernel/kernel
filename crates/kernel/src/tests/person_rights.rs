//! `access.person_rights` (k-tutor-creates-pupil): nobody gives themself a right, judged on the row as the write
//! leaves it (`self_edit::own_right`). The HTTP tests hold the create, the edit and the link; a change of kind is held
//! here, as the tutoring pack also locks a linked record's kind.
use kernel_api::{ActorId, Record, RequestCtx, TenantId, Value};
use uuid::Uuid;

use crate::KernelError;
use crate::catalog::Catalog;
use crate::self_edit::own_right;

fn row(pairs: &[(&str, Value)]) -> Record {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn code(r: Result<(), KernelError>) -> String {
    match r {
        Ok(()) => "ok".into(),
        Err(KernelError::Refused(r)) => r.code.to_string(),
        Err(e) => format!("{e:?}"),
    }
}

#[test]
fn a_right_is_never_the_callers_own_doing() {
    let cat = Catalog::from_manifest(manifest::tutoring());
    let t = cat.table("individuals").expect("individuals");
    let ps = t.person_status.as_ref().expect("person_status");
    let me = Uuid::new_v4();
    let ctx = RequestCtx::user(TenantId(Uuid::nil()), ActorId(me));
    let mine = |kind: &str, on: bool| {
        row(&[
            (ps.by, Value::Uuid(me)),
            (ps.kind, Value::Text(kind.into())),
            ("adds_pupils", Value::Bool(on)),
        ])
    };
    let staff = mine("staff", true);
    let to_tutor = row(&[(ps.kind, Value::Text("tutor".into()))]);
    assert_eq!(
        code(own_right(t, &ctx, Some(&staff), &to_tutor)),
        "field.own_right",
        "A RECORD WITH THE RIGHT, TURNED INTO ANOTHER KIND BY ITS PERSON"
    );
    let other = row(&[("first_name", Value::Text("Mia".into()))]);
    assert_eq!(
        code(own_right(t, &ctx, Some(&staff), &other)),
        "ok",
        "an edit that leaves the right"
    );
    let off = row(&[("adds_pupils", Value::Bool(false))]);
    assert_eq!(
        code(own_right(t, &ctx, Some(&staff), &off)),
        "ok",
        "the right turned off"
    );
    let theirs = mine("tutor", false);
    let on = row(&[("adds_pupils", Value::Bool(true))]);
    assert_eq!(
        code(own_right(t, &ctx, Some(&theirs), &on)),
        "field.own_right",
        "their own right set"
    );
    let someone = row(&[
        (ps.by, Value::Uuid(Uuid::new_v4())),
        ("adds_pupils", Value::Bool(true)),
    ]);
    assert_eq!(
        code(own_right(t, &ctx, None, &someone)),
        "ok",
        "staff give the right to someone else"
    );
}
