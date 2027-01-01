#![cfg_attr(docsrs, feature(doc_cfg))]

//! Model and code emitters for `fuzzor`.
//!
//! This crate has no `proc_macro` dependency and parses no attributes; it operates solely on
//! `syn` syntax trees and model structs so it can be invoked from procedural macros or build
//! scripts alike.

pub mod derive;
pub mod test_attr;
