use super::Ui;
use crate::event::Event;

pub struct Json;

impl Ui for Json {
    fn emit(&self, event: &Event) {
        println!(
            "{}",
            serde_json::to_string(event).expect("events hold only text and numbers")
        );
    }
}
