//! An orchestrator's settings — the projects linked to it and the account it
//! speaks as — kept here, by its folder.
//!
//! They used to be a file inside that folder, which the orchestrator's own
//! chat edits freely: it could link itself to any project or change account
//! on its own. The store is out of its reach. What an older devpit wrote in the
//! folder is brought in once, the first time it is asked, and not read again.

use std::path::Path;

use serde_json::{json, Value};

use crate::home::ORCHESTRATOR_SETTINGS;
use crate::store::settings::{read_preference, write_preference};
use crate::store::{Store, StoreError};

#[cfg(test)]
use std::sync::{mpsc, Mutex};

/// The most of a legacy settings file read: it is a line of JSON.
const LEGACY_MOST: u64 = 4096;

fn key_of(folder: &Path) -> String {
    let folder = folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf());
    format!("orchestrator.settings:{}", folder.display())
}

fn object(text: &str) -> Value {
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// What the folder's own file said, for the one time it is brought in.
fn legacy(folder: &Path) -> Value {
    let file = folder.join(ORCHESTRATOR_SETTINGS);
    match std::fs::metadata(&file) {
        Ok(meta) if meta.len() <= LEGACY_MOST => {
            object(&std::fs::read_to_string(file).unwrap_or_default())
        }
        _ => json!({}),
    }
}

/// The key a parked first read is held for, with one channel to say the
/// reader arrived and one to let it go.
#[cfg(test)]
type FirstReadGap = (String, mpsc::Sender<()>, mpsc::Receiver<()>);

/// Test seam: when the first read of exactly these settings finds nothing,
/// the reading connection parks here, between that read and the legacy
/// import's write. cfg(test) only — production never pauses between the two.
#[cfg(test)]
static FIRST_READ_GAP: Mutex<Option<FirstReadGap>> = Mutex::new(None);

#[cfg(test)]
fn hold_the_first_read(key: &str) {
    let gap = FIRST_READ_GAP.lock().expect("gap");
    let Some((held, arrived, release)) = gap.as_ref() else {
        return;
    };
    if held != key {
        return;
    }
    arrived.send(()).expect("the test is listening");
    release.recv().expect("the test lets go");
}

impl Store {
    /// The settings of the orchestrator in `folder`, as an object.
    ///
    /// Bringing the folder's own file in is a write, so it happens in one
    /// immediate transaction that rereads first: a writer landing a setting
    /// while this connection sat between its read of nothing and its import
    /// used to have the import commit over it.
    pub fn orchestrator_settings(&self, folder: &Path) -> Result<Value, StoreError> {
        let key = key_of(folder);
        if let Some(kept) = self.preference(&key)? {
            return Ok(object(&kept));
        }
        #[cfg(test)]
        hold_the_first_read(&key);
        let tx = self.writing()?;
        let brought = match read_preference(&tx, &key)? {
            // Another connection created the row while this one was getting
            // the lock: its settings stand, not the folder's file.
            Some(kept) => return Ok(object(&kept)),
            None => legacy(folder),
        };
        write_preference(&tx, &key, &brought.to_string())?;
        tx.commit()?;
        Ok(brought)
    }

    /// When the settings of the orchestrator in `folder` last changed, in
    /// seconds: what sync orders a change to them by.
    pub fn orchestrator_settings_at(&self, folder: &Path) -> Result<Option<i64>, StoreError> {
        Ok(self.preference_stamped(&key_of(folder))?.map(|(_, at)| at))
    }

    /// One setting of the orchestrator in `folder` changed, the rest kept.
    pub fn set_orchestrator_setting(
        &self,
        folder: &Path,
        name: &str,
        value: Value,
    ) -> Result<(), StoreError> {
        self.set_orchestrator_settings(folder, &[(name, value)])
    }

    /// Several settings of the orchestrator in `folder`, changed together:
    /// they all land or none does.
    ///
    /// Read, change and write happen in one immediate transaction. The
    /// settings are a single row, and writers on other connections — a
    /// heartbeat or a handed routine, outside the desktop's closing lock —
    /// used to read that row before another's write and commit over it,
    /// taking whatever the other had just added away.
    pub fn set_orchestrator_settings(
        &self,
        folder: &Path,
        entries: &[(&str, Value)],
    ) -> Result<(), StoreError> {
        let key = key_of(folder);
        let tx = self.writing()?;
        let mut all = match read_preference(&tx, &key)? {
            Some(kept) => object(&kept),
            None => legacy(folder),
        };
        for (name, value) in entries {
            all[*name] = value.clone();
        }
        write_preference(&tx, &key, &all.to_string())?;
        Ok(tx.commit()?)
    }
}

#[cfg(test)]
#[path = "orchestrators_tests.rs"]
mod tests;
