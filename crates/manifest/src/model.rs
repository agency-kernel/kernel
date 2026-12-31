//! Manifest file formats. Unknown keys are errors everywhere (`deny_unknown_fields`): a typo never passes silently.
// Imports shared by the submodules (`use super::*`); this file is wiring only.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::modules::Module;
pub use crate::read_model::*;
use crate::targets::{AppliesWhen, TargetedValue, Vocabulary};
use crate::ui::Ui;

mod automations;
mod blueprint;
mod cascade;
mod choices;
mod clears;
mod coded;
mod config;
mod contacts;
mod creators;
mod doers;
mod feed;
mod files;
mod history;
mod import;
mod lands;
mod matching;
mod messaging;
mod metrics;
mod onboarding;
mod person_rights;
mod placed;
mod readers;
mod shorten;
mod signup_open;
mod spans;
mod variants;

pub use automations::*;
pub use blueprint::*;
pub use cascade::*;
pub use choices::*;
pub use clears::*;
pub use coded::*;
pub use config::*;
pub use contacts::*;
pub use creators::*;
pub use doers::*;
pub use feed::*;
pub use files::*;
pub use history::*;
pub use import::*;
pub use lands::*;
pub use matching::*;
pub use messaging::*;
pub use metrics::*;
pub use onboarding::*;
pub use person_rights::*;
pub use placed::*;
pub use readers::*;
pub use shorten::*;
pub use signup_open::*;
pub use spans::*;
pub use variants::*;
