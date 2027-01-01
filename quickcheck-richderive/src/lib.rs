#![cfg_attr(not(feature = "std"), no_std)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]
#![doc = include_str!("../README.md")]

pub use fuzzor::__quickcheck_macro as quickcheck;
pub use fuzzor::QuickcheckArbitrary as Arbitrary;

#[cfg(test)]
mod tests {
  // Confirm re-exporting the `quickcheck` attribute macro does not leak the
  // `::quickcheck` crate into the module namespace.
  #[allow(dead_code)]
  mod quickcheck {}

  #[allow(unused_imports)]
  use crate::quickcheck;
}
