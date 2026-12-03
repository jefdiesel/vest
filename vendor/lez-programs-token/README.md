# The LEZ 0.4 fungible token program (vendored)

`core/` (`token_core`) and `program/` (`token_program`) are `programs/token/core/src` and
`programs/token/src` of [logos-blockchain/lez-programs](https://github.com/logos-blockchain/lez-programs)
at commit `472ea4125ba0950c42c6db399942b960e977e3fd` (branch `refactor/lez-v0.4.x`, PR #494 "LEZ v0.4.x
upgrade branch", 2026-12-01), MIT licence (`LICENSE`).

Why vendored: no lez-programs commit builds against LEZ v0.4.1 yet (that branch pins
v0.4.0-rc6), and Cargo cannot patch one tag of a git repository with another tag of the same
repository, so pinning it as a git dependency would put two `lee_core` copies in the build.
The `.rs` files are byte-for-byte the upstream ones; only the manifests differ (LEZ `v0.4.1`,
no `[lints] workspace`, the SPEL `idl` feature left off). The `Message` enum and token state
encoding are the same as at the rc3 pin Vest used before (`cad71fc`).

Vest's program only builds token messages (`InitializeHolding`, `Transfer`) and reads holdings;
`methods/token_guest` builds this program into a guest for tests and for a token deployment on a
chain that has none. Swap back to a git pin once lez-programs tags a v0.4.1 build.
