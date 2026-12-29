//! Who does what with which kind of record (`access.doers` of a blueprint): for creating one, running a command and
//! changing chosen fields, the setting that lists the roles, per kind. The access policies stay the ceiling: a listed
//! role does only what they permit it, where they permit it.
use super::*;

/// `access.doers`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoersDecl {
    /// The fields that say what kind of record it is, in the order an entry names them: `<role>:<value>:<value>`.
    /// Each is an option list no record leaves empty, and no update or command changes it.
    pub of: Vec<String>,
    /// The `text_list` key of who creates one.
    pub create: Option<String>,
    /// Commands run by users, each with its `text_list` key.
    #[serde(default)]
    pub commands: BTreeMap<String, String>,
    /// Fields an update may change, each with the key of who changes it (moving a session, whatever the path).
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

impl DoersDecl {
    /// Every setting it names.
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        let some = self.create.iter().chain(self.commands.values());
        some.chain(self.fields.values())
    }

    /// Checks the declaration against its blueprint and the registry; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        if self.of.is_empty() || self.keys().next().is_none() {
            return Err("names no kind or no setting".into());
        }
        let internal = |f: &String| b.access.iter().any(|a| a.internal.contains(f));
        let mut kinds: Vec<String> = vec![String::new()];
        for f in &self.of {
            let d = b.field(f).ok_or_else(|| format!("unknown field {f}"))?;
            if d.ty != FieldType::Text || d.rules.options.is_empty() || d.nullable || internal(f) {
                return Err(format!("{f} is no option list that every record holds"));
            }
            let sent = b.update.as_ref().and_then(|u| u.fields.as_ref());
            let module = b.update.as_ref().is_some_and(|u| u.module_only);
            let update = !module && sent.is_none_or(|fs| fs.contains(f));
            let run = |c: &CommandDecl| c.fields.contains(f) || c.set.contains_key(f);
            if update || b.commands.values().any(run) {
                return Err(format!("{f} may change"));
            }
            kinds = (kinds.iter())
                .flat_map(|k| d.rules.options.iter().map(move |o| format!("{k}:{o}")))
                .collect();
        }
        for c in self.commands.keys() {
            let d = b.commands.get(c).ok_or_else(|| format!("no command {c}"))?;
            if !d.by.contains(&CauseName::User) || d.roles_key.is_some() {
                return Err(format!("{c} is not run by users, or has a roles_key"));
            }
        }
        if let Some(f) = self.fields.keys().find(|f| b.field(f).is_none()) {
            return Err(format!("unknown field {f}"));
        }
        // An entry that names no kind of this record would let nobody do anything, and say nothing.
        for key in self.keys() {
            let k = (m
                .key(key)
                .filter(|k| k.ty == KeyType::TextList && !k.allowed.is_empty()))
            .ok_or_else(|| format!("{key} is no text_list key with allowed values"))?;
            let known = |a: &&String| {
                a.split_once(':')
                    .is_some_and(|(_, kind)| kinds.contains(&format!(":{kind}")))
            };
            if let Some(a) = k.allowed.iter().find(|a| !known(a)) {
                return Err(format!("{key}: {a} names no kind of {}", b.entity));
            }
        }
        Ok(())
    }
}
