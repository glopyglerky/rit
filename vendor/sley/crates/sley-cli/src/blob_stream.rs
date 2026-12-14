// SPDX-License-Identifier: MIT OR Apache-2.0
//! Invocation-scoped embedding hook for copying one resolved loose blob.
use sley::{ObjectFormat, ObjectId, Result};
use std::{
    cell::Cell,
    io::{Read, Write},
    path::Path,
};

/// The caller has resolved aliases, the revision and replacement references,
/// and selected a primary loose file after checking the ODB's pack precedence.
/// Return false without output to decline. Errors must never be retried after
/// writing. A supplied writer is borrowed only for the duration of this call.
pub type BlobStreamer = fn(&Path, ObjectFormat, &ObjectId, &mut dyn Write) -> Result<bool>;
pub type PackedBlobStreamer =
    fn(&mut dyn Read, u64, ObjectFormat, &ObjectId, &mut dyn Write) -> Result<bool>;
thread_local! { static PACKED: Cell<Option<PackedBlobStreamer>> = const { Cell::new(None) }; }
thread_local! { static STREAMER: Cell<Option<BlobStreamer>> = const { Cell::new(None) }; }

/// Supply a native blob reader for this thread's invocation and restore the
/// preceding hook even when the invocation unwinds. Nested calls are scoped.
pub fn with_blob_streamer<T>(streamer: BlobStreamer, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<BlobStreamer>);
    impl Drop for Reset {
        fn drop(&mut self) {
            STREAMER.with(|slot| slot.set(self.0));
        }
    }
    let prior = STREAMER.with(|slot| slot.replace(Some(streamer)));
    let _reset = Reset(prior);
    run()
}
pub(crate) fn installed() -> bool {
    STREAMER.with(|slot| slot.get().is_some())
}
pub(crate) fn copy(
    path: &Path,
    format: ObjectFormat,
    oid: &ObjectId,
    out: &mut dyn Write,
) -> Result<bool> {
    match STREAMER.with(|slot| slot.get()) {
        Some(streamer) => streamer(path, format, oid, out),
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decline(_: &Path, _: ObjectFormat, _: &ObjectId, _: &mut dyn Write) -> Result<bool> {
        Ok(false)
    }

    #[test]
    fn nested_hooks_restore_the_parent_invocation() {
        assert!(!installed());
        with_blob_streamer(decline, || {
            assert!(installed());
            with_blob_streamer(decline, || assert!(installed()));
            assert!(installed());
        });
        assert!(!installed());
    }

    #[test]
    fn unwind_restores_the_preceding_hook() {
        assert!(!installed());
        let result = std::panic::catch_unwind(|| {
            with_blob_streamer(decline, || panic!("stop this invocation"))
        });
        assert!(result.is_err());
        assert!(!installed());
    }
}

/// Scope a pinned packed-entry reader to the same invocation as the loose hook.
pub fn with_packed_blob_streamer<T>(streamer: PackedBlobStreamer, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<PackedBlobStreamer>);
    impl Drop for Reset {
        fn drop(&mut self) {
            PACKED.with(|slot| slot.set(self.0));
        }
    }
    let _reset = Reset(PACKED.with(|slot| slot.replace(Some(streamer))));
    run()
}
pub(crate) fn packed_installed() -> bool {
    PACKED.with(|slot| slot.get().is_some())
}
pub(crate) fn copy_packed(
    input: &mut dyn Read,
    size: u64,
    format: ObjectFormat,
    oid: &ObjectId,
    out: &mut dyn Write,
) -> Result<bool> {
    match PACKED.with(|slot| slot.get()) {
        Some(streamer) => streamer(input, size, format, oid, out),
        None => Ok(false),
    }
}
