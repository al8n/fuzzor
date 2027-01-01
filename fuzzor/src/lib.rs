#![cfg_attr(not(feature = "std"), no_std)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]

//! Property-test derive macros and runtime support.
//!
//! With the feature `quickcheck`, `QuickcheckArbitrary` writes `quickcheck::Arbitrary` for a struct
//! or an enum, also for one that holds itself:
//!
#![cfg_attr(feature = "quickcheck", doc = "```")]
#![cfg_attr(not(feature = "quickcheck"), doc = "```ignore")]
//! use fuzzor::quickcheck::{Arbitrary, Gen};
//!
//! #[derive(Clone, Debug, fuzzor::QuickcheckArbitrary)]
//! struct User {
//!   name: String,
//!   friends: Vec<User>,
//! }
//!
//! let user = User::arbitrary(&mut Gen::new(100));
//! for smaller in user.shrink().take(10) {
//!   println!("{smaller:?}");
//! }
//! ```
//!
//! The size of the `Gen` is a budget then: about so many users come out in all.

#[cfg(all(not(feature = "std"), feature = "alloc"))]
#[allow(unused_extern_crates)]
extern crate alloc as std;

#[cfg(feature = "std")]
#[allow(unused_extern_crates)]
extern crate std;

#[cfg(feature = "arbitrary")]
#[cfg_attr(docsrs, doc(cfg(feature = "arbitrary")))]
pub use ::arbitrary;
#[cfg(all(feature = "proptest", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "proptest", any(feature = "std", feature = "alloc"))))
)]
pub use ::proptest;
#[cfg(feature = "quickcheck")]
#[cfg_attr(docsrs, doc(cfg(feature = "quickcheck")))]
pub use ::quickcheck;
#[cfg(feature = "rand_0_10")]
#[cfg_attr(docsrs, doc(cfg(feature = "rand_0_10")))]
pub use ::rand;
#[cfg(feature = "arbitrary")]
#[cfg_attr(docsrs, doc(cfg(feature = "arbitrary")))]
pub use fuzzor_derive::ArbitraryArbitrary;
#[cfg(all(feature = "proptest", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "proptest", any(feature = "std", feature = "alloc"))))
)]
pub use fuzzor_derive::ProptestArbitrary;
#[cfg(feature = "quickcheck")]
#[cfg_attr(docsrs, doc(cfg(feature = "quickcheck")))]
pub use fuzzor_derive::QuickcheckArbitrary;
#[cfg(feature = "rand_0_10")]
#[cfg_attr(docsrs, doc(cfg(feature = "rand_0_10")))]
pub use fuzzor_derive::RandDistribution;
#[doc(hidden)]
pub use fuzzor_derive::StandaloneQuickcheckArbitrary as __StandaloneQuickcheckArbitrary;
#[doc(hidden)]
pub use fuzzor_derive::quickcheck as __quickcheck_macro;
pub use fuzzor_derive::quickcheck;

#[cfg(any(feature = "quickcheck", feature = "proptest", feature = "rand_0_10"))]
mod budget;
#[cfg(any(feature = "quickcheck", feature = "proptest", feature = "rand_0_10"))]
#[cfg_attr(
  docsrs,
  doc(cfg(any(feature = "quickcheck", feature = "proptest", feature = "rand_0_10")))
)]
pub use budget::Budget;

#[doc(hidden)]
pub mod __private;
