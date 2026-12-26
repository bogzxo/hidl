# Third-party software

HIDL is under the MIT licence, see [LICENSE](LICENSE). This repository holds no code, fonts, images or sounds of others.

The programs are built with crates from [crates.io](https://crates.io). They aren't part of this repository and keep their own licences: MIT, Apache-2.0 (also with the LLVM exception), BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0, Unlicense, MIT-0, CC0-1.0, Unicode-3.0 and CDLA-Permissive-2.0. Where a crate offers several licences, one of these is taken. None of them is linked under the GPL or the AGPL.

The crates with their versions are in the `Cargo.lock` files. This lists each one with its licence:

```
cd rust
cargo tree --workspace --all-features --target all --prefix none --format "{p} {l}"
```

Whoever passes on a program built from this repository also passes on parts of these crates, and has to add their notices where the licence asks for it.
