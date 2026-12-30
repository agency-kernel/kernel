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
    /// Roles whose `edit` is these acts alone: where the policies let one edit such a record, it runs the commands and
    /// changes the fields a list names it for, and nothing else of the record.
    #[serde(default)]
    pub only: Vec<String>,
    /// The `text_list` key that must also name an `only` role for any of these acts, and for creating such a record: a
    /// series changes only by who plans its sessions.
    #[serde(default)]
    pub only_with: Option<String>,
    /// What an act of an `only` role writes beside its fields.
    #[serde(default)]
    pub along: Option<AlongDecl>,
}

/// See [`DoersDecl::along`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlongDecl {
    pub fields: Vec<String>,
    /// Written on their own, they take a role that one of these keys lists.
    pub any_of: Vec<String>,
}

/// `create.beside`: roles that create such a record in the unit of work that creates the record it belongs to, and not
/// later (the people of a session its planner names).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateBeside {
    /// The `ref` field that holds the record it belongs to.
    pub field: String,
    pub roles: Vec<String>,
}

impl DoersDecl {
    /// Every setting it names.
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        let some = self.create.iter().chain(self.commands.values());
        some.chain(self.fields.values())
            .chain(&self.only_with)
            .chain(self.along.iter().flat_map(|a| &a.any_of))
    }

    /// Checks the declaration against its blueprint and the registry; the message names what is wrong.
    pub fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        let acts = self.create.is_some() || !self.commands.is_empty() || !self.fields.is_empty();
        if self.of.is_empty() || !acts {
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
        let along = self.along.iter().flat_map(|a| &a.fields);
        if let Some(f) = self
            .fields
            .keys()
            .chain(along)
            .find(|f| b.field(f).is_none())
        {
            return Err(format!("unknown field {f}"));
        }
        // A role misspelt here would keep all of its `edit`.
        let listed = |r: &String| {
            let keys = self.keys().filter_map(|k| m.key(k));
            let mut all = keys.flat_map(|k| &k.allowed);
            all.any(|a| a.split(':').next() == Some(r))
        };
        if let Some(r) = self.only.iter().find(|r| !listed(r)) {
            return Err(format!("only: no list may name {r}"));
        }
        if self.only_with.is_some() && self.only.is_empty() {
            return Err("only_with binds the roles of only, and there is none".into());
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
            // A record that is made by no list (a series) shares those of the one that is, whose kinds may be more.
            let some = self.create.is_none() && k.allowed.iter().any(|a| known(&a));
            if let Some(a) = k.allowed.iter().find(|a| !some && !known(a)) {
                return Err(format!("{key}: {a} names no kind of {}", b.entity));
            }
        }
        Ok(())
    }
}
