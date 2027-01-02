#![cfg_attr(docsrs, feature(doc_cfg))]

//! Model and code emitters for `fuzzor`.
//!
//! This crate has no `proc_macro` dependency and parses no attributes. A procedural macro or a
//! build script describes a type with the [`model`], and an emitter such as [`quickcheck::expand`]
//! writes the implementation. That code calls the runtime part in `fuzzor`.
//!
//! [`derive`](mod@derive) writes `quickcheck::Arbitrary` by itself, without the runtime part.

pub mod arbitrary;
pub mod derive;
mod emit;
pub mod layers;
pub mod model;
pub mod proptest;
pub mod quickcheck;
pub mod rand;
mod recursion;
pub mod test_attr;
