#![cfg(all(feature = "std", feature = "quickcheck"))]

//! What does not compile. Where the compiler itself speaks, the text is that of the toolchain
//! which CI pins. Written anew with `TRYBUILD=overwrite cargo test -p fuzzor --all-features --test ui`.

#[test]
fn ui() {
  trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
