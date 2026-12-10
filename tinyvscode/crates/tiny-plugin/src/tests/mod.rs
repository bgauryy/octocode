mod audit_contract;
mod bounded_reads;
mod buffers;
mod examples;
mod legacy_core;
mod legacy_v4;
mod net;
mod profile;
mod v1;

use std::sync::{Arc, Mutex};

use crate::Host;

pub(super) type Stored = Arc<Mutex<Vec<(String, Vec<u8>)>>>;
pub(super) type Notified = Arc<Mutex<Vec<String>>>;

#[derive(Default)]
pub(super) struct Recorded {
    pub(super) stored: Stored,
    pub(super) notified: Notified,
}

impl Host for Recorded {
    fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        (path == "notes.txt").then(|| b"from the workspace".to_vec())
    }
    fn changes(&mut self) -> String {
        "row\tlib.rs\tsrc\topen:src/lib.rs:12\nplain line\n".to_owned()
    }
    fn diff(&mut self, _: &str, _: bool) -> Option<String> {
        None
    }
    fn storage_get(&mut self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn storage_set(&mut self, key: &str, value: &[u8]) -> bool {
        self.stored
            .lock()
            .unwrap()
            .push((key.to_owned(), value.to_vec()));
        true
    }
    fn run_in_terminal(&mut self, _: &str) {}
    fn notify(&mut self, json: &str) -> bool {
        self.notified.lock().unwrap().push(json.to_owned());
        true
    }
}

pub(super) fn data_folder(manifest: &str) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("plugin.toml"), manifest).unwrap();
    dir
}
