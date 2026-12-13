# Lore content identity

Rit includes the actual fixed-size fragment identity rules from
[EpicGames/lore](https://github.com/EpicGames/lore) at
[`111b1471ac510685233d09540eb11bbe80f8dd0b`](https://github.com/EpicGames/lore/tree/111b1471ac510685233d09540eb11bbe80f8dd0b).
The adaptation is in `src/lore.rs`. Upstream MIT attribution is retained in
[the license](../licenses/LORE-MIT.txt). BLAKE3 is used for both fragment and file digests.

`Identity::new()` creates an incremental accumulator. Pass each plaintext
buffer to `update(&bytes)?` while it is already being read or copied.
`finish()?` returns `FileIdentity` with `root`, `raw`, `length`,
`fragmented` and `fragment_size`. `file_id(reader)?` is a convenience wrapper
returning the same `root`. Input buffer boundaries do not affect the answer.

The `raw` field is lowercase hexadecimal BLAKE3 over the entire file. The
`root` field follows the pinned Lore fixed-256-KiB profile. A zero-byte file
uses Lore's all-zero root sentinel. A nonempty file up to and including
256 KiB has its raw digest as its root. A larger file has fixed leaves of
256 KiB followed by any final short leaf. Each leaf is addressed by the
BLAKE3 digest of its uncompressed bytes. A fragment list contains each
32-byte leaf digest followed by its eight-byte original file offset. The
root is the BLAKE3 digest of that serialized list, recursively fragmented
when the list is larger than 256 KiB.

`FragmentReference::to_bytes()` specifies the exact 40-byte little-endian
reference encoding used by the pinned Lore source on the supported
little-endian profile. Context IDs and fragment flags are outside this
hashed reference. Inner lists retain original file offsets. A full list
fragment can contain 6,553 references. If cutting that many would leave
one final reference, Lore shortens the predecessor to 6,552 and leaves two
for the final fragment. The incremental implementation retains two
references of lookahead so it makes exactly that decision. At most 6,555
references are pending per level. No leaf data buffer or complete reference
list is retained by the accumulator. A read helper additionally uses a
64-KiB stack buffer.

The upstream sources defining these bytes are
[`hash_slice`](https://github.com/EpicGames/lore/blob/111b1471ac510685233d09540eb11bbe80f8dd0b/lore-storage/src/hash.rs),
[`FragmentReference` and the size threshold](https://github.com/EpicGames/lore/blob/111b1471ac510685233d09540eb11bbe80f8dd0b/lore-base/src/types/mod.rs),
[`write_from_file`, including the empty-file sentinel](https://github.com/EpicGames/lore/blob/111b1471ac510685233d09540eb11bbe80f8dd0b/lore-storage/src/write.rs),
[`FileChunker::fixed_size`](https://github.com/EpicGames/lore/blob/111b1471ac510685233d09540eb11bbe80f8dd0b/lore-storage/src/chunker.rs),
and [`list_chunk_size` and `write_fragmentlist_impl`](https://github.com/EpicGames/lore/blob/111b1471ac510685233d09540eb11bbe80f8dd0b/lore-storage/src/fragment_engine.rs).
The upstream [fragment engine tests](https://github.com/EpicGames/lore/blob/111b1471ac510685233d09540eb11bbe80f8dd0b/lore-storage/tests/unit/fragment_engine.rs)
include both the fixed-size grid and the final singleton adjustment.

This selects the fixed-size strategy. Lore also supports FastCDC, which can
produce a different root for the same large file. The pinned implementation
clamps fixed-size requests to 256 KiB, so a nominal 4-MiB request also uses
256-KiB leaves. Changing the strategy or fragment size changes content
identity and must be recorded with any persisted root. Lore's source uses
a native C structure for references. This module explicitly uses its
little-endian representation. Matching a big-endian Lore build is outside
the profile.

The root is a content address. It does not include Git's object header and
is not a Git object ID. Lore's 16-byte context, repository revisions,
mutable keys, compression, fragment metadata, permissions, wire protocol
and server state are separate. A reader needs those associated records to
materialize a Lore file from the root. Computing this hash does not store
or publish any fragments. An encrypted pool object's transport hash also
differs from its plaintext Lore identity. Keep the plaintext identity in
owner-controlled metadata when exposing it could reveal content equality.

The module supplies meaningful checks for BLAKE3's empty and `abc` vectors,
exact reference bytes, input-buffer invariance, and the pinned upstream
recursive grouping rules. The accumulator is compared against a separate
whole-list implementation adapted from the upstream algorithm. This
establishes algorithm-level coverage in the tests. A full running Lore
server exchange and every file-storage mode require separate validation.
