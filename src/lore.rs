// SPDX-FileCopyrightText: 2026 Epic Games, Inc.
// SPDX-License-Identifier: MIT
// Adapted from EpicGames/lore 111b1471ac510685233d09540eb11bbe80f8dd0b,
// lore-storage/src/{hash,fragment_engine,chunker,write}.rs and
// lore-base/src/types/mod.rs. See licenses/LORE-MIT.txt and docs/LORE.md.
//! Incremental Lore fixed-fragment content identity, using little-endian references.

use anyhow::{Context, Result, ensure};
use std::io::{ErrorKind, Read};

/// Maximum uncompressed leaf payload in the pinned Lore format.
pub const FRAGMENT_SIZE: usize = 256 * 1024;
/// A reference contains its 32-byte hash followed by an eight-byte offset.
pub const REFERENCE_SIZE: usize = 40;
const FANOUT: usize = FRAGMENT_SIZE / REFERENCE_SIZE;

/// Identity of the bytes consumed, before protection or compression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileIdentity {
    /// Lore's fixed-256-KiB fragment-tree root, lowercase hexadecimal.
    pub root: String,
    /// BLAKE3 over all input bytes in order, lowercase hexadecimal.
    pub raw: String,
    /// Number of input bytes consumed.
    pub length: u64,
    /// Whether the root identifies a list of fragment references.
    pub fragmented: bool,
    /// Fixed leaf size selected for this identity.
    pub fragment_size: usize,
}

/// One Lore reference at an absolute byte offset in the original content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FragmentReference {
    pub hash: [u8; 32],
    pub offset_content: u64,
}

impl FragmentReference {
    /// Encode the pinned Lore C layout for its little-endian supported profile.
    pub fn to_bytes(self) -> [u8; REFERENCE_SIZE] {
        let mut bytes = [0; REFERENCE_SIZE];
        bytes[..32].copy_from_slice(&self.hash);
        bytes[32..].copy_from_slice(&self.offset_content.to_le_bytes());
        bytes
    }
}

/// BLAKE3 of an uncompressed fragment, matching Lore's `hash_slice`.
pub fn hash_slice(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

fn hash_references(references: &[FragmentReference]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    for reference in references {
        hasher.update(&reference.to_bytes());
    }
    *hasher.finalize().as_bytes()
}

#[derive(Default)]
struct Level {
    pending: Vec<FragmentReference>,
    emitted: bool,
}

#[derive(Default)]
struct Tree {
    levels: Vec<Level>,
}

impl Tree {
    fn push(&mut self, level: usize, reference: FragmentReference) {
        if self.levels.len() <= level {
            self.levels.push(Level::default());
        }
        self.levels[level].pending.push(reference);
        // Lore gives a one-reference tail two entries by shortening its
        // predecessor. Two entries of lookahead determine an irrevocable cut.
        if self.levels[level].pending.len() == FANOUT + 2 {
            self.seal(level, FANOUT);
        }
    }

    fn seal(&mut self, level: usize, count: usize) {
        let pending = &mut self.levels[level].pending;
        let parent = FragmentReference {
            hash: hash_references(&pending[..count]),
            offset_content: pending[0].offset_content,
        };
        pending.drain(..count);
        self.levels[level].emitted = true;
        self.push(level + 1, parent);
    }

    fn finish(mut self) -> [u8; 32] {
        let mut level = 0;
        loop {
            let remaining = self.levels[level].pending.len();
            if !self.levels[level].emitted && remaining <= FANOUT {
                return hash_references(&self.levels[level].pending);
            }
            if remaining == FANOUT + 1 {
                self.seal(level, FANOUT - 1);
            }
            let remaining = self.levels[level].pending.len();
            if remaining != 0 {
                self.seal(level, remaining);
            }
            level += 1;
        }
    }
}

/// Accumulate the raw digest and Lore root in the same pass over source bytes.
///
/// The current leaf uses a BLAKE3 state. Each tree level retains at most 6,555
/// references, including lookahead for Lore's final-list split rule.
pub struct Identity {
    raw: blake3::Hasher,
    leaf: blake3::Hasher,
    leaf_len: usize,
    length: u64,
    tree: Tree,
}

impl Default for Identity {
    fn default() -> Self {
        Self::new()
    }
}

impl Identity {
    /// Start the pinned fixed-size Lore identity profile.
    pub fn new() -> Self {
        Self {
            raw: blake3::Hasher::new(),
            leaf: blake3::Hasher::new(),
            leaf_len: 0,
            length: 0,
            tree: Tree::default(),
        }
    }

    /// Incorporate bytes in source order. Read or write chunk sizes are immaterial.
    pub fn update(&mut self, mut bytes: &[u8]) -> Result<()> {
        let amount = u64::try_from(bytes.len()).context("input length exceeds u64")?;
        let end = self
            .length
            .checked_add(amount)
            .context("file identity length exceeds u64")?;
        self.raw.update(bytes);
        while !bytes.is_empty() {
            let take = (FRAGMENT_SIZE - self.leaf_len).min(bytes.len());
            self.leaf.update(&bytes[..take]);
            self.leaf_len += take;
            self.length += take as u64;
            bytes = &bytes[take..];
            if self.leaf_len == FRAGMENT_SIZE {
                self.tree.push(
                    0,
                    FragmentReference {
                        hash: *self.leaf.finalize().as_bytes(),
                        offset_content: self.length - FRAGMENT_SIZE as u64,
                    },
                );
                self.leaf.reset();
                self.leaf_len = 0;
            }
        }
        ensure!(self.length == end, "file identity accounting mismatch");
        Ok(())
    }

    /// Finish without retaining leaf bytes or storing any fragments.
    pub fn finish(mut self) -> Result<FileIdentity> {
        let raw = self.raw.finalize();
        let fragmented = self.length > FRAGMENT_SIZE as u64;
        let root = if self.length == 0 {
            // Lore represents a zero-length file with its zero-hash sentinel.
            [0; 32]
        } else if !fragmented {
            *raw.as_bytes()
        } else {
            if self.leaf_len != 0 {
                self.tree.push(
                    0,
                    FragmentReference {
                        hash: *self.leaf.finalize().as_bytes(),
                        offset_content: self.length - self.leaf_len as u64,
                    },
                );
            }
            self.tree.finish()
        };
        Ok(FileIdentity {
            root: blake3::Hash::from(root).to_hex().to_string(),
            raw: raw.to_hex().to_string(),
            length: self.length,
            fragmented,
            fragment_size: FRAGMENT_SIZE,
        })
    }
}

/// Read to EOF and return the Lore fixed-fragment root.
pub fn file_id(mut reader: impl Read) -> Result<String> {
    let mut identity = Identity::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(identity.finish()?.root),
            Ok(n) => identity.update(&buffer[..n])?,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error).context("reading Lore identity source"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Adapted from Lore's list_chunk_size and write_fragmentlist_impl. Keeping
    // the complete level here checks the separate incremental grouping path.
    fn whole_list_root(mut references: Vec<FragmentReference>) -> [u8; 32] {
        while references.len() > FANOUT {
            let mut parents = Vec::new();
            let mut at = 0;
            while at < references.len() {
                let remaining = references.len() - at;
                let count = if remaining == FANOUT + 1 {
                    FANOUT - 1
                } else {
                    remaining.min(FANOUT)
                };
                let slice = &references[at..at + count];
                parents.push(FragmentReference {
                    hash: hash_references(slice),
                    offset_content: slice[0].offset_content,
                });
                at += count;
            }
            references = parents;
        }
        hash_references(&references)
    }

    #[test]
    fn standard_blake3_vectors_and_lore_empty_file() {
        assert_eq!(
            blake3::Hash::from(hash_slice(b"")).to_hex().as_str(),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(file_id(&b""[..]).unwrap(), "0".repeat(64));
        assert_eq!(
            file_id(&b"abc"[..]).unwrap(),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
    }

    #[test]
    fn serialized_reference_matches_lore_layout() {
        let reference = FragmentReference {
            hash: [7; 32],
            offset_content: 0x0102030405060708,
        };
        let encoded = reference.to_bytes();
        assert_eq!(&encoded[..32], &[7; 32]);
        assert_eq!(&encoded[32..], &[8, 7, 6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn incremental_and_whole_file_roots_match() {
        for size in [
            1,
            FRAGMENT_SIZE - 1,
            FRAGMENT_SIZE,
            FRAGMENT_SIZE + 1,
            3 * FRAGMENT_SIZE + 17,
        ] {
            let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let expected = if size <= FRAGMENT_SIZE {
                hash_slice(&data)
            } else {
                whole_list_root(
                    data.chunks(FRAGMENT_SIZE)
                        .enumerate()
                        .map(|(i, chunk)| FragmentReference {
                            hash: hash_slice(chunk),
                            offset_content: (i * FRAGMENT_SIZE) as u64,
                        })
                        .collect(),
                )
            };
            for step in [1, 17, 64 * 1024, FRAGMENT_SIZE + 1] {
                let mut id = Identity::new();
                for chunk in data.chunks(step) {
                    id.update(chunk).unwrap();
                }
                let result = id.finish().unwrap();
                assert_eq!(
                    result.root,
                    blake3::Hash::from(expected).to_hex().to_string()
                );
                assert_eq!(result.raw, blake3::hash(&data).to_hex().to_string());
                assert_eq!(result.length, size as u64);
            }
        }
    }

    #[test]
    fn upstream_singleton_tail_vectors_and_recursive_lists() {
        // Lore tests full+1 with [full-1,2], and full+2 with [full,2].
        for count in [
            2,
            FANOUT,
            FANOUT + 1,
            FANOUT + 2,
            2 * FANOUT,
            2 * FANOUT + 1,
            3 * FANOUT + 1,
        ] {
            let references: Vec<_> = (0..count)
                .map(|i| FragmentReference {
                    hash: hash_slice(&(i as u64).to_le_bytes()),
                    offset_content: (i as u64) * 65536,
                })
                .collect();
            let expected = whole_list_root(references.clone());
            let mut tree = Tree::default();
            for reference in references {
                tree.push(0, reference);
            }
            assert_eq!(tree.finish(), expected, "reference count {count}");
        }
    }
}
