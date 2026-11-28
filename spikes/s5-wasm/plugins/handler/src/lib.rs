//! Plugin (b): event handler. Reads the event's occurrence through the query port, emits a reminder event.
wit_bindgen::generate!({ world: "event-handler", path: "../../wit" });

use agency::plugin::host;
use agency::plugin::types::{Event, Field, Level};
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

fn run(e: Event) -> Result<String, String> {
    {
        let Some(row) = host::query_record("occurrences", &e.subject_id) else {
            host::log(Level::Info, "occurrence not visible, nothing to do");
            return Ok("skipped".into());
        };
        let get = |name: &str| row.fields.iter().find(|f| f.name == name).map(|f| f.value.clone());
        let starts_at = get("starts_at").ok_or("missing starts_at")?;
        let title = get("title").unwrap_or_default();
        host::emit_event(
            "occurrence.reminder_requested",
            &[
                Field { name: "occurrence_id".into(), value: row.id.clone() },
                Field { name: "starts_at".into(), value: starts_at },
                Field { name: "title".into(), value: title },
            ],
        );
        Ok(format!("reminder for {}", row.id))
    }
}

export!(Plugin);
