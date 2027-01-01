#![cfg(all(feature = "std", feature = "quickcheck"))]

use fuzzor::quickcheck::{Arbitrary, Gen};

#[derive(Clone, Debug, fuzzor::QuickcheckArbitrary)]
#[quickcheck(crate = "fuzzor::quickcheck")]
struct Pair {
  left: u16,
  right: bool,
}

#[test]
fn derive_and_reexport_coexist() {
  let mut g = Gen::new(16);
  let p = Pair::arbitrary(&mut g);
  let _ = p.shrink().next();
  let _ = (p.left, p.right);
}

#[fuzzor::quickcheck(crate = "fuzzor::quickcheck", cases = 8)]
fn attr_macro_works_via_fuzzor(x: u8) -> bool {
  let _ = x;
  true
}
