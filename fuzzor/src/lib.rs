#![cfg_attr(not(feature = "std"), no_std)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]

//! Property-test derive macros and runtime support.

#[cfg(all(not(feature = "std"), feature = "alloc"))]
#[allow(unused_extern_crates)]
extern crate alloc as std;

#[cfg(feature = "std")]
#[allow(unused_extern_crates)]
extern crate std;

#[cfg(feature = "quickcheck")]
#[cfg_attr(docsrs, doc(cfg(feature = "quickcheck")))]
pub use ::quickcheck;
#[doc(hidden)]
pub use fuzzor_derive::quickcheck as __quickcheck_macro;
pub use fuzzor_derive::{QuickcheckArbitrary, quickcheck};

/// Reserved runtime support module for generated implementations.
#[doc(hidden)]
pub mod __private {}
