//! What the kernel says of an error of the database: the caller's mistake is told in words, and any other fault stays
//! one, though Postgres gives both the same code.
use crate::error::{DbResult, KernelError};
use crate::testkit::TestDb;

#[tokio::test]
async fn only_a_null_character_is_the_callers_mistake() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let url = db.owner_url();
    let owner = super::harness::connect(&url.parse().expect("url")).await;
    for sql in [
        r"SELECT convert_from('\x610062', 'UTF8')",
        r#"SELECT '"a\u0000b"'::jsonb"#,
    ] {
        let e = owner.query_one(sql, &[]).await.db().expect_err(sql);
        let KernelError::Invalid(r) = &e else {
            panic!("A NULL CHARACTER IS A FAULT: {sql}: {e:?}");
        };
        assert_eq!(r.code, "text.null_character", "{sql}");
    }
    // The same two codes: bytes that are no UTF-8, the last of them a zero, and a letter an encoding does not have.
    for sql in [
        r"SELECT convert_from('\xff', 'UTF8')",
        r"SELECT convert_from('\xc300', 'UTF8')",
        r"SELECT convert_to(U&'\0141', 'LATIN1')",
    ] {
        let e = owner.query_one(sql, &[]).await.db().expect_err(sql);
        assert!(
            matches!(e, KernelError::Db(_)),
            "A FAULT IS THE CALLER'S: {sql}: {e:?}"
        );
    }
}
