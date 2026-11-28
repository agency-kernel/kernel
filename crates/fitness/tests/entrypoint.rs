//! ADR 027: the image's entrypoint (`deploy/entrypoint.sh`) starts the one binary in each of the three roles with
//! `--role <role>`, from the first argument or `AP_ROLE` (the variable the binary reads), and refuses anything
//! else. Runs the real script with the binary path pointed at a stand-in that prints its arguments.
use std::process::Command;

use fitness::root;

/// Runs the entrypoint with `args` and `AP_ROLE`; returns (exit code, what the stand-in binary was given).
fn run(args: &[&str], ap_role: Option<&str>) -> (Option<i32>, String) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("entrypoint-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fake = dir.join("server");
    std::fs::write(&fake, "#!/bin/sh\necho \"$*\"\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let script = std::fs::read_to_string(root().join("deploy/entrypoint.sh")).unwrap();
    assert!(
        script.contains("/usr/local/bin/server"),
        "the entrypoint must start the image's binary"
    );
    let patched = dir.join("entrypoint.sh");
    std::fs::write(
        &patched,
        script.replace("/usr/local/bin/server", &fake.to_string_lossy()),
    )
    .unwrap();
    let mut c = Command::new("sh");
    c.arg(&patched)
        .args(args)
        .env_remove("AP_ROLE")
        .env_remove("ROLE");
    if let Some(r) = ap_role {
        c.env("AP_ROLE", r);
    }
    let out = c.output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
    )
}

#[test]
fn every_role_starts_the_binary_with_its_role() {
    for role in ["api", "worker", "migrate"] {
        let want = (Some(0), format!("--role {role}"));
        assert_eq!(run(&[role], None), want, "first argument {role}");
        assert_eq!(run(&[], Some(role)), want, "AP_ROLE={role}");
        assert_eq!(run(&["--role", role], None), want, "--role {role}");
        assert_eq!(
            run(&["server", "--role", role], None),
            want,
            "server --role {role}"
        );
    }
    // The argument wins over the variable.
    assert_eq!(
        run(&["worker"], Some("api")),
        (Some(0), "--role worker".into())
    );
}

#[test]
fn no_role_or_an_unknown_one_is_refused() {
    assert_eq!(run(&[], None).0, Some(64));
    assert_eq!(run(&["all"], None).0, Some(64));
    assert_eq!(run(&[], Some("both")).0, Some(64));
    // ROLE is not the variable: a component that sets only ROLE must not start.
    let out = Command::new("sh")
        .arg(root().join("deploy/entrypoint.sh"))
        .env_remove("AP_ROLE")
        .env("ROLE", "api")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(64));
}
