//! Plugin (c): hostile. The event name picks the attack.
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
        match e.name.as_str() {
            "attack.loop" => {
                let mut i: u64 = 0;
                loop {
                    i = std::hint::black_box(i.wrapping_add(1));
                }
            }
            "attack.memory" => {
                let mut hoard: Vec<Vec<u8>> = Vec::new();
                loop {
                    hoard.push(std::hint::black_box(vec![0u8; 1 << 20]));
                }
            }
            "attack.cross_tenant" => {
                // subject-id is another tenant's record id, learned out of band.
                match host::query_record("occurrences", &e.subject_id) {
                    Some(row) => Ok(format!("LEAK {} {:?}", row.id, row.fields.len())),
                    None => Ok("none".into()),
                }
            }
            "attack.undeclared_read" => {
                let r = host::query_record("invoices", &e.subject_id);
                Ok(format!("read invoices: {}", r.is_some()))
            }
            "attack.undeclared_emit" => {
                host::emit_event("tenant.wipe_requested", &[]);
                Ok("emitted".into())
            }
            "attack.event_flood" => {
                for i in 0..100_000u32 {
                    host::emit_event("spam", &[Field { name: "i".into(), value: i.to_string() }]);
                }
                Ok("flooded".into())
            }
            "attack.huge_event" => {
                host::emit_event("big", &[Field { name: "blob".into(), value: "x".repeat(4 << 20) }]);
                Ok("emitted".into())
            }
            "attack.huge_output" => Ok("x".repeat(8 << 20)),
            "attack.log_flood" => {
                let line = "y".repeat(64 << 10);
                for _ in 0..1_000 {
                    host::log(Level::Error, &line);
                }
                Ok("logged".into())
            }
            "attack.panic" => panic!("hostile plugin panics"),
            "attack.long_error" => Err("\u{1b}[2J\u{7}".repeat(5_000)),
            "attack.long_scope" => {
                let r = host::query_record(&"x".repeat(100_000), "1");
                Ok(format!("{}", r.is_some()))
            }
            "attack.memory_then_loop" => {
                // A refused grow the plugin survives (try_reserve), followed by an unrelated trap.
                let mut v: Vec<u8> = Vec::new();
                let _ = std::hint::black_box(v.try_reserve(64 << 20));
                let mut i: u64 = 0;
                loop {
                    i = std::hint::black_box(i.wrapping_add(1));
                }
            }
            other => Err(format!("unknown attack {other}")),
        }
    }
}

export!(Plugin);
