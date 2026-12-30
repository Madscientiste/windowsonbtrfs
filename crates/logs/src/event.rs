use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Seek},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use evtx::{EVTX_FILE_HEADER_SIZE, EvtxParser, ParserSettings};
use jiff::Timestamp;
use serde_json::Value;

/// The first bytes of every .evtx file.
const MAGIC: &[u8] = b"ElfFile\0";
/// A damaged file is read into memory. Windows keeps its System log at 20 MB by default.
const MAX_DAMAGED: u64 = 512 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub record: u64,
    pub time: Timestamp,
    pub source: String,
    pub id: u64,
    /// Values by name. Old events have no names: theirs are "1", "2" and so on.
    pub data: Vec<(String, String)>,
}

impl Event {
    pub fn get(&self, name: &str) -> Option<&str> {
        let found = self.data.iter().find(|(key, _)| key == name)?;
        Some(&found.1)
    }

    pub fn is(&self, source: &str, id: u64) -> bool {
        self.id == id && self.source == source
    }
}

#[derive(Debug, Default)]
pub struct EventLog {
    pub events: Vec<Event>,
    /// The names of the computer in these events. A report has to leave them out.
    pub computers: BTreeSet<String>,
    /// How many parts of the file could not be read.
    pub damaged: usize,
}

/// Reads an .evtx file, and skips what is damaged. The events come in the order in which Windows wrote them.
pub fn read(path: &Path) -> Result<EventLog> {
    let mut file =
        fs::File::open(path).with_context(|| format!("can't open {}", path.display()))?;
    let mut start = [0; MAGIC.len()];
    let whole = file.read_exact(&mut start).is_ok() && start == MAGIC;
    drop(file);
    if whole && let Ok(parser) = EvtxParser::from_path(path) {
        return Ok(collect(parser));
    }
    let size = fs::metadata(path)?.len();
    ensure!(
        size <= MAX_DAMAGED,
        "{} is damaged and too large",
        path.display()
    );
    let mut log = read_without_header(fs::read(path)?);
    log.damaged += 1;
    Ok(log)
}

/// The first 4 KB only describe the file, so the events behind them can still be good.
fn read_without_header(mut bytes: Vec<u8>) -> EventLog {
    if bytes.len() <= EVTX_FILE_HEADER_SIZE {
        return EventLog::default();
    }
    bytes[..EVTX_FILE_HEADER_SIZE].fill(0);
    bytes[..MAGIC.len()].copy_from_slice(MAGIC);
    EvtxParser::from_buffer(bytes).map_or_else(|_| EventLog::default(), collect)
}

fn collect<T: Read + Seek>(parser: EvtxParser<T>) -> EventLog {
    let mut parser = parser.with_configuration(ParserSettings::new().num_threads(1));
    let mut log = EventLog::default();
    for record in parser.records_json_value() {
        let record = record.ok();
        let computer = record
            .as_ref()
            .and_then(|r| r.data.pointer("/Event/System/Computer")?.as_str());
        if let Some(computer) = computer.filter(|name| !log.computers.contains(*name)) {
            log.computers.insert(computer.to_owned());
        }
        match record.and_then(|r| event(r.event_record_id, r.timestamp, &r.data)) {
            Some(event) => log.events.push(event),
            None => log.damaged += 1,
        }
    }
    log.events.sort_by_key(|e| e.record);
    log
}

fn event(record: u64, time: Timestamp, json: &Value) -> Option<Event> {
    let event = json.get("Event")?;
    let system = event.get("System")?;
    let id = system.get("EventID")?;
    let mut data = Vec::new();
    for part in ["EventData", "UserData"] {
        if let Some(values) = event.get(part) {
            flatten(values, &mut data);
        }
    }
    Some(Event {
        record,
        time,
        source: system
            .pointer("/Provider/#attributes/Name")?
            .as_str()?
            .to_owned(),
        id: id.as_u64().or_else(|| id.get("#text")?.as_u64())?,
        data,
    })
}

fn flatten(values: &Value, data: &mut Vec<(String, String)>) {
    for (name, value) in values.as_object().into_iter().flatten() {
        match value {
            _ if name == "#attributes" => {}
            Value::Object(inner) => match inner.get("#text") {
                Some(Value::Array(texts)) => {
                    let numbered = texts.iter().enumerate();
                    data.extend(numbered.map(|(i, text)| ((i + 1).to_string(), plain(text))));
                }
                Some(text) if name == "Data" => data.push(("1".into(), plain(text))),
                Some(text) => data.push((name.clone(), plain(text))),
                None => flatten(value, data),
            },
            _ => data.push((name.clone(), plain(value))),
        }
    }
}

fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn data(json: Value) -> Vec<(String, String)> {
        let system =
            json!({"Provider": {"#attributes": {"Name": "disk"}}, "EventID": {"#text": 7}});
        let mut event = json!({"Event": {"System": system}});
        event["Event"]
            .as_object_mut()
            .unwrap()
            .extend(json.as_object().unwrap().clone());
        let event = super::event(1, Timestamp::UNIX_EPOCH, &event).unwrap();
        assert!(event.is("disk", 7));
        event.data
    }

    fn pairs(of: &[(&str, &str)]) -> Vec<(String, String)> {
        of.iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn every_shape_of_values_is_read() {
        let named = json!({"EventData": {"BugcheckCode": 126, "param1": "0x7e"}});
        assert_eq!(
            data(named),
            pairs(&[("BugcheckCode", "126"), ("param1", "0x7e")])
        );
        let old = json!({"EventData": {"Data": {"#text": ["", "two"]}, "Binary": "00"}});
        assert_eq!(
            data(old),
            pairs(&[("1", ""), ("2", "two"), ("Binary", "00")])
        );
        let one = json!({"EventData": {"Data": {"#text": "alone"}}});
        assert_eq!(data(one), pairs(&[("1", "alone")]));
        let user =
            json!({"UserData": {"Change": {"#attributes": {"xmlns": "x"}, "Package": "KB1"}}});
        assert_eq!(data(user), pairs(&[("Package", "KB1")]));
        assert_eq!(data(json!({"EventData": null})), []);
    }

    #[test]
    fn a_file_that_is_no_event_log_gives_no_events() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("System.evtx");
        for bytes in [&b""[..], b"ElfFile\0", &[0; 5000], &[0xff; 70_000]] {
            fs::write(&path, bytes).unwrap();
            let log = read(&path).unwrap();
            assert!(log.events.is_empty() && log.damaged > 0);
        }
        assert!(read(&dir.path().join("missing")).is_err());
    }
}
