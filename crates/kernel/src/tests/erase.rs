//! ADR 048, the door: a word of its own is planted in every text and json column of every table that can hold
//! someone, for two people of one agency and one of them in a second agency. Each word is written down as going or
//! staying from the pack's own files, never from what the door computed. One person is erased: exactly their words
//! that stay are left, and every other row is as it was.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kernel_api::{Cause, RequestCtx, TenantId};
use manifest::erase::{EraseBy, EraseDecl, EraseWay};
use manifest::{Blueprint, FieldType, InputDecl};
use tokio_postgres::Client;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::catalog::{SqlType, Table};
use crate::erase::{At, Holder, Person, Stepped, TABLES, What, page_sql, part_tables};
use crate::{Catalog, Kernel, StaticDirectory};

/// The schema of the agency that has its own.
const OWN: &str = "agency_a";
/// The start of every json value planted.
const TYPED: &str = "typed";

type Emptied = (String, Uuid, Vec<(String, serde_json::Value)>);

struct World {
    db: Client,
    c: Catalog,
    /// Words of the erased person that must still be there.
    stay: RefCell<BTreeSet<String>>,
    /// Rows that only lose fields: table, id, and each field with the value it must have.
    emptied: RefCell<Vec<Emptied>>,
}

struct Plant<'a> {
    w: &'a World,
    schema: &'static str,
    tenant: TenantId,
    who: &'static str,
    person: &'a Person,
}

/// Columns with a value of their own, as SQL.
type Fixed<'a> = &'a [(&'a str, &'a str)];

/// Closed values, and no holder of a lease.
const SENT: Fixed = &[("state", "'sent'"), ("lease_owner", "NULL")];
const WAITS: Fixed = &[("state", "'pending'"), ("lease_owner", "NULL")];
const UNKNOWN: Fixed = &[("state", "'unknown'"), ("lease_owner", "NULL")];
const SKIPPED: Fixed = &[("state", "'skipped'"), ("lease_owner", "NULL")];
const HELD: Fixed = &[("state", "'held'"), ("lease_owner", "NULL")];

fn blueprint(table: &str) -> &'static Blueprint {
    let mut all = manifest::tutoring().blueprints.iter();
    all.find(|b| b.table == table).expect("a table of the pack")
}

fn takes(w: &EraseWay) -> bool {
    w.delete || !w.clear.is_empty()
}

/// Text that somebody typed, or json: not a closed choice.
fn typed(i: &InputDecl) -> bool {
    match i.ty {
        FieldType::Text => i.options.is_empty() && i.choices.is_none(),
        t => t == FieldType::Json,
    }
}

impl Plant<'_> {
    /// One row of `t`; `stays` says which of its columns keep their word if this person is erased.
    async fn row(&self, t: &Table, f: Fixed<'_>, stays: &dyn Fn(&str) -> bool) -> Uuid {
        let id = match f.iter().find(|(c, _)| *c == "id") {
            Some((_, v)) => v.trim_matches('\'').parse().expect("id"),
            None => Uuid::new_v4(),
        };
        let (mut cols, mut vals) = (vec![], vec![]);
        for c in t.columns.iter().filter(|c| c.generated.is_none()) {
            let word = format!("{}:{}:{}:{id}", t.name, c.name, self.who);
            let v = match c.ty {
                _ if f.iter().any(|(n, _)| *n == c.name) => {
                    let given = f.iter().find(|(n, _)| *n == c.name);
                    given.expect("given").1.to_string()
                }
                _ if c.name == t.tenant_column => format!("'{}'", self.tenant.0),
                SqlType::Uuid if c.name == "id" => format!("'{id}'"),
                SqlType::Uuid => format!("'{}'", Uuid::new_v4()),
                // Shared with a role, a view is another matter.
                SqlType::Text if (t.name, c.name) == ("saved_views", "role") => "NULL".into(),
                SqlType::Text => format!("'{word}'"),
                // A reason is a code and what it says with it.
                SqlType::Jsonb if c.name == "reason" => format!("'{{\"params\": \"{word}\"}}'"),
                SqlType::Jsonb => format!("'{{\"{TYPED}\": \"{word}\"}}'"),
                SqlType::Timestamptz | SqlType::Date => "now()".into(),
                SqlType::Bool => "false".into(),
                SqlType::Bytea => format!("'{word}'::bytea"),
                SqlType::Int8 | SqlType::Numeric(_) => "1".into(),
            };
            if self.who == "gone" && v.contains(&word) && stays(c.name) {
                self.w.stay.borrow_mut().insert(word);
            }
            cols.push(c.name);
            vals.push(v);
        }
        let (at, cols, vals) = (self.schema, cols.join(", "), vals.join(", "));
        let sql = format!("INSERT INTO {at}.{} ({cols}) VALUES ({vals})", t.name);
        let r = self.w.db.batch_execute(&sql).await;
        r.unwrap_or_else(|e| panic!("plant {}: {:?}\n{sql}", t.name, e.as_db_error()));
        id
    }

    fn table(&self, name: &str) -> &Table {
        self.w.c.table(name).expect("table")
    }

    /// A row of a pack's table, held as `by` says, with everything that hangs on it.
    async fn record(&self, b: &Blueprint, by: &EraseBy, own: Uuid) -> Uuid {
        let (issuer, subject) = self.person.login.clone().expect("login");
        let me = format!("'{own}'");
        let (issuer, subject) = (format!("'{issuer}'"), format!("'{subject}'"));
        let up;
        let fixed: Vec<(&str, &str)> = match by {
            EraseBy::Field(f) => vec![(f, &me)],
            EraseBy::Account(a) => vec![(&a.issuer, &issuer), (&a.subject, &subject)],
            EraseBy::Through(t) => {
                let to = b
                    .field(&t.through)
                    .and_then(|f| f.single_ref())
                    .expect("ref");
                let all = &manifest::tutoring().blueprints;
                let to = all.iter().find(|x| x.entity == to).expect("entity");
                let id = Box::pin(self.record(to, &EraseBy::Field(t.field.clone()), own)).await;
                up = format!("'{id}'");
                vec![(&t.through, &up)]
            }
        };
        let none = EraseDecl {
            of: vec![],
            stays: vec![],
        };
        let e = b.erase.as_ref().unwrap_or(&none);
        let ways: Vec<&EraseWay> = e.of.iter().filter(|w| w.by.contains(by)).collect();
        let whole = ways.iter().any(|w| w.delete);
        let clear: BTreeSet<&str> = ways
            .iter()
            .flat_map(|w| &w.clear)
            .map(|f| f.as_str())
            .collect();
        // A copied name goes with the reference it copies, and with the person whose name it is.
        let mine = |f: &str| own == self.person.ids[0] && matches!(by, EraseBy::Field(x) if x == f);
        let labels = b.read_model.labels.iter();
        let labels = labels.filter(|l| clear.contains(l.of.as_str()) || mine(&l.of));
        let labels: BTreeSet<&str> = labels.map(|l| l.name.as_str()).collect();
        let goes = |c: &str| whole || clear.contains(c) || labels.contains(c);
        let t = self.table(&b.table);
        let id = self.row(t, &fixed, &|c| !goes(c)).await;
        if self.who == "gone" && !whole && !clear.is_empty() {
            let empty = |f: &manifest::Field| match f.ty {
                _ if f.nullable => serde_json::Value::Null,
                FieldType::Json => serde_json::to_value(&f.default).expect("default"),
                _ => "".into(),
            };
            let of = b.fields.iter().filter(|f| clear.contains(f.name.as_str()));
            let of = of.map(|f| (f.name.clone(), empty(f))).collect();
            self.w
                .emptied
                .borrow_mut()
                .push((format!("{}.{}", self.schema, t.name), id, of));
        }
        let taken = ways.iter().any(|w| takes(w));
        let file = ways.iter().any(|w| takes(w) && e.is_file_of(w));
        self.beside(b, id, taken, file, &goes).await;
        id
    }

    /// What the kernel keeps beside a record: `taken`, the erase takes something of it; `file`, it is the person's.
    async fn beside(
        &self,
        b: &Blueprint,
        id: Uuid,
        taken: bool,
        file: bool,
        goes: &dyn Fn(&str) -> bool,
    ) {
        let (name, at) = (format!("'{}'", b.table), format!("'{id}'"));
        // The typed inputs of its commands, and the closed ones beside them.
        let inputs = || b.commands.values().flat_map(|c| &c.inputs);
        let mut said = serde_json::Map::new();
        for i in inputs() {
            let word = format!("trail:{}:{}:{id}", i.name, self.who);
            let words = inputs().any(|x| x.name == i.name && typed(x));
            if self.who == "gone" && !(file && words) {
                self.w.stay.borrow_mut().insert(word.clone());
            }
            said.insert(i.name.clone(), word.into());
        }
        let said = format!("'{}'", serde_json::Value::Object(said));
        let trail = self.table("trail");
        let closed = |c: &str| closed_of("trail").contains(&c);
        let of: Fixed = &[("entity", &name), ("record_id", &at)];
        // The values its blueprint keeps of a field, before and after.
        let mut kept = serde_json::Map::new();
        for f in b.fields.iter().map(|f| f.name.as_str()) {
            let word = format!("trail_changes:{f}:{}:{id}", self.who);
            if self.who == "gone" && !file && !goes(f) {
                self.w.stay.borrow_mut().insert(word.clone());
            }
            kept.insert(f.into(), serde_json::json!([word, word]));
        }
        let kept = format!("'{}'", serde_json::Value::Object(kept));
        let fixed = [of, &[("inputs", said.as_str()), ("changes", &kept)]].concat();
        self.row(trail, &fixed, &closed).await;
        self.row(trail, of, &|c| !file || closed(c)).await;
        // Another entity's record of the same id is not this one.
        self.row(self.table("files"), &[("record_id", &at)], &|_| true)
            .await;
        let mut same = serde_json::Map::new();
        for f in b.fields.iter().map(|f| f.name.as_str()) {
            let word = format!("trail_of_another:{f}:{}:{id}", self.who);
            if self.who == "gone" {
                self.w.stay.borrow_mut().insert(word.clone());
            }
            same.insert(f.into(), serde_json::json!([word, word]));
        }
        let same = format!("'{}'", serde_json::Value::Object(same));
        let other: Fixed = &[("record_id", &at), ("changes", &same)];
        self.row(trail, other, &|_| true).await;
        let vals = self.table("tenant_field_values");
        self.row(vals, &[("table_name", &name), ("record_id", &at)], &|_| {
            !file
        })
        .await;
        self.row(vals, &[("record_id", &at)], &|_| true).await;
        // A file of each file field, and one of a field nobody empties.
        let files = b.fields.iter().filter(|f| f.ty == FieldType::File);
        for f in files.map(|f| f.name.as_str()).chain(["kept_file"]) {
            let field = format!("'{f}'");
            let fixed = [of, &[("field", field.as_str())]].concat();
            self.row(self.table("files"), &fixed, &|_| !goes(f)).await;
        }
        let result = format!("'{{\"id\": \"{id}\"}}'");
        let replays = self.table("command_replays");
        self.row(replays, &[("result", &result)], &|_| !taken).await;
        for (table, states) in [
            ("deliveries", [SENT, WAITS, UNKNOWN]),
            ("jobs", [SKIPPED, WAITS, HELD]),
        ] {
            for state in states {
                let fixed = [state, &[("record_id", at.as_str())]].concat();
                let closed = |c: &str| !taken || closed_of(table).contains(&c);
                self.row(self.table(table), &fixed, &closed).await;
            }
        }
        // Another's record that copies what goes, in a stored label.
        for d in &self.table(&b.table).label_dependents {
            let shown = b.display.as_deref().map(manifest::template_fields);
            let copies = match d.field {
                Some(f) => goes(f),
                None => shown.iter().flatten().any(|f| goes(f)),
            };
            if taken && copies {
                let label = format!("'label:{}.{}:{}:{id}'", d.table, d.column, self.who);
                let other = Plant {
                    who: "witness",
                    ..*self
                };
                let fixed = [(d.of, at.as_str()), (d.column, label.as_str())];
                other.row(self.table(d.table), &fixed, &|_| true).await;
            }
        }
    }

    /// The kernel's own rows about a person.
    async fn own(&self) {
        let me = format!("'{}'", self.person.ids[1]);
        for (name, what) in TABLES {
            let What::Goes { closed, sql, .. } = what else {
                continue;
            };
            // Not a table of the catalog: planted below.
            let Some(t) = self.w.c.table(name) else {
                assert_eq!(*name, "assisted_requests", "ERASE: NOBODY PLANTS {name}");
                continue;
            };
            for by in [
                "actor_id",
                "party_id",
                "owner_id",
                "recipient_id",
                "reached_id",
            ] {
                if t.column(by).is_none() {
                    continue;
                }
                let stays = |c: &str| !sql.starts_with("DELETE") && closed.contains(&c);
                let states: &[Fixed<'_>] = if *name == "deliveries" {
                    &[SENT, WAITS, UNKNOWN][..]
                } else {
                    &[&[]]
                };
                for state in states {
                    let fixed = [*state, &[(by, me.as_str())]].concat();
                    self.row(t, &fixed, &stays).await;
                }
            }
        }
        // Asked by them, and about them.
        for by in ["helper_id", "person_id"] {
            let (id, other) = (Uuid::new_v4(), Uuid::new_v4());
            let to = if by == "helper_id" {
                "person_id"
            } else {
                "helper_id"
            };
            let word = format!("assisted_requests:reason:{}:{id}", self.who);
            let sql = format!(
                "INSERT INTO public.assisted_requests (id, tenant_id, {by}, {to}, helper_role, reason, minutes, lapses_at) \
                 VALUES ('{id}', '{}', {me}, '{other}', 'coordinator', '{word}', 5, now())",
                self.tenant.0
            );
            self.w
                .db
                .batch_execute(&sql)
                .await
                .expect("plant a request");
        }
        // The agency's list, whoever made it.
        let shared = [("owner_id", me.as_str()), ("role", "'coordinator'")];
        self.row(self.table("saved_views"), &shared, &|_| true)
            .await;
    }
}

fn closed_of(table: &str) -> &'static [&'static str] {
    match TABLES.iter().find(|(t, _)| *t == table) {
        Some((_, What::Goes { closed, .. } | What::WithRecord { closed })) => closed,
        _ => &[],
    }
}

/// Every row of every table, as text: what a search of the whole database finds.
async fn everything(db: &Client) -> BTreeMap<String, BTreeSet<String>> {
    let sql = "SELECT table_schema::text, table_name::text FROM information_schema.tables \
               WHERE table_schema IN ('public', 'agency_a') AND table_type = 'BASE TABLE'";
    let mut out = BTreeMap::new();
    for t in db.query(sql, &[]).await.expect("tables") {
        let (schema, t): (String, String) = (t.get(0), t.get(1));
        // A file's bytes read as the words they are.
        let as_text = match t.as_str() {
            "files" => "t::text || convert_from(t.bytes, 'UTF8')",
            _ => "t::text",
        };
        let t = format!("{schema}.{t}");
        let rows = db.query(&format!("SELECT {as_text} FROM {t} t"), &[]).await;
        let rows = rows.expect("rows").iter().map(|r| r.get(0)).collect();
        out.insert(t, rows);
    }
    out
}

async fn as_text(db: &Client, table: &str, id: Uuid) -> String {
    let sql = format!("SELECT t::text FROM {table} t WHERE id = $1");
    db.query_one(&sql, &[&id]).await.expect("row").get(0)
}

async fn step(k: &Kernel, tenant: TenantId, p: &Person, at: At) -> Stepped {
    let sys = RequestCtx::system(tenant, Cause::Timer);
    let s = k.open(&sys, true).await.expect("open");
    let r = k.erase_step(&s, &sys, p, at).await;
    k.finish(s, r).await.expect("step")
}

/// One pass, up to its end or to the first step that waits.
async fn pass(k: &Kernel, tenant: TenantId, p: &Person) -> (usize, bool) {
    let (mut at, mut changed) = (Some(At::default()), 0);
    while let Some(here) = at {
        let done = step(k, tenant, p, here).await;
        changed += done.changed;
        if done.busy {
            assert_eq!(done.next, Some(here), "ERASE WENT PAST WHAT IT WAITS FOR");
            return (changed, true);
        }
        at = done.next;
    }
    (changed, false)
}

fn person(issuer: &str) -> Person {
    Person {
        ids: vec![Uuid::new_v4(), Uuid::new_v4()],
        login: Some((format!("https://{issuer}.example.test"), "one".into())),
    }
}

async fn world(db: &TestDb, schema: &str) -> (World, TenantId, TenantId) {
    let admin = db.admin().await;
    let (a, b) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let create = format!("SELECT kernel_create_tenant_schema('{OWN}')");
    admin.batch_execute(&create).await.expect("own schema");
    match schema {
        OWN => add_tenant(&admin, a.0, "own_schema", Some(OWN), None).await,
        _ => add_tenant(&admin, a.0, "shared", None, None).await,
    }
    add_tenant(&admin, b.0, "shared", None, None).await;
    // A planted word is no closed value, and points nowhere: the database's own checks are not what is looked at here.
    let checks = "DO $$ DECLARE c record; BEGIN FOR c IN SELECT conrelid::regclass AS t, conname FROM pg_constraint \
                  WHERE contype IN ('c', 'f') AND connamespace IN ('public'::regnamespace, 'agency_a'::regnamespace) \
                  AND conparentid = 0 AND conislocal \
                  LOOP EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', c.t, c.conname); END LOOP; END $$";
    admin.batch_execute(checks).await.expect("drop checks");
    let w = World {
        db: admin,
        c: Catalog::builtin(),
        stay: RefCell::default(),
        emptied: RefCell::default(),
    };
    (w, a, b)
}

#[tokio::test]
async fn an_erase_leaves_no_word_of_the_person_and_every_word_of_the_others() {
    erase_one("public").await;
}

#[tokio::test]
async fn an_agency_with_a_schema_of_its_own_is_erased_the_same() {
    erase_one(OWN).await;
}

/// The agency's tables are in `schema`; the second agency's are always the shared ones.
async fn erase_one(schema: &'static str) {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (w, a, b) = world(&db, schema).await;
    // The colleague signs in under the same name at another provider.
    let (gone, stays) = (person("id"), person("other"));
    for (tenant, who, p) in [
        (a, "gone", &gone),
        (a, "colleague", &stays),
        (b, "elsewhere", &gone),
    ] {
        let schema = if tenant == a { schema } else { "public" };
        let plant = Plant {
            w: &w,
            schema,
            tenant,
            who,
            person: p,
        };
        for x in &manifest::tutoring().blueprints {
            let ways = x.erase.iter().flat_map(|e| &e.of);
            for (n, by) in ways.flat_map(|w| &w.by).enumerate() {
                // An own record is one of its own: the row is the person.
                let mut own = p.ids[n % 2];
                if matches!(by, EraseBy::Field(f) if f == "id") {
                    own = p.ids[0];
                }
                plant.record(x, by, own).await;
            }
        }
        plant.own().await;
    }

    let before = everything(&w.db).await;
    let mut k = db.kernel(Arc::new(StaticDirectory::default()), NOW, 2, &[]);
    // Every page holds one row: what is found once is found on each.
    k.limits.list.max = 1;
    let (changed, busy) = pass(&k, a, &gone).await;
    assert!(changed > 0 && !busy);
    let after = everything(&w.db).await;

    let rows_of = |rows: &BTreeMap<String, BTreeSet<String>>, who: &str| -> Vec<String> {
        let has = |r: &&String| r.contains(&format!(":{who}:"));
        rows.values().flatten().filter(has).cloned().collect()
    };
    for who in ["colleague", "elsewhere"] {
        assert!(
            rows_of(&before, who) == rows_of(&after, who),
            "ERASE TOOK SOMEBODY ELSE'S: {who}"
        );
    }
    let mut left = BTreeSet::new();
    for word in rows_of(&after, "gone")
        .iter()
        .flat_map(|r| r.split([' ', '"', ',', '(', ')', '\\']))
    {
        if word.contains(":gone:") {
            left.insert(word.to_string());
        }
    }
    let stay = w.stay.borrow().clone();
    let names = |s: BTreeSet<&String>| -> BTreeSet<String> {
        s.iter()
            .map(|w| w.rsplit_once(':').expect("id").0.to_string())
            .collect()
    };
    let more = names(left.difference(&stay).collect());
    assert!(more.is_empty(), "ERASE LEFT WORDS OF THE PERSON: {more:#?}");
    let less = names(stay.difference(&left).collect());
    assert!(
        less.is_empty(),
        "ERASE TOOK WHAT THE PACK SAYS STAYS: {less:#?}"
    );

    for (table, id, fields) in w.emptied.take() {
        let sql = format!("SELECT to_jsonb(t) FROM {table} t WHERE id = $1 AND tenant_id = $2");
        let row = w.db.query_one(&sql, &[&id, &a.0]).await.expect("emptied");
        let row: serde_json::Value = row.get(0);
        for (f, empty) in fields {
            assert_eq!(row[&f], empty, "ERASE: {table}.{f} IS NOT ITS EMPTY VALUE");
        }
        assert_ne!(
            row["version"], 1,
            "ERASE: {table} KEEPS ITS VERSION, SO AN OPEN FORM CAN SAVE"
        );
        let at = row["updated_at"].as_str().expect("updated_at");
        let at = chrono::DateTime::parse_from_rfc3339(at).expect("time");
        assert_eq!(
            at.timestamp(),
            NOW,
            "ERASE: {table} NOT ON THE KERNEL'S CLOCK"
        );
    }
    // Nothing of theirs waits to leave.
    let open = |t: &str| {
        format!(
            "SELECT count(*) FROM {schema}.{t} t WHERE state IN ('pending', 'unknown', 'held') AND t::text LIKE '%:gone:%' AND t::text NOT LIKE '%typed%'"
        )
    };
    for t in ["deliveries", "jobs"] {
        let n: i64 = w.db.query_one(&open(t), &[]).await.expect("open").get(0);
        assert_eq!(n, 0, "ERASE LEFT A MESSAGE OR A JOB WAITING: {t}");
    }
    // A second pass is the last look.
    assert_eq!(
        pass(&k, a, &gone).await,
        (0, false),
        "THE LAST LOOK FOUND SOMETHING"
    );
    drop(k);
    drop(w);
    db.drop_all(&[]).await;
}

/// A message on its way, or a job at work, about a record that goes whole: nothing would find it again.
#[tokio::test]
async fn an_erase_waits_for_what_a_worker_holds() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (w, a, _) = world(&db, "public").await;
    let k = db.kernel(Arc::new(StaticDirectory::default()), NOW, 2, &[]);
    let need = blueprint("special_needs");
    let by = &need.erase.as_ref().expect("erase").of[0].by[0];
    for (table, state) in [
        ("deliveries", "sending"),
        ("deliveries", "checking"),
        ("jobs", "running"),
    ] {
        let p = person("id");
        let plant = Plant {
            w: &w,
            schema: "public",
            tenant: a,
            who: "gone",
            person: &p,
        };
        let id = plant.record(need, by, p.ids[0]).await;
        let (at, now) = (format!("'{id}'"), format!("'{state}'"));
        let held = plant
            .row(
                plant.table(table),
                &[("record_id", &at), ("state", &now)],
                &|_| true,
            )
            .await;
        let there = |t: &'static str| {
            let sql = format!("SELECT count(*) FROM {t} WHERE id = $1");
            let db = &w.db;
            async move {
                db.query_one(&sql, &[&id])
                    .await
                    .expect("count")
                    .get::<_, i64>(0)
            }
        };
        let before = as_text(&w.db, table, held).await;
        assert!(
            pass(&k, a, &p).await.1,
            "ERASE DID NOT WAIT FOR {table} {state}"
        );
        assert_eq!(
            as_text(&w.db, table, held).await,
            before,
            "ERASE TOOK FROM A WORKER {table} {state}"
        );
        assert_eq!(
            there("special_needs").await,
            1,
            "ERASE LOST THE WAY TO {table} {state}"
        );
        let end = format!("UPDATE {table} SET state = 'dead' WHERE id = $1");
        w.db.execute(&end, &[&held]).await.expect("end");
        assert!(!pass(&k, a, &p).await.1);
        assert_eq!(there("special_needs").await, 0);
        let row = as_text(&w.db, table, held).await;
        assert!(
            !row.contains(TYPED) && !row.contains("params"),
            "ERASE LEFT {table} {state}: {row}"
        );
    }
    // One on its way to the person, about nothing of theirs.
    for state in ["sending", "checking"] {
        let p = person("id");
        let plant = Plant {
            w: &w,
            schema: "public",
            tenant: a,
            who: "gone",
            person: &p,
        };
        let (me, now) = (format!("'{}'", p.ids[1]), format!("'{state}'"));
        let to = [("recipient_id", me.as_str()), ("state", &now)];
        let held = plant.row(plant.table("deliveries"), &to, &|_| true).await;
        let before = as_text(&w.db, "deliveries", held).await;
        assert!(
            pass(&k, a, &p).await.1,
            "ERASE DID NOT WAIT FOR A MESSAGE TO THE PERSON: {state}"
        );
        assert_eq!(
            as_text(&w.db, "deliveries", held).await,
            before,
            "ERASE TOOK A MESSAGE TO THE PERSON FROM A WORKER: {state}"
        );
    }
    drop(k);
    drop(w);
    db.drop_all(&[]).await;
}

/// A worker takes a waiting message while the erase waits for its row: it sends the words, and the erase waits for it.
#[tokio::test]
async fn a_message_a_worker_takes_meanwhile_keeps_its_words() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (w, a, _) = world(&db, "public").await;
    let k = db.kernel(Arc::new(StaticDirectory::default()), NOW, 2, &[]);
    let need = blueprint("special_needs");
    let by = &need.erase.as_ref().expect("erase").of[0].by[0];
    let worker = db.admin().await;
    for found in ["recipient_id", "reached_id", "record_id"] {
        let p = person("id");
        let plant = Plant {
            w: &w,
            schema: "public",
            tenant: a,
            who: "gone",
            person: &p,
        };
        let at = match found {
            "record_id" => plant.record(need, by, p.ids[0]).await,
            _ => p.ids[1],
        };
        let at = format!("'{at}'");
        let waits = [WAITS, &[(found, at.as_str())]].concat();
        let id = plant
            .row(plant.table("deliveries"), &waits, &|_| true)
            .await;
        worker.batch_execute("BEGIN").await.expect("begin");
        let take = "UPDATE deliveries SET state = 'sending' WHERE id = $1";
        worker.execute(take, &[&id]).await.expect("take");
        let taken = as_text(&worker, "deliveries", id).await;
        let commit = async {
            let met = super::commands::until_waiters(&w.db, 1, || false).await;
            worker.batch_execute("COMMIT").await.expect("commit");
            met
        };
        let ((_, busy), met) = tokio::join!(pass(&k, a, &p), commit);
        assert!(met, "the erase never met the worker: {found}");
        assert_eq!(
            as_text(&w.db, "deliveries", id).await,
            taken,
            "ERASE EMPTIED A MESSAGE A WORKER HAD JUST TAKEN: {found}"
        );
        assert!(busy, "ERASE WENT PAST A MESSAGE JUST TAKEN: {found}");
    }
    drop(k);
    drop(w);
    drop(worker);
    db.drop_all(&[]).await;
}

/// Every fixed statement of the door is on the list the lint reads.
#[test]
fn no_statement_of_the_door_is_off_the_list() {
    let source = include_str!("../erase.rs");
    let named = source.split("\nconst ").skip(1);
    let named = named.filter_map(|c| Some((c.split_once(": &str")?.0, c)));
    let sql = named.filter(|(_, c)| {
        let said = c.split_once('"').map_or("", |(_, s)| s);
        ["SELECT ", "UPDATE ", "DELETE ", "INSERT "]
            .iter()
            .any(|v| said.starts_with(v))
    });
    let from = source.find("fn static_sql").expect("the list");
    let list = &source[from..from + source[from..].find("\n}").expect("its end")];
    let names: Vec<&str> = sql.map(|(n, _)| n).collect();
    assert!(
        names.contains(&"TRAIL") && names.contains(&"MESSAGES"),
        "{names:?}"
    );
    for n in names {
        assert!(
            list.contains(&format!(" {n},")),
            "ERASE: THE LINT DOES NOT READ {n}"
        );
    }
}

/// A table nobody thought of is refused here, and so is a column of words of one that is emptied and not deleted.
#[test]
fn every_table_of_the_kernel_says_what_an_erase_does_to_it() {
    let said: BTreeSet<&str> = TABLES.iter().map(|(t, _)| *t).collect();
    let all: BTreeSet<&str> = manifest::KERNEL_TABLES.iter().copied().collect();
    assert_eq!(said, all, "ERASE: A TABLE OF THE KERNEL HAS NO LINE");
    let c = Catalog::builtin();
    for (name, what) in TABLES {
        let (Some(t), What::Goes { sql, closed, .. }) = (c.table(name), what) else {
            continue;
        };
        let words = t
            .columns
            .iter()
            .filter(|c| matches!(c.ty, SqlType::Text | SqlType::Jsonb));
        for w in words.filter(|w| !closed.contains(&w.name)) {
            let goes = sql.starts_with("DELETE") || sql.contains(&format!("{} = ", w.name));
            assert!(goes, "ERASE: NOBODY DECIDED ABOUT {name}.{}", w.name);
        }
    }
}

/// Row-level security would hide a statement that forgot the agency; the lint reads the text.
#[test]
fn every_statement_of_the_door_names_the_agency() {
    let c = Catalog::builtin();
    let tables = c.tenant_table_names();
    let built = page_sql(&c, &person("id"));
    assert!(built.len() > c.tables().filter(|t| !t.erase.is_empty()).count());
    let pages = built.iter().filter(|s| s.starts_with("SELECT"));
    assert!(
        { pages }.all(|s| s.ends_with("FOR UPDATE")),
        "ERASE: A PAGE IS NOT LOCKED"
    );
    for sql in built {
        let v = crate::guardrails::lint::lint(&sql, &tables);
        assert!(
            v.is_empty(),
            "ERASE: A STATEMENT WITHOUT ITS AGENCY: {sql}\n{v:?}"
        );
    }
}

/// The record another one is found through may go whole itself.
#[test]
fn records_found_through_another_one_come_first() {
    let c = Catalog::builtin();
    let through = |t: &Table| {
        let mut by = t.erase.iter().flat_map(|w| &w.by);
        by.any(|h| matches!(h, Holder::Through { .. }))
    };
    let order = part_tables(&c);
    let first = order
        .iter()
        .take_while(|t| through(c.table(t).expect("table")))
        .count();
    assert!(
        first > 0,
        "ERASE: NOTHING FOUND THROUGH ANOTHER COMES FIRST"
    );
    for t in &order[first..] {
        let every = c.table(t).expect("table").erase.iter();
        let only = every
            .clone()
            .all(|w| w.by.iter().any(|h| matches!(h, Holder::Through { .. })));
        assert!(
            !only || every.count() == 0,
            "ERASE: {t} COMES AFTER WHAT LEADS TO IT"
        );
    }
}
