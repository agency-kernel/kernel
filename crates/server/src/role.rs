//! The three roles of the one image (ADR 027): `api` serves HTTP and never migrates, `worker` runs the background
//! rounds (timers, automation jobs, outbox) and serves nothing, `migrate` brings the database to this build's
//! version as the owner and exits. Chosen by `--role <role>` (or `--role=<role>`), else `AP_ROLE`; the flag wins.
//! No role is an error: a component that forgot its role must not start as something else.
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Api,
    Worker,
    Migrate,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Api, Role::Worker, Role::Migrate];

    pub fn name(self) -> &'static str {
        match self {
            Role::Api => "api",
            Role::Worker => "worker",
            Role::Migrate => "migrate",
        }
    }

    pub fn parse(s: &str) -> Result<Role, String> {
        Role::ALL
            .into_iter()
            .find(|r| r.name() == s)
            .ok_or_else(|| format!("unknown role {s:?}: use api, worker or migrate"))
    }

    /// The role from the arguments (program name excluded) and the `AP_ROLE` value.
    pub fn select(args: &[String], env: Option<&str>) -> Result<Role, String> {
        let mut flag = None;
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if a == "--role" {
                let v = args.get(i + 1).ok_or("--role needs a value")?;
                flag = Some(v.clone());
                i += 1;
            } else if let Some(v) = a.strip_prefix("--role=") {
                flag = Some(v.to_string());
            } else {
                return Err(format!("unknown argument {a:?}"));
            }
            i += 1;
        }
        match flag.as_deref().or(env.filter(|v| !v.is_empty())) {
            Some(v) => Role::parse(v),
            None => Err("no role: pass --role api|worker|migrate or set AP_ROLE".into()),
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_flag_wins_over_the_environment() {
        assert_eq!(
            Role::select(&args(&["--role", "worker"]), Some("api")),
            Ok(Role::Worker)
        );
        assert_eq!(
            Role::select(&args(&["--role=migrate"]), None),
            Ok(Role::Migrate)
        );
        assert_eq!(Role::select(&[], Some("api")), Ok(Role::Api));
    }

    #[test]
    fn no_role_or_an_unknown_one_is_refused() {
        assert!(Role::select(&[], None).is_err());
        assert!(Role::select(&[], Some("")).is_err());
        assert!(Role::select(&args(&["--role", "all"]), None).is_err());
        assert!(Role::select(&args(&["--role"]), None).is_err());
        assert!(Role::select(&args(&["--migrate"]), Some("api")).is_err());
    }
}
