// SPDX-License-Identifier: MIT OR Apache-2.0
//! Git-compatible entrypoints over the imported native Rust engine.
//! Git commands use the native engine. Explicit Rit options expose immutable
//! source reads and the repository's omdb metadata catalog.

use std::{ffi::OsString, path::Path, process::ExitCode};

pub mod catalog;
mod catalog_cli;
pub mod frontend;
mod grit;
pub mod lore;
pub mod snapshot;
mod snapshot_cli;

/// Run the standard Git interface, including installed `git-*` helper names.
pub fn main() -> ExitCode {
    let mut invocation = std::env::args_os();
    let executable = invocation.next().unwrap_or_else(|| OsString::from("rit"));
    let basename = Path::new(&executable)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("rit");
    let raw_args: Vec<OsString> = invocation.collect();
    // An explicit Rit-only option keeps Git command names, aliases, and helper
    // dispatch unchanged. Preserve OsString until the snapshot path is decoded.
    if basename == "rit" && raw_args.first().is_some_and(|arg| arg == "--rit-db") {
        return match catalog_cli::run(&raw_args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("rit db: {error}");
                ExitCode::from(error.exit_code())
            }
        };
    }
    frontend::run(basename, raw_args, |repository, name| {
        catalog::SnapshotCatalog::open(repository)
            .and_then(|catalog| catalog.snapshot(name))
            .map_err(|error| sley::GitError::Command(error.to_string()))
    })
}
