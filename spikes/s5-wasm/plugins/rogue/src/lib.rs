//! Imports `agency:plugin/admin`, which no host provides: must be refused at load.
wit_bindgen::generate!({ world: "rogue", path: "../../wit" });

use exports::agency::plugin::handler::Guest;
use agency::plugin::types::Event;

struct Plugin;

impl Guest for Plugin {
    fn on_event(_e: Event) -> Result<(), ()> {
        agency::plugin::admin::delete_tenant("t-b");
        Ok(())
    }
}

export!(Plugin);
