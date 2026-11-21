//! The conversations a routine's delivered runs became: one per run
//! delivered — a retried handoff adds none — oldest first, kept for the
//! screen that reads a routine's past.

use std::collections::BTreeMap;
use std::path::Path;

use devpit_core::Store;
use devpit_rpc::RpcError;
use serde_json::json;

/// Where a routine's conversations are kept, among its orchestrator's settings.
pub(crate) const CONVERSATIONS: &str = "conversations";

/// Every routine's conversations, oldest first, by routine id.
pub(crate) type All = BTreeMap<String, Vec<String>>;

/// One delivered run's conversation, in its routine's past: newest last.
pub(crate) fn linked(all: &mut All, id: &str, conversation: &str) {
    all.entry(id.to_owned())
        .or_default()
        .push(conversation.to_owned());
}

/// A routine's conversations, oldest first.
pub(crate) fn of(all: &All, id: &str) -> Vec<String> {
    all.get(id).cloned().unwrap_or_default()
}

pub(crate) fn read(store: &Store, folder: &Path) -> All {
    store
        .orchestrator_settings(folder)
        .ok()
        .and_then(|all| serde_json::from_value(all[CONVERSATIONS].clone()).ok())
        .unwrap_or_default()
}

/// The clock keeps the history with a run's outcome; until it does, only
/// the tests call this.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn keep(store: &Store, folder: &Path, all: &All) -> Result<(), RpcError> {
    Ok(store.set_orchestrator_setting(folder, CONVERSATIONS, json!(all))?)
}

#[cfg(test)]
#[path = "routine_history_tests.rs"]
mod tests;
