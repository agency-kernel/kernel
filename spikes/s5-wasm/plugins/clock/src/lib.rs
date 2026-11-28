//! Reads the WASI wall clock. Linked only when the manifest declares `wasi:clocks/wall-clock`.
wit_bindgen::generate!({ world: "clock-reader", path: "../../wit", generate_all });

use agency::plugin::host;
use agency::plugin::types::Event;
use exports::agency::plugin::handler::Guest;

struct Plugin;

impl Guest for Plugin {
    fn on_event(e: Event) -> Result<(), ()> {
        match run(e) {
            Ok(s) => {
                host::set_output(&s);
                Ok(())
            }
            Err(s) => {
                host::set_output(&s);
                Err(())
            }
        }
    }
}

fn run(_e: Event) -> Result<String, String> {
    {
        let now = wasi::clocks::wall_clock::now();
        Ok(now.seconds.to_string())
    }
}

export!(Plugin);
