// SPDX-License-Identifier: MIT OR Apache-2.0
//! Shared native entrypoint for standalone Rit and embedded Git hosts.

use crate::{snapshot::Snapshot, snapshot_cli};
use std::{ffi::OsString, path::Path, process::ExitCode};

/// Keep host arguments byte-exact. Only a saved snapshot requires a catalog.
pub fn run(
    basename: &str,
    raw_args: Vec<OsString>,
    open_saved: impl FnOnce(&Path, &str) -> sley::Result<Snapshot>,
) -> ExitCode {
    if basename == "rit" && raw_args.first().is_some_and(|arg| arg == "--rit-snapshot") {
        return match snapshot_cli::run(&raw_args[1..], open_saved) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("rit snapshot: {error}");
                ExitCode::from(128)
            }
        };
    }
    let mut args: Vec<String> = raw_args
        .into_iter()
        .map(sley_cli::argv_string_from_os)
        .collect();
    let result = if basename == "scalar" {
        sley_cli::run_scalar(args)
    } else {
        if let Some(helper) = basename.strip_prefix("git-") {
            args.insert(0, helper.to_owned());
        }
        sley_cli::run(args)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if sley_cli::cli_reported_status(&error).is_none() {
                match &error {
                    sley::GitError::InvalidFormat(message)
                        if message.starts_with("fatal: ") || message.starts_with("error: ") =>
                    {
                        eprintln!("{message}");
                    }
                    _ => eprintln!("{basename}: {error}"),
                }
            }
            ExitCode::from(sley_cli::cli_exit_code(&error) as u8)
        }
    }
}
