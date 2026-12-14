// SPDX-License-Identifier: MIT
// Copyright (c) 2026 the Grit project contributors
//! Streaming loose Git blob reader adapted from GitButler grit-lib.
//! Original source and adaptations are recorded in docs/GRIT.md.
use anyhow::{Context, Result, ensure};
use flate2::{Decompress, FlushDecompress, Status};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::{
    fs::File,
    io::{self, Read, Write},
};

const LOOSE_INFLATE_INPUT_CHUNK: usize = 256 * 1024;
const LOOSE_INFLATE_OUTPUT_CHUNK: usize = 256 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObjectKind {
    Blob,
    Tree,
    Commit,
    Tag,
}

// Adapted from grit-lib's parse_object_header_prefix. Error plumbing and
// object kind names use the host's types. Accepted sizes are canonical u64.
fn parse_object_header_prefix(raw: &[u8]) -> Result<(ObjectKind, u64)> {
    let nul = raw
        .iter()
        .position(|&b| b == 0)
        .context("missing NUL in object header")?;
    let header = &raw[..nul];
    let sp = header
        .iter()
        .position(|&b| b == b' ')
        .context("missing space in object header")?;
    ensure!(sp <= 32, "Git object type exceeds the header format");
    let kind = match &header[..sp] {
        b"blob" => ObjectKind::Blob,
        b"tree" => ObjectKind::Tree,
        b"commit" => ObjectKind::Commit,
        b"tag" => ObjectKind::Tag,
        _ => anyhow::bail!("unknown Git object type"),
    };
    let digits = std::str::from_utf8(&header[sp + 1..]).context("non-UTF8 object size")?;
    let size: u64 = digits.parse().context("invalid Git object size")?;
    ensure!(digits == size.to_string(), "noncanonical Git object size");
    Ok((kind, size))
}

// Grit's read budget bounds Windows reads by the current file size. Unix
// retains retry-on-interruption reads with the same fixed input chunk.
struct LooseFileReadBudget {
    #[cfg(windows)]
    remaining: u64,
}
impl LooseFileReadBudget {
    fn new(file: &File) -> Result<Self> {
        #[cfg(windows)]
        {
            return Ok(Self {
                remaining: file.metadata()?.len(),
            });
        }
        #[cfg(not(windows))]
        {
            let _ = file;
            Ok(Self {})
        }
    }
    fn note_consumed(&mut self, n: usize) {
        #[cfg(windows)]
        {
            self.remaining = self.remaining.saturating_sub(n as u64);
        }
        #[cfg(not(windows))]
        {
            let _ = n;
        }
    }
    fn read(&mut self, file: &mut File, buf: &mut [u8]) -> Result<usize> {
        #[cfg(windows)]
        let len = buf
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        #[cfg(not(windows))]
        let len = buf.len();
        loop {
            match file.read(&mut buf[..len]) {
                Ok(n) => {
                    self.note_consumed(n);
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// Stream an already-resolved local blob without materializing its payload.
/// False means no applicable loose blob and no output was written. Corruption
/// or output failure is an error. Output is unverified until this returns true.
/// Use a temporary file or uncommitted CAS writer and discard it on error.
#[cfg(test)]
fn stream_loose(repo: &std::path::Path, oid: &str, out: impl Write) -> Result<bool> {
    use sley::{OpenOptions, Repository};
    for key in [
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_REFERENCE_BACKEND",
    ] {
        if std::env::var_os(key).is_some() {
            return Ok(false);
        }
    }
    let repo = Repository::open_with(
        repo,
        OpenOptions::new()
            .respect_environment(false)
            .replace_objects(false),
    )
    .context("opening the native Git repository")?;
    stream_repo(&repo, oid, out)
}

pub(super) fn stream_repo(repo: &sley::Repository, oid: &str, mut out: impl Write) -> Result<bool> {
    use sley::ObjectId;
    let format = repo.object_format();
    let oid = ObjectId::from_hex(format, oid).map_err(|e| anyhow::anyhow!("{e}"))?;
    let hex = oid.to_string();
    let path = repo
        .common_dir()
        .join("objects")
        .join(&hex[..2])
        .join(&hex[2..]);
    stream_path(&path, format, &oid, &mut out)
}

/// Read an exact loose source selected by the native object database.
pub(super) fn stream_path(
    path: &std::path::Path,
    format: sley::ObjectFormat,
    oid: &sley::ObjectId,
    mut out: impl Write,
) -> Result<bool> {
    use sley::ObjectFormat;
    let hex = oid.to_string();
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).context("opening loose Git object"),
    };
    ensure!(
        file.metadata()?.is_file(),
        "loose Git object must be a regular file"
    );
    let mut reader = LoosePayloadReader::open(file).context("decoding loose Git object")?;
    if reader.kind != ObjectKind::Blob {
        return Ok(false);
    }
    let nul = reader
        .header_buf
        .iter()
        .position(|&b| b == 0)
        .context("missing object header")?;
    let mut hash = match format {
        ObjectFormat::Sha1 => PayloadHash::Sha1(Sha1::new()),
        ObjectFormat::Sha256 => PayloadHash::Sha256(Sha256::new()),
    };
    hash.update(&reader.header_buf[..=nul]);
    let mut buf = vec![0u8; LOOSE_INFLATE_OUTPUT_CHUNK];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    ensure!(hash.hex() == hex, "loose Git object digest mismatch");
    // A second zlib member or bytes appended to the first member are invalid.
    ensure!(
        reader.pending_pos == reader.pending.len(),
        "trailing bytes after loose Git object"
    );
    let mut extra = [0u8; 1];
    ensure!(
        reader.read_budget.read(&mut reader.file, &mut extra)? == 0,
        "trailing bytes after loose Git object"
    );
    Ok(true)
}

/// Stream an undeltified packed blob selected through the pinned native ODB.
/// The input is bounded at the pack checksum. The decoder stops at this
/// entry's zlib trailer, leaving following entries outside the object digest.
pub(super) fn stream_packed(
    input: &mut dyn Read,
    size: u64,
    format: sley::ObjectFormat,
    oid: &sley::ObjectId,
    mut out: impl Write,
) -> Result<bool> {
    let mut hash = match format {
        sley::ObjectFormat::Sha1 => PayloadHash::Sha1(Sha1::new()),
        sley::ObjectFormat::Sha256 => PayloadHash::Sha256(Sha256::new()),
    };
    hash.update(format!("blob {size}\0").as_bytes());
    let mut decoder = Decompress::new(true);
    let mut compressed = vec![0u8; LOOSE_INFLATE_INPUT_CHUNK];
    let mut buf = vec![0u8; LOOSE_INFLATE_OUTPUT_CHUNK];
    let mut remaining = size;
    let (mut start, mut end) = (0, 0);
    let mut eof = false;
    loop {
        if start == end && !eof {
            end = input.read(&mut compressed)?;
            start = 0;
            eof = end == 0;
        }
        let before_in = decoder.total_in();
        let before_out = decoder.total_out();
        let status = decoder.decompress(
            &compressed[start..end],
            &mut buf,
            if eof {
                FlushDecompress::Finish
            } else {
                FlushDecompress::None
            },
        )?;
        let consumed = (decoder.total_in() - before_in) as usize;
        let n = (decoder.total_out() - before_out) as usize;
        start += consumed;
        ensure!(
            n as u64 <= remaining,
            "packed Git object exceeds declared size"
        );
        remaining -= n as u64;
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        if status == Status::StreamEnd {
            break;
        }
        ensure!(
            consumed != 0 || n != 0,
            "truncated packed Git object zlib stream"
        );
    }
    ensure!(remaining == 0, "truncated packed Git object");
    ensure!(
        hash.hex() == oid.to_string(),
        "packed Git object digest mismatch"
    );
    Ok(true)
}

fn hex_digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(2 * bytes.len());
    for byte in bytes {
        write!(&mut out, "{byte:02x}").expect("writing to a string");
    }
    out
}

enum PayloadHash {
    Sha1(Sha1),
    Sha256(Sha256),
}
impl PayloadHash {
    fn update(&mut self, b: &[u8]) {
        match self {
            Self::Sha1(h) => h.update(b),
            Self::Sha256(h) => h.update(b),
        }
    }
    fn hex(self) -> String {
        match self {
            Self::Sha1(h) => hex_digest(&h.finalize()),
            Self::Sha256(h) => hex_digest(&h.finalize()),
        }
    }
}

/// Incremental zlib reader yielding only the object payload (after the Git header).
struct LoosePayloadReader {
    file: File,
    read_budget: LooseFileReadBudget,
    dec: Decompress,
    /// Compressed input read from `file`; bytes before `pending_pos` are already consumed.
    pending: Vec<u8>,
    pending_pos: usize,
    /// All compressed input from the file has been read.
    input_exhausted: bool,
    /// Inflater reached `Status::StreamEnd` (payload + zlib trailer validated).
    zlib_complete: bool,
    preset_dictionary: bool,
    kind: ObjectKind,
    payload_size: u64,
    payload_remaining: u64,
    phase: LooseReadPhase,
    header_buf: Vec<u8>,
    /// Payload bytes already inflated while reading the header (after the NUL).
    extra_payload: Vec<u8>,
}

enum LooseReadPhase {
    Header,
    Payload,
}

impl LoosePayloadReader {
    fn open(mut file: File) -> Result<Self> {
        let read_budget = LooseFileReadBudget::new(&file)?;
        let mut hdr = [0u8; 2];
        file.read_exact(&mut hdr).map_err(anyhow::Error::from)?;
        let cmf_flg = u16::from(hdr[0]) << 8 | u16::from(hdr[1]);
        let looks_like_zlib_header = cmf_flg != 0 && cmf_flg % 31 == 0;
        let preset_dictionary = looks_like_zlib_header && (hdr[1] & 0x20) != 0;
        let mut read_budget = read_budget;
        read_budget.note_consumed(2);
        let mut reader = Self {
            file,
            read_budget,
            dec: Decompress::new(true),
            pending: hdr.to_vec(),
            pending_pos: 0,
            input_exhausted: false,
            zlib_complete: false,
            preset_dictionary,
            kind: ObjectKind::Blob,
            payload_size: 0,
            payload_remaining: 0,
            phase: LooseReadPhase::Header,
            header_buf: Vec::with_capacity(64),
            extra_payload: Vec::new(),
        };
        reader.parse_header()?;
        Ok(reader)
    }

    fn parse_header(&mut self) -> Result<()> {
        let mut header_buf = std::mem::take(&mut self.header_buf);
        loop {
            self.pump_zlib(&mut |bytes| {
                header_buf.extend_from_slice(bytes);
            })?;
            if header_buf.contains(&0) || header_buf.len() >= 128 {
                break;
            }
            if self.zlib_complete
                || (self.input_exhausted && self.pending_pos == self.pending.len())
            {
                break;
            }
        }
        let nul = header_buf
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| anyhow::anyhow!("missing NUL in object header"))?;
        let (kind, size) = parse_object_header_prefix(&header_buf[..=nul])?;
        self.extra_payload = header_buf[nul + 1..].to_vec();
        self.header_buf = header_buf;
        self.kind = kind;
        self.payload_size = size;
        self.payload_remaining = size;
        self.phase = LooseReadPhase::Payload;
        Ok(())
    }

    fn pump_zlib(&mut self, on_out: &mut dyn FnMut(&[u8])) -> Result<()> {
        let mut scratch = [0u8; LOOSE_INFLATE_OUTPUT_CHUNK];
        let produced = self.inflate_into(&mut scratch)?;
        if produced > 0 {
            on_out(&scratch[..produced]);
        }
        Ok(())
    }

    /// Inflate into `out`, reading more compressed input when the pending input is used up.
    ///
    /// Returns the bytes produced, which is zero once the zlib stream has ended.
    fn inflate_into(&mut self, out: &mut [u8]) -> Result<usize> {
        if self.zlib_complete {
            return Ok(0);
        }
        let cap = out.len().min(LOOSE_INFLATE_OUTPUT_CHUNK);
        let out = &mut out[..cap];
        if self.pending_pos == self.pending.len() && !self.input_exhausted {
            let mut buf = [0u8; LOOSE_INFLATE_INPUT_CHUNK];
            let n = self.read_budget.read(&mut self.file, &mut buf)?;
            self.pending.clear();
            self.pending.extend_from_slice(&buf[..n]);
            self.pending_pos = 0;
            self.input_exhausted = n == 0;
        }
        let flush = if self.input_exhausted && self.pending_pos == self.pending.len() {
            FlushDecompress::Finish
        } else {
            FlushDecompress::None
        };
        let before_in = self.dec.total_in();
        let before_out = self.dec.total_out();
        let status = match self
            .dec
            .decompress(&self.pending[self.pending_pos..], out, flush)
        {
            Ok(s) => s,
            Err(e) => {
                if self.preset_dictionary {
                    return Err(anyhow::anyhow!("zlib needs a dictionary"));
                }
                return Err(anyhow::anyhow!("zlib error: {e}"));
            }
        };
        // Both are bounded by the slices just passed to the inflater.
        self.pending_pos += (self.dec.total_in() - before_in) as usize;
        let produced = (self.dec.total_out() - before_out) as usize;
        if matches!(status, Status::StreamEnd) {
            self.zlib_complete = true;
        }
        Ok(produced)
    }

    /// After the declared payload is delivered, drain the zlib trailer and reject truncation.
    fn ensure_zlib_complete(&mut self) -> io::Result<()> {
        if !self.extra_payload.is_empty() {
            return Err(io::Error::other(
                "corrupt object: inflated bytes remain after declared payload size",
            ));
        }
        if self.zlib_complete {
            return Ok(());
        }
        loop {
            let mut excess = 0usize;
            self.pump_zlib(&mut |bytes| {
                excess += bytes.len();
            })
            .map_err(|e| io::Error::other(e.to_string()))?;
            if excess > 0 {
                return Err(io::Error::other(
                    "corrupt object: excess decompressed data after declared payload size",
                ));
            }
            if self.zlib_complete {
                return Ok(());
            }
            if self.input_exhausted && self.pending_pos == self.pending.len() {
                return Err(io::Error::other(
                    "corrupt object: zlib stream ended before trailer validation",
                ));
            }
        }
    }
}

impl Read for LoosePayloadReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !matches!(self.phase, LooseReadPhase::Payload) {
            return Ok(0);
        }
        if self.payload_remaining == 0 {
            self.ensure_zlib_complete()?;
            return Ok(0);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let mut delivered = 0usize;
        while delivered < buf.len() && self.payload_remaining > 0 {
            if !self.extra_payload.is_empty() {
                let take = self
                    .extra_payload
                    .len()
                    .min(buf.len() - delivered)
                    .min(self.payload_remaining as usize);
                buf[delivered..delivered + take].copy_from_slice(&self.extra_payload[..take]);
                self.extra_payload.drain(..take);
                delivered += take;
                self.payload_remaining -= take as u64;
                continue;
            }
            let want = usize::try_from(self.payload_remaining)
                .map_or(buf.len() - delivered, |r| r.min(buf.len() - delivered));
            let produced = self
                .inflate_into(&mut buf[delivered..delivered + want])
                .map_err(|e| io::Error::other(e.to_string()))?;
            if produced == 0 {
                if self.zlib_complete
                    || (self.input_exhausted && self.pending_pos == self.pending.len())
                {
                    return Err(io::Error::other(format!(
                        "corrupt object: zlib stream ended with {} payload bytes remaining",
                        self.payload_remaining
                    )));
                }
                continue;
            }
            delivered += produced;
            self.payload_remaining -= produced as u64;
        }
        if self.payload_remaining == 0 {
            self.ensure_zlib_complete()?;
        }
        Ok(delivered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};
    use sley::{ObjectFormat, Repository};

    fn fixture(format: ObjectFormat, raw: &[u8]) -> (tempfile::TempDir, String) {
        let root = tempfile::tempdir().unwrap();
        let repo = Repository::init_with_format(root.path(), format, false).unwrap();
        let oid = match format {
            ObjectFormat::Sha1 => hex_digest(&Sha1::digest(raw)),
            ObjectFormat::Sha256 => hex_digest(&Sha256::digest(raw)),
        };
        let path = repo
            .common_dir()
            .join("objects")
            .join(&oid[..2])
            .join(&oid[2..]);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(raw).unwrap();
        std::fs::write(path, encoder.finish().unwrap()).unwrap();
        (root, oid)
    }

    #[test]
    fn packed_stream_checks_size_digest_and_complete_zlib_member() {
        for format in [ObjectFormat::Sha1, ObjectFormat::Sha256] {
            let payload = vec![71; 1024 * 1024 + 13];
            let mut canonical = format!("blob {}\0", payload.len()).into_bytes();
            canonical.extend_from_slice(&payload);
            let hex = match format {
                ObjectFormat::Sha1 => hex_digest(&Sha1::digest(&canonical)),
                ObjectFormat::Sha256 => hex_digest(&Sha256::digest(&canonical)),
            };
            let oid = sley::ObjectId::from_hex(format, &hex).unwrap();
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(&payload).unwrap();
            let compressed = encoder.finish().unwrap();
            let mut adjacent = compressed.clone();
            adjacent.extend_from_slice(b"following pack entries are outside this member");
            let mut out = Vec::new();
            assert!(
                stream_packed(
                    &mut adjacent.as_slice(),
                    payload.len() as u64,
                    format,
                    &oid,
                    &mut out
                )
                .unwrap()
            );
            assert_eq!(out, payload);
            for missing in 1..=4 {
                let truncated = &compressed[..compressed.len() - missing];
                assert!(
                    stream_packed(
                        &mut &*truncated,
                        payload.len() as u64,
                        format,
                        &oid,
                        io::sink()
                    )
                    .is_err()
                );
            }
            for size in [payload.len() as u64 - 1, payload.len() as u64 + 1] {
                assert!(
                    stream_packed(&mut compressed.as_slice(), size, format, &oid, io::sink())
                        .is_err()
                );
            }
            let wrong = sley::ObjectId::from_hex(format, &"0".repeat(format.hex_len())).unwrap();
            assert!(
                stream_packed(
                    &mut compressed.as_slice(),
                    payload.len() as u64,
                    format,
                    &wrong,
                    io::sink()
                )
                .is_err()
            );
        }
    }

    #[test]
    fn streams_and_verifies_both_git_hash_formats() {
        for format in [ObjectFormat::Sha1, ObjectFormat::Sha256] {
            let data = vec![0x64; 2 * 1024 * 1024 + 17];
            let mut raw = format!("blob {}\0", data.len()).into_bytes();
            raw.extend_from_slice(&data);
            let (root, oid) = fixture(format, &raw);
            let mut output = Vec::new();
            assert!(stream_loose(root.path(), &oid, &mut output).unwrap());
            assert_eq!(data, output);
        }
    }

    #[test]
    fn refuses_size_mismatch_missing_nul_and_noncanonical_size() {
        for bytes in [b"blob 1\0abc".as_slice(), b"blob 3abc", b"blob 01\0a"] {
            let (root, oid) = fixture(ObjectFormat::Sha1, bytes);
            assert!(stream_loose(root.path(), &oid, io::sink()).is_err());
        }
    }

    #[test]
    fn refuses_wrong_git_hash_and_invalid_zlib_framing() {
        for mutation in 0..3 {
            let (root, oid) = fixture(ObjectFormat::Sha1, b"blob 3\0abc");
            let path = root
                .path()
                .join(".git/objects")
                .join(&oid[..2])
                .join(&oid[2..]);
            let requested = if mutation == 0 {
                let wrong = "0000000000000000000000000000000000000000";
                let dest = root.path().join(".git/objects/00").join(&wrong[2..]);
                std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
                std::fs::rename(path, dest).unwrap();
                wrong.to_owned()
            } else {
                let mut compressed = std::fs::read(&path).unwrap();
                if mutation == 1 {
                    compressed.truncate(compressed.len() - 3);
                } else {
                    compressed.extend_from_slice(b"extra");
                }
                std::fs::write(path, compressed).unwrap();
                oid
            };
            assert!(stream_loose(root.path(), &requested, io::sink()).is_err());
        }
    }

    #[test]
    fn absent_and_nonblob_leave_output_untouched() {
        let (root, oid) = fixture(ObjectFormat::Sha1, b"tree 0\0");
        let mut output = Vec::new();
        assert!(!stream_loose(root.path(), &oid, &mut output).unwrap());
        assert!(
            !stream_loose(
                root.path(),
                "0000000000000000000000000000000000000000",
                &mut output
            )
            .unwrap()
        );
        assert!(output.is_empty());
    }
}
