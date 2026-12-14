// SPDX-License-Identifier: MIT OR Apache-2.0
//! Produce Git and Lore identities from the same immutable source bytes.
//! The sink must be unpublished until the complete Git digest checks out.
use super::{GitObjectType, MAX_BLOB_BYTES, Snapshot, SnapshotEntry, read_verified};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::io::{self, Write};

struct Content<W> {
    out: W,
    identity: crate::lore::Identity,
}
impl<W: Write> Write for Content<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.out.write_all(data)?;
        self.identity.update(data).map_err(io::Error::other)?;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
impl Snapshot {
    /// Select a committed file by raw path. Never follow symlinks or gitlinks.
    /// Bytes in the sink are provisional until this method returns success.
    pub fn export_file(&self, path: &[u8], out: impl Write) -> Result<Value> {
        self.export_entry(&self.stat(path)?, out)
    }
    fn export_entry(&self, entry: &SnapshotEntry, out: impl Write) -> Result<Value> {
        ensure!(
            matches!(entry.mode, 0o100644 | 0o100755 | 0o120000),
            "expected a file or symlink"
        );
        let oid = entry.oid.to_string();
        let mut content = Content {
            out,
            identity: crate::lore::Identity::new(),
        };
        let engine = if crate::grit::stream_repo(self.source_repository(), &oid, &mut content)? {
            "grit-loose"
        } else if self.source_repository().object_database().copy_primary_packed_blob(
            &entry.oid,
            &mut content,
            |input, size, sink| {
                crate::frontend::copy_packed_blob(
                    input,
                    size,
                    self.source_repository().object_format(),
                    &entry.oid,
                    sink,
                )
            },
        )? {
            "grit-packed"
        } else {
            let blob = read_verified(
                self.source_repository(),
                entry.oid,
                &[GitObjectType::Blob],
                MAX_BLOB_BYTES,
            )?;
            content.write_all(&blob.encoded().body)?;
            "sley"
        };
        content.flush()?;
        let id = content.identity.finish()?;
        Ok(
            json!({"schema":"rit-source/v1","commit":self.commit_id().to_string(),"tree":self.tree_id().to_string(),
            "blob":oid,"mode":format!("{:o}",entry.mode),"bytes":id.length,"reader":engine,
            "blake3":id.raw,"lore":{"root":id.root,"fragment_bytes":id.fragment_size,
                "fragmented":id.fragmented,"profile":"fixed-le-v1"}}),
        )
    }

    /// Visit one pinned tree in Git order. Emits opaque submodule identity
    /// without following it. Symlinks contribute their target bytes only.
    /// Neither sink is publishable until the complete call succeeds.
    pub fn export_tree(
        &self,
        mut out: impl Write,
        mut record: impl FnMut(&[u8], Value) -> Result<()>,
    ) -> Result<u64> {
        let mut directories = vec![(Vec::new(), self.list(b"")?.into_iter())];
        let mut total = 0u64;
        while let Some((dir, entries)) = directories.last_mut() {
            let Some(entry) = entries.next() else {
                directories.pop();
                continue;
            };
            let mut path = dir.clone();
            if !path.is_empty() {
                path.push(b'/')
            }
            path.extend_from_slice(&entry.name);
            ensure!(
                path.len() <= super::MAX_PATH_BYTES,
                "tree path exceeds Git snapshot reader limit"
            );
            if entry.mode == 0o040000 {
                ensure!(
                    directories.len() < super::MAX_PATH_DEPTH,
                    "tree depth exceeds Git snapshot reader limit"
                );
                let entries = self.list(&path)?;
                directories.push((path, entries.into_iter()));
                continue;
            }
            let mut info = if entry.mode == 0o160000 {
                json!({"mode":"160000","gitlink":entry.oid.to_string(),"bytes":0})
            } else {
                self.export_entry(&entry, &mut out)?
            };
            info["offset"] = json!(total);
            total = total
                .checked_add(info["bytes"].as_u64().unwrap())
                .ok_or_else(|| anyhow::anyhow!("snapshot too large"))?;
            record(&path, info)?;
        }
        out.flush()?;
        Ok(total)
    }
}
