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
        sley_cli::blob_stream::with_blob_streamer(copy_loose_blob, || {
            sley_cli::blob_stream::with_packed_blob_streamer(copy_packed_blob, || {
                sley_cli::run(args)
            })
        })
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

fn copy_loose_blob(
    path: &Path,
    format: sley::ObjectFormat,
    oid: &sley::ObjectId,
    out: &mut dyn std::io::Write,
) -> sley::Result<bool> {
    crate::grit::stream_path(path, format, oid, out).map_err(|error| {
        match error.downcast::<std::io::Error>() {
            Ok(error)
                if error.raw_os_error().is_some()
                    || matches!(
                        error.kind(),
                        std::io::ErrorKind::BrokenPipe
                            | std::io::ErrorKind::WriteZero
                            | std::io::ErrorKind::PermissionDenied
                            | std::io::ErrorKind::Interrupted
                    ) =>
            {
                sley::GitError::from(error)
            }
            Ok(error) => {
                sley::GitError::InvalidObject(format!("corrupt loose object '{oid}': {error}"))
            }
            Err(error) => {
                sley::GitError::InvalidObject(format!("corrupt loose object '{oid}': {error:#}"))
            }
        }
    })
}

pub(crate) fn copy_packed_blob(
    input: &mut dyn std::io::Read,
    size: u64,
    format: sley::ObjectFormat,
    oid: &sley::ObjectId,
    out: &mut dyn std::io::Write,
) -> sley::Result<bool> {
    crate::grit::stream_packed(input, size, format, oid, out).map_err(|error| {
        if let Some(error) = error.downcast_ref::<std::io::Error>() {
            if error.raw_os_error().is_some()
                || matches!(
                    error.kind(),
                    std::io::ErrorKind::BrokenPipe
                        | std::io::ErrorKind::WriteZero
                        | std::io::ErrorKind::PermissionDenied
                        | std::io::ErrorKind::Interrupted
                )
            {
                return sley::GitError::from(std::io::Error::new(error.kind(), error.to_string()));
            }
        }
        sley::GitError::InvalidObject(format!("corrupt packed object '{oid}': {error:#}"))
    })
}
