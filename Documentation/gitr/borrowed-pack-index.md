# Borrowed pack-index lookup design reference

Reviewed upstream: `gix-pack` 0.78.0, gitoxide commit
`541b4db0a59644b617a8b706b83af23e0b17f7f3`, identified by the published
crate's `.cargo_vcs_info.json` (`path_in_vcs`: `gix-pack`).

Source: [gix-pack/src/index/access.rs](https://github.com/GitoxideLabs/gitoxide/blob/541b4db0a59644b617a8b706b83af23e0b17f7f3/gix-pack/src/index/access.rs),
particularly `File::lookup`, `oid_at_index`, and `pack_offset_at_index`.
Upstream identity: GitoxideLabs/gitoxide, copyright Sebastian Thiel and
contributors, licensed `MIT OR Apache-2.0` (see that revision's
`gix-pack/LICENSE-MIT` and `gix-pack/LICENSE-APACHE`).

This is an independently implemented application of the borrowed-access design;
no upstream code was copied or adapted. Existing Sley binary-search and table
lookup bodies were moved into `src/index.rs::PackIndexAccess`. Both borrowed
and owned index types now borrow their fanout and layout metadata during a
lookup; owned lookups no longer construct a temporary public view containing a
copy of all 256 fanout entries and both checksums. The public `as_view` method
and all parsing, validation, duplicate-ID selection, and offset rules remain.
No dependency, cache, allocation, or unsafe code was added to the lookup path.


## Compressed bitmap positions

The next pass reviewed Git v2.55.0's
[compressed EWAH iterator](https://github.com/git/git/blob/v2.55.0/ewah/ewah_bitmap.c)
and [bitmap consumers](https://github.com/git/git/blob/v2.55.0/ewah/bitmap.c).
The Rust implementation is independently authored. No C source was copied.

Position enumeration now reads the compressed block stream directly. A zero
run advances the logical offset without a temporary vector of zero words.
Literal words borrow the original table. One-runs append their clipped
position range. Both position and dense-word decoding cap each block at the
logical length, while still checking literal bounds in every trailing block.
Missing encoded tails retain their previous implicit zero meaning. Output
positions remain sorted, distinct and below bit_size.

The production methods before and after the change agreed on 30,000 generated
valid and malformed block layouts. Four installed regression tests cover mixed
blocks, partial final words, maximum encoded run lengths, u32::MAX logical
bits with no set positions, trailing malformed literals and missing zero tails.
An isolated Rust 1.101.0 optimized benchmark extracted the actual methods from
each revision, compared equal output, alternated order across seven samples
and excluded fixture generation. Each sample repeated the sparse cases 50
times and the dense case 100 times. It measured wall time on a shared Linux
host, so the range includes scheduling noise.

| to_positions fixture | Previous median | Current median | Previous temporary decoded words |
| --- | ---: | ---: | ---: |
| 64 million bits, two set positions | 8.740 ms | 36 ns | 8,000,000 bytes |
| 64 million zero bits | 6.512 ms | 22 ns | 8,000,000 bytes |
| 32,768 consecutive set bits | 84.838 microseconds | 2.654 microseconds | 4,096 bytes |

The output vector still owns each returned position. A dense result therefore
requires memory proportional to its set-bit count. These figures measure
this bitmap operation and do not establish a full Git fetch speedup.

## Transfer-only pack writing

A Git fetch needs the wire pack and its trailer. The recipient builds its
index. The ordinary indexed writer remains available for local persistence.
`PackFile::write_wire_pack` emits undeltified entries in selected order with
one resettable compressor, coalescing short outputs and draining a 65,515-byte
buffer for large entries. Each full buffer fits one Git sideband data frame.
It enforces distinct IDs, the declared count and
a per-object size bound. Its source callback must authenticate the requested
object. One source object can be live at a time inside the writer. The set of
seen IDs still scales with the object count. On error the recipient must
discard the partial output.

The implementation follows the [Git pack format](https://git-scm.com/docs/gitformat-pack)
and [zlib finish and reset contract](https://zlib.net/manual.html) through the
existing Rust flate2 API. It adds no new dependency or imported C source.
The tests compare the complete bytes, length and trailer with the indexed
writer for both hash formats. They also check short writes, the size of
slices passed to the sink, source release before the next read, count
mismatches, format errors, duplicate IDs, oversized bodies and I/O failure.
