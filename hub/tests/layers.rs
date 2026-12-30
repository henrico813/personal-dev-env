//! Checks that calls between the folders of `src/` go one way, by
//! reading each source file as text. Command files call capability
//! folders, which call each other, `shared/` and `external/`. Those two
//! call no capability, and only the programs, `main.rs` and
//! `bin/docs.rs`, call `commands/`.
//!
//! A call counts when a line names `crate::<folder>`, so a `use` that
//! names the folder only inside braces, such as `use crate::{sessions}`,
//! is not seen.

use std::fs;
use std::path::{Path, PathBuf};

use clap::CommandFactory;
use hub::commands::cli::Cli;
use regex::Regex;

/// The folders of `src/` that are layers of their own, not capabilities.
const LAYER_FOLDERS: [&str; 3] = ["commands", "shared", "external"];

/// One source file, with its path under `src/`, such as `shared/events.rs`.
struct SourceFile {
    path: PathBuf,
    text: String,
}

impl SourceFile {
    /// The folders above the file, such as `["decisions", "rules"]`.
    fn list_folders(&self) -> Vec<String> {
        let mut parts: Vec<String> = self
            .path
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .collect();
        parts.pop();
        parts
    }

    /// The file name without `.rs`, such as `events`.
    fn find_stem(&self) -> String {
        self.path
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }
}

/// Reads every `.rs` file under `src/`, sorted by path.
fn read_source_files() -> Vec<SourceFile> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    let mut folders = vec![src.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = fs::read_to_string(&path).unwrap();
                let path = path.strip_prefix(&src).unwrap().to_path_buf();
                files.push(SourceFile { path, text });
            }
        }
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    files
}

/// Names each folder of `src/` except `LAYER_FOLDERS`. Most are
/// capability folders. `reference` holds no capability and follows the
/// same rules. The programs in `bin` call `hub::` paths, not `crate::`
/// ones, so no check here sees their calls.
fn list_capabilities(files: &[SourceFile]) -> Vec<String> {
    let mut capabilities: Vec<String> = files
        .iter()
        .filter_map(|file| file.list_folders().into_iter().next())
        .filter(|folder| !LAYER_FOLDERS.contains(&folder.as_str()))
        .collect();
    capabilities.dedup();
    capabilities
}

/// Returns `src/FILE:LINE: TEXT` for each line of `files` that names
/// `crate::<folder>` for one of `folders`.
fn find_calls(files: &[&SourceFile], folders: &[String]) -> Vec<String> {
    let pattern = Regex::new(&format!(r"crate::({})\b", folders.join("|"))).unwrap();
    let mut calls = Vec::new();
    for file in files {
        for (index, line) in file.text.lines().enumerate() {
            if pattern.is_match(line) {
                let path = file.path.display();
                calls.push(format!("src/{path}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    calls
}

/// Whether a file stem is a command's name or ends with `_<name>`, such
/// as `session_start` for `start`.
fn is_named_for_command(stem: &str, command: &str) -> bool {
    let is_command = stem == command;
    let ends_with_word = stem.ends_with(&format!("_{command}"));
    is_command || ends_with_word
}

/// The commands layer reads flags and sits on top of the others. A
/// capability that called up into it would tie the layers in a loop.
#[test]
fn nothing_outside_commands_calls_commands() {
    let files = read_source_files();
    let outside: Vec<&SourceFile> = files
        .iter()
        .filter(|file| {
            file.list_folders()
                .first()
                .is_none_or(|folder| folder != "commands")
        })
        .filter(|file| file.path != Path::new("main.rs"))
        .collect();

    let calls = find_calls(&outside, &["commands".to_string()]);

    assert!(
        calls.is_empty(),
        "only commands/ and main.rs may name crate::commands; move the code down a layer:\n{}",
        calls.join("\n")
    );
}

/// `shared/` and `external/` are the bottom layer, which every
/// capability calls. One call from them into a capability would let two
/// capabilities depend on each other through it.
#[test]
fn shared_and_external_call_no_capability() {
    let files = read_source_files();
    let capabilities = list_capabilities(&files);
    let bottom: Vec<&SourceFile> = files
        .iter()
        .filter(|file| {
            file.list_folders()
                .first()
                .is_some_and(|folder| folder == "shared" || folder == "external")
        })
        .collect();

    let calls = find_calls(&bottom, &capabilities);

    assert!(
        calls.is_empty(),
        "shared/ and external/ may not name a capability; move the code to its users:\n{}",
        calls.join("\n")
    );
}

/// A work file named for a command, such as `session_start.rs` beside
/// `hub start`, makes `cargo test start::` run its tests too, and gives
/// a file search two files for one name. A folder named for a command,
/// such as `decisions/rules/`, holds only that command's work and may
/// keep the name.
#[test]
fn work_file_names_never_end_with_commands() {
    let commands: Vec<String> = Cli::command()
        .get_subcommands()
        .map(|command| command.get_name().replace('-', "_"))
        .collect();
    let files = read_source_files();
    let capabilities = list_capabilities(&files);

    let mut misnamed = Vec::new();
    for file in &files {
        let folders = file.list_folders();
        let stem = file.find_stem();
        let in_capability = folders
            .first()
            .is_some_and(|folder| capabilities.contains(folder));
        let in_command_folder = folders
            .iter()
            .skip(1)
            .any(|folder| commands.contains(folder));
        let is_folder_root = stem == "mod";
        if !in_capability || in_command_folder || is_folder_root {
            continue;
        }
        if let Some(command) = commands
            .iter()
            .find(|command| is_named_for_command(&stem, command))
        {
            let path = file.path.display();
            misnamed.push(format!("src/{path}: ends with the command name {command}"));
        }
    }

    assert!(
        misnamed.is_empty(),
        "name each work file for what it does or keeps, not for a command:\n{}",
        misnamed.join("\n")
    );
}
