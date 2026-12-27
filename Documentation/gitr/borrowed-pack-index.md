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
