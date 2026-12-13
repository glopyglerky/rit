# Grit loose-object streaming

Rit reuses the MIT GitButler Grit project's incremental loose-object
reader for copying an already-resolved Git blob into an unpublished output.
The code is adapted from [grit-lib's loose store](https://github.com/gitbutlerapp/grit/blob/97779e99398e898cd798826a484b525d7b4e7530/grit-lib/src/odb/store/loose.rs)
and [zlib read budget](https://github.com/gitbutlerapp/grit/blob/97779e99398e898cd798826a484b525d7b4e7530/grit-lib/src/zlib_inflate.rs)
at revision `97779e99398e898cd798826a484b525d7b4e7530`.
The upstream [MIT license](../licenses/grit-lib-MIT.txt) is retained.
This library supplies a streaming path within Rit. Rit's Git command
frontend continues to use Sley.

## Calling the reader

Use `rit --rit-snapshot cas --repo REPO --revision HEAD --path FILE` to compute the
Git, BLAKE3 and Lore identities of committed content. From Rust, call
`Snapshot::export_file(path, sink)` or `Snapshot::export_tree(sink, callback)`.
Only publish the sink after the complete call succeeds. Verification can fail
after the sink has received bytes.

Rit uses one resolved repository to look for loose blobs, including common
object directories in linked worktrees. The internal Grit reader returns
`false` before output for a missing loose file or a different object kind.
Rit uses its verified Sley reader for packed and delta blobs, subject to the
existing 64 MiB decoded snapshot limit. The snapshot reader rejects ambient
object-directory overrides, disables replacements, leaves symlink payloads
intact and never fetches missing data. An error during streaming aborts the
export with no second attempt through a different reader.

## Data and memory behavior

Grit's reader inflates the zlib input incrementally. The payload uses fixed
256 KiB input and output chunks. The adapter hashes the exact header and all
decoded bytes with the repository's SHA-1 or SHA-256 object format. It checks
the header's declared size, canonical decimal size encoding, zlib completion,
trailing compressed bytes and the expected Git object ID. No buffer grows to
the complete blob size. Source corruption causes failure before publication.

The adaptation retains Grit's `LoosePayloadReader` structure, inflation loop,
header/payload phases and fixed chunks. Error propagation uses `anyhow` and the
host's native repository handle. The local object-kind adapter and Git hash
wrapper avoid importing the full Grit dependency graph. On Windows, the file
read budget limits requests to the initial file length.

Two validation changes strengthen the imported reader. A completed zlib stream
without a header terminator now stops header decoding instead of continuing
without progress. Inflated bytes beyond the declared payload are checked even
when the decoder has already reached its end. The adapter also checks for
compressed bytes after that stream and verifies the expected Git digest.

This path helps large loose blobs. It does not establish a speed increase for
short Git commands, packed-object traversal or delta reconstruction. A complete
transfer still includes encryption, hashing, local storage and network costs.
Concurrent object removal can fail a read. Neither a Git snapshot ID nor this
reader pins the source against Git garbage collection.

## Original source identity

| Source at the pinned revision | SHA-256 |
|---|---|
| `grit-lib/src/odb/store/loose.rs` | `f6991345b6fcd002020fcc6d38bab9d60d546769bae2779ef0b6c463b9f1aeef` |
| `grit-lib/src/zlib_inflate.rs` | `b8518d6d69b127a3e0b46177608c057b9a2da97549703b8cf56d6cb557cc70dc` |
| `grit-lib/src/odb/mod.rs` | `d094d6865da28f141e0b725c215fec6e1030dc5fecd80c3d8a16b4330e42e80d` |
| `grit-lib/Cargo.toml` | `605c56eeb131e4c96717da20a7798d26997b6d8c648aed96c6e02448d10482bd` |
| `LICENSE` | `e3a14b0428af6d0b37c3464bb050e84ed587bbeb56443bd214f8bc6afd97a616` |

The adapted subset is `parse_object_header_prefix`, `LoosePayloadReader`,
`LooseReadPhase`, the reader's `Read` implementation, and the fixed read budget.
The source links above identify the complete upstream files.
