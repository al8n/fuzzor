<div align="center">
<h1>fuzzor</h1>
</div>
<div align="center">

Property-test derive macros, code generators, and runtime support for Rust.

[<img alt="github" src="https://img.shields.io/badge/github-al8n/fuzzor-8da0cb?style=for-the-badge&logo=Github" height="22">][Github-url]
[<img alt="Build" src="https://img.shields.io/github/actions/workflow/status/al8n/fuzzor/ci.yml?logo=Github-Actions&style=for-the-badge" height="22">][CI-url]
<img alt="license" src="https://img.shields.io/badge/License-Apache%202.0/MIT-blue.svg?style=for-the-badge&fontColor=white" height="22">

</div>

## Workspace Crates

| Crate | Kind | Role |
|---|---|---|
| [`fuzzor`](fuzzor) | library (`no_std`-capable) | Re-exports optional property-testing backends (`quickcheck` behind the `quickcheck` feature, off by default), the derive and attribute macros, and runtime support. |
| [`fuzzor-derive`](fuzzor-derive) | proc-macro | Macro entry points: `#[derive(QuickcheckArbitrary)]` with `#[quickcheck(...)]` attributes, also for types that hold themselves, and the `#[quickcheck]` function attribute macro (`#[strategy(...)]`, `quickcheck_assert!` helpers). |
| [`fuzzor-codegen`](fuzzor-codegen) | library | Model and code emitters with no `proc_macro` dependency, usable from procedural macros or build scripts. |
| [`fuzzor-tests`](fuzzor-tests) | tests, not published | Runs what `fuzzor-codegen` writes for models that a build script fills. |
| [`quickcheck-richderive`](quickcheck-richderive) | library (`no_std`-capable) | Compatibility crate re-exporting `Arbitrary` and `quickcheck` macros from `fuzzor`; callers bring their own `quickcheck` dependency. |

See [`quickcheck-richderive/README.md`](quickcheck-richderive/README.md) for full attribute documentation and examples.

## Feature Flags

`fuzzor`, `fuzzor-derive`, and `quickcheck-richderive` provide independent `std` (default) and `alloc` features:

- `std` and `alloc` do not imply one another; either, both, or neither may be enabled.
- Optional backend dependencies on `fuzzor` (such as `quickcheck`) are off by default and enable only that dependency.

## License

`fuzzor` is dual-licensed under the MIT license and the Apache License (Version 2.0).

See [LICENSE-APACHE](LICENSE-APACHE) and [LICENSE-MIT](LICENSE-MIT) for details.

Copyright (c) 2026 Al Liu.

[Github-url]: https://github.com/al8n/fuzzor
[CI-url]: https://github.com/al8n/fuzzor/actions/workflows/ci.yml
