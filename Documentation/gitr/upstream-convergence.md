# Native Git convergence

One complete native Git replacement, not multiple runtime engines. Preserve Sley coherent implementation, exact Git object/ref/index/wire/CLI semantics, existing Omdb catalog and Rbit. Import compatible upstream modules with tests only after source/license and differential qualification. Keep external donor trees outside tracked product; no C Git fallback. Existing Grit source remains excluded from executable under current license contract. Pando/Rubicon architectural references only, no proprietary source.

Pinned donor intake (external checkouts):
- Gitoxide 928f97ae7d8c5b2741b343a81f822f5ee63b7aa8: pack/object/index, parallel resolution, bounded streaming.
- Sapling 9a6e12f152d6debc0b91c953c54fbdee21ed183c: lazy working copy, EdenFS, Mononoke, incremental change tracking; license review before any copying.
- Jujutsu 323ef1c45aaffbf1fbe92bc08af53f4c150df45d: operation history, concurrent workspaces and conflict semantics; preserve Git interoperability.
- Pijul e79e6863ee1f163402e1fd8f5cc1d4254aad41a5: patch graph research; verify canonical upstream and license before use.
- Git b8df996a24bc06948c56486b388fbc1434fcb18b: external oracle, never import C implementation.
- libgit2 7d179f79d6aeb2bbde6177151aec5dbf4636a130: external oracle and interoperability reference.
- Dolt 2ed0f350835d77d1091a6da1a8e03649576549d4: immutable structured versioning research, not a Git replacement.
- Existing vendor/grit: retained historical source and notices; audit current Grit separately.

Hardware-to-user typed safety: private constructors for verified object identities, bounded pack offsets and lengths, repository-scoped read handles, exclusive ref mutation capabilities, expected-old CAS, generation fencing, typed workspace ownership, verified closure before publication, durable receipts. Native descriptor-relative I/O and no mandatory DB/network for local Git. Remote authority runtime checked; no static lifetime claim across crashes. Formal proofs for pack bounds, object graph invariants, ref transition and stale writer rejection; model distributed publication and recovery separately. Forge consumes typed artifacts and proof evidence, BlueFe qualified toolchains. Preserve Git SHA1/SHA256 identity; stronger internal digests cannot change wire identities. Scoped dedupe and privacy.

First qualify pack resolution and index seams against optimized Git and Sley on identical packs, then lazy workspaces and immutable pack reuse, independent ref updates with atomic multi-ref semantics, then Forge shared cache. Measure cold/warm and concurrent workloads, memory, CPU, bytes, p95/p99, exact refs/objects and malformed input. Every import requires exact original blobs, notices, lockfile, local patches and tests. No claims of parity or speed until measured. No wholesale dependency or public import of private source.
