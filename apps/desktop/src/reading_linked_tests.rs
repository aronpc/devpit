//! The search through the linked projects' artifacts, on temporary
//! directories with the data spelled out: no store, no real home.

use std::path::{Path, PathBuf};

use super::*;

/// One project's artifacts folder, made under `home`.
fn artifacts_in(home: &Path, name: &str) -> PathBuf {
    let folder = home.join(name).join("artifacts");
    std::fs::create_dir_all(&folder).expect("the artifacts folder");
    folder
}

/// A linked project called `name`, reading from `folder`.
fn linked(name: &str, folder: PathBuf) -> LinkedArtifacts {
    LinkedArtifacts {
        name: name.to_owned(),
        folder,
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
    std::fs::write(path, text).expect("the file");
}

/// The root is read as it always was when the file is there, and nothing
/// behind it is reached.
#[test]
fn the_root_is_read_when_the_file_is_there() {
    let root = tempfile::tempdir().expect("tempdir");
    write(&root.path().join("notes.txt"), "from the root\n");
    let read = read("an id nothing looks up", root.path(), "notes.txt".into())
        .expect("the root's own reading");
    assert_eq!(read.text.as_deref(), Some("from the root\n"));
    assert_eq!(read.path, "notes.txt");
}

/// A file missing from the root comes back from the one linked project,
/// named by its absolute path so the screen opens it read-only.
#[test]
fn a_missing_file_comes_from_the_one_linked_project() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    let folder = artifacts_in(home.path(), "one");
    write(
        &folder.join("reports").join("late.md"),
        "from the artifacts\n",
    );
    let read = linked_reading(
        root.path(),
        "reports/late.md",
        home.path(),
        &[linked("One project of mine", folder.clone())],
    )
    .expect("the linked reading");
    assert_eq!(read.text.as_deref(), Some("from the artifacts\n"));
    let at = folder
        .join("reports")
        .join("late.md")
        .canonicalize()
        .expect("the artifact");
    assert_eq!(read.path, at.display().to_string());
}

/// An id with no row of its own is skipped, and the next id is still
/// searched: a link outliving its project is not the file's absence.
#[test]
fn an_id_no_longer_registered_is_skipped_and_the_next_still_answers() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    let folder = artifacts_in(home.path(), "two");
    write(&folder.join("kept.txt"), "still found\n");
    let lookup = |id: &str| match id {
        "gone" => Ok(None),
        _ => Ok(Some(("Another project of mine".to_owned(), folder.clone()))),
    };
    let linked = artifacts_of(&["gone".to_owned(), "there".to_owned()], lookup)
        .expect("the list of linked projects");
    assert_eq!(linked.len(), 1, "the stale id became a project");
    assert_eq!(linked[0].name, "Another project of mine");
    let read =
        linked_reading(root.path(), "kept.txt", home.path(), &linked).expect("the linked reading");
    assert_eq!(read.text.as_deref(), Some("still found\n"));
}

/// Two linked projects having the file is an error naming both: picking one
/// for the person would be a guess.
#[test]
fn two_projects_with_the_same_file_name_them_both() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    let one = artifacts_in(home.path(), "one");
    let two = artifacts_in(home.path(), "two");
    write(&one.join("shared.txt"), "one\n");
    write(&two.join("shared.txt"), "two\n");
    let err = linked_reading(
        root.path(),
        "shared.txt",
        home.path(),
        &[
            linked("One project of mine", one),
            linked("The other project", two),
        ],
    )
    .expect_err("two places have it");
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(
        err.message.contains("One project of mine"),
        "{}",
        err.message
    );
    assert!(err.message.contains("The other project"), "{}", err.message);
}

/// Nowhere is an error naming every path that was tried, the root's own
/// among them.
#[test]
fn a_file_found_nowhere_names_every_path_tried_including_the_roots() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    let one = artifacts_in(home.path(), "one");
    let err = linked_reading(
        root.path(),
        "gone.txt",
        home.path(),
        &[linked("One project of mine", one.clone())],
    )
    .expect_err("nothing has it");
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(
        err.message
            .contains(&root.path().join("gone.txt").display().to_string()),
        "{}",
        err.message
    );
    assert!(
        err.message
            .contains(&one.join("gone.txt").display().to_string()),
        "{}",
        err.message
    );
}

/// An artifacts folder that was never made is no candidate: a project
/// linked before it saved anything out of a checkout is still linked.
#[test]
fn a_missing_artifacts_folder_is_no_candidate() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    let absent = home.path().join("never-made").join("artifacts");
    let alone = linked_reading(
        root.path(),
        "x.txt",
        home.path(),
        &[linked("A project yet to save anything", absent.clone())],
    )
    .expect_err("nowhere has it");
    assert_eq!(alone.code, ErrorCode::NotFound);
    let folder = artifacts_in(home.path(), "later");
    write(&folder.join("x.txt"), "from the folder that exists\n");
    let read = linked_reading(
        root.path(),
        "x.txt",
        home.path(),
        &[
            linked("A project yet to save anything", absent),
            linked("A project that saved it", folder),
        ],
    )
    .expect("the folder that exists answers");
    assert_eq!(read.text.as_deref(), Some("from the folder that exists\n"));
}

/// `..` out of the root is refused as it always was, with the target there.
#[test]
fn a_path_climbing_out_of_the_root_is_refused_with_the_target_there() {
    let root = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("tempdir");
    write(&outside.path().join("target.txt"), "out there\n");
    let sibling = outside.path().file_name().expect("a name");
    let climb = format!("../{}/target.txt", sibling.to_string_lossy());
    let err =
        read("an id nothing looks up", root.path(), climb).expect_err("the climb was allowed");
    assert_eq!(err.code, ErrorCode::Forbidden);
}

/// A symlink out of the root is refused with its target there.
#[cfg(unix)]
#[test]
fn a_symlink_out_of_the_root_is_refused_with_the_target_there() {
    let root = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("tempdir");
    write(&outside.path().join("target.md"), "out there\n");
    std::os::unix::fs::symlink(
        outside.path().join("target.md"),
        root.path().join("link.md"),
    )
    .expect("the link");
    let err = read("an id nothing looks up", root.path(), "link.md".into())
        .expect_err("the link was followed out");
    assert_eq!(err.code, ErrorCode::Forbidden);
}

/// `..` out of a linked folder is refused with the target sitting right
/// beside it: the folder is the root of its own reading.
#[test]
fn a_path_climbing_out_of_a_linked_folder_is_refused_with_the_target_there() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    let folder = artifacts_in(home.path(), "one");
    write(
        &folder
            .parent()
            .expect("its project folder")
            .join("target.txt"),
        "beside\n",
    );
    let err = linked_reading(
        root.path(),
        "../target.txt",
        home.path(),
        &[linked("One project of mine", folder)],
    )
    .expect_err("the climb was allowed");
    assert_eq!(err.code, ErrorCode::Forbidden);
}

/// A symlink out of a linked folder is refused with its target there.
#[cfg(unix)]
#[test]
fn a_symlink_out_of_a_linked_folder_is_refused_with_the_target_there() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    let folder = artifacts_in(home.path(), "one");
    let beside = folder
        .parent()
        .expect("its project folder")
        .join("target.md");
    write(&beside, "beside\n");
    std::os::unix::fs::symlink(&beside, folder.join("link.md")).expect("the link");
    let err = linked_reading(
        root.path(),
        "link.md",
        home.path(),
        &[linked("One project of mine", folder)],
    )
    .expect_err("the link was followed out");
    assert_eq!(err.code, ErrorCode::Forbidden);
}

/// An artifacts folder that is itself a link out of devpit's home is
/// refused outright: nothing outside the home is read from, whatever the
/// row says.
#[cfg(unix)]
#[test]
fn an_artifacts_folder_linked_out_of_devpits_home_is_refused() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    let away = tempfile::tempdir().expect("tempdir");
    write(&away.path().join("x.txt"), "away\n");
    let folder = home.path().join("pointed-away");
    std::os::unix::fs::symlink(away.path(), &folder).expect("the link");
    let err = linked_reading(
        root.path(),
        "x.txt",
        home.path(),
        &[linked("A project pointed away", folder)],
    )
    .expect_err("the folder outside was read");
    assert_eq!(err.code, ErrorCode::Forbidden);
}

/// A `..` that stays inside is accepted, in the root and in a linked
/// folder alike: containment is judged after resolving, not by spelling.
#[test]
fn a_dotdot_that_stays_inside_is_still_accepted() {
    let home = tempfile::tempdir().expect("tempdir");
    let root = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(root.path().join("a")).expect("the folder");
    write(&root.path().join("b.txt"), "the root\n");
    let read = read("an id nothing looks up", root.path(), "a/../b.txt".into())
        .expect("the root's own reading");
    assert_eq!(read.text.as_deref(), Some("the root\n"));
    let folder = artifacts_in(home.path(), "one");
    std::fs::create_dir_all(folder.join("sub")).expect("the folder");
    write(&folder.join("c.md"), "the artifacts\n");
    let read = linked_reading(
        root.path(),
        "sub/../c.md",
        home.path(),
        &[linked("One project of mine", folder)],
    )
    .expect("the linked reading");
    assert_eq!(read.text.as_deref(), Some("the artifacts\n"));
}
