//! Reading a relative path out of the artifacts of the linked projects.
//!
//! A chat names a file by its path from a checkout; the same relative path
//! in an artifact saved out of one is a different file, and the screen that
//! opens the first can open the other. Only a file missing from the root
//! starts the search — every other refusal leaves as it always did.

use std::path::{Path, PathBuf};

use devpit_core::i18n::t;
use devpit_core::tree::resolve;
use devpit_core::{Store, TreeError};
use devpit_rpc::{ErrorCode, FileContents, RpcError};

/// One linked project to look in: its name, and its artifacts folder —
/// built by `ProjectHome`, never spelled here.
pub(crate) struct LinkedArtifacts {
    pub(crate) name: String,
    pub(crate) folder: PathBuf,
}

/// The whole of `file.read`: this project's root first, then the artifacts
/// of the projects it is linked to.
pub(crate) fn read_now(
    project_id: &str,
    worktree_id: Option<&str>,
    path: String,
) -> Result<FileContents, RpcError> {
    let root = crate::roots::root_of(project_id, worktree_id)?;
    read(project_id, &root, path)
}

/// The first attempt in `root`, and the search behind it. The cause is
/// classified here, before it becomes an error: only absence starts a
/// search, and everything else is refused exactly as before.
pub(crate) fn read(project_id: &str, root: &Path, path: String) -> Result<FileContents, RpcError> {
    match resolve(root, &path) {
        Ok(resolved) => crate::files::contents_at(&resolved, path),
        Err(TreeError::Unreadable { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            from_linked(project_id, root, &path)
        }
        Err(err) => Err(RpcError::new(ErrorCode::Forbidden, err.to_string())),
    }
}

/// The search, through the one store the links live in. A project with no
/// links searches nothing: the file is nowhere, and the error says so.
fn from_linked(project_id: &str, root: &Path, relative: &str) -> Result<FileContents, RpcError> {
    let store = crate::projects::store()?;
    let home = Store::root()?;
    let ids = store
        .project(project_id)?
        .map(|row| crate::orchestrator_links::linked_in(&store, Path::new(&row.root_path)))
        .unwrap_or_default();
    let lookup = |id: &str| {
        store
            .project(id)?
            .map(|row| {
                crate::projects::home_of(&store, &home, id).map(|one| (row.name, one.artifacts()))
            })
            .transpose()
    };
    linked_reading(root, relative, &home, &artifacts_of(&ids, lookup)?)
}

/// The projects `ids` name, each with its artifacts folder. An id that no
/// longer has a row is skipped and the ones after it are still searched: a
/// link outliving its project is a stale row, not the file's absence.
pub(crate) fn artifacts_of<F>(ids: &[String], lookup: F) -> Result<Vec<LinkedArtifacts>, RpcError>
where
    F: Fn(&str) -> Result<Option<(String, PathBuf)>, RpcError>,
{
    let mut linked = Vec::new();
    for id in ids {
        if let Some((name, folder)) = lookup(id)? {
            linked.push(LinkedArtifacts { name, folder });
        }
    }
    Ok(linked)
}

/// Where the search for a relative path ended.
pub(crate) enum Found {
    /// The one place that has it: the folder (the root of its own reading)
    /// and the file itself, resolved.
    One { folder: PathBuf, at: PathBuf },
    /// More than one linked project has it: their names.
    Several(Vec<String>),
    /// None does: every path that was tried, the root's included.
    Nowhere(Vec<String>),
}

/// The rule of the search. Each artifacts folder is the root of its own
/// reading — `..` and links are judged by containment after resolving, as
/// against a project root — and the folder itself, once resolved, has to
/// stay inside devpit's home. An absent folder is no candidate; any other
/// failure to reach one is an error, because a place that could not be
/// opened is a place whose being the only one could not be checked.
pub(crate) fn search(
    root: &Path,
    relative: &str,
    home: &Path,
    linked: &[LinkedArtifacts],
) -> Result<Found, RpcError> {
    let home = home
        .canonicalize()
        .map_err(|err| RpcError::internal(err.to_string()))?;
    let mut tried = vec![root.join(relative).display().to_string()];
    let mut found: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    for one in linked {
        tried.push(one.folder.join(relative).display().to_string());
        let folder = match one.folder.canonicalize() {
            Ok(folder) => folder,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(RpcError::new(
                    ErrorCode::Forbidden,
                    TreeError::Unreadable {
                        path: one.folder.clone(),
                        source: err,
                    }
                    .to_string(),
                ))
            }
        };
        if !folder.starts_with(&home) {
            return Err(RpcError::new(
                ErrorCode::Forbidden,
                t(
                    "error.linkedArtifactsNotInHome",
                    &[("path", &one.folder.display().to_string())],
                ),
            ));
        }
        match resolve(&folder, relative) {
            Ok(at) => found.push((one.name.clone(), folder, at)),
            Err(TreeError::Unreadable { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(RpcError::new(ErrorCode::Forbidden, err.to_string())),
        }
    }
    if found.len() > 1 {
        return Ok(Found::Several(
            found.into_iter().map(|(name, ..)| name).collect(),
        ));
    }
    match found.into_iter().next() {
        Some((_, folder, at)) => Ok(Found::One { folder, at }),
        None => Ok(Found::Nowhere(tried)),
    }
}

/// The search answered: the one artifact read through `contents` and named
/// by its absolute path, so the screen opens it read-only — or why not.
pub(crate) fn linked_reading(
    root: &Path,
    relative: &str,
    home: &Path,
    linked: &[LinkedArtifacts],
) -> Result<FileContents, RpcError> {
    match search(root, relative, home, linked)? {
        Found::One { folder, at } => {
            let mut read = crate::files::contents(&folder, relative.to_owned())?;
            read.path = at.display().to_string();
            Ok(read)
        }
        Found::Several(names) => Err(RpcError::new(
            ErrorCode::Conflict,
            t(
                "error.fileInSeveralProjects",
                &[("path", relative), ("names", &names.join(", "))],
            ),
        )),
        Found::Nowhere(tried) => Err(RpcError::new(
            ErrorCode::NotFound,
            t(
                "error.fileInNoProject",
                &[("path", relative), ("paths", &tried.join(", "))],
            ),
        )),
    }
}

#[cfg(test)]
#[path = "reading_linked_tests.rs"]
mod tests;
