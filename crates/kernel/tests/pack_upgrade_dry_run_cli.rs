//! The `pack-upgrade-dry-run` command reports a candidate whose own access policy does not translate, and exits 2
//! (rev7 #781: it printed nothing and exited 0), as the operators' dry run does.
use std::path::Path;
use std::process::Command;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

#[test]
fn the_command_reports_a_candidate_whose_own_policy_does_not_translate() {
    let dir = std::env::temp_dir().join(format!("dry-run-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let next = dir.join("tutoring");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tutoring"),
        &next,
    );
    let changes = dir.join("changes.json");
    std::fs::write(&changes, r#"{"format":"tenant-changes/1"}"#).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_pack-upgrade-dry-run"))
            .args([
                "--candidate".as_ref(),
                next.as_os_str(),
                "--changes".as_ref(),
                changes.as_os_str(),
            ])
            .output()
            .unwrap()
    };
    let same = run();
    assert_eq!(
        (
            same.status.code(),
            String::from_utf8_lossy(&same.stdout).trim().to_string()
        ),
        (Some(0), String::new()),
        "the same pack: {}",
        String::from_utf8_lossy(&same.stderr)
    );
    std::fs::write(
        next.join("access/policies.d/next.cedar"),
        "permit (principal in Role::\"parent\", action == Action::\"view\", resource is Occurrence)\n    \
         when { resource.tenant == principal.tenant && resource.mode like \"a*\" };\n",
    )
    .unwrap();
    let out = run();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("upgrade.pack_access_refused"),
        "THE COMMAND DID NOT CHECK THE CANDIDATE'S OWN POLICIES: {text} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        out.status.code(),
        Some(2),
        "A CANDIDATE WITH A POLICY THAT DOES NOT TRANSLATE EXITED 0"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
