#![cfg_attr(docsrs, feature(doc_cfg))]

//! Procedural macro entry points and attribute parsing for `fuzzor`.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use syn::{DeriveInput, Error, ItemFn, parse_macro_input};

mod attrs;
#[cfg(test)]
mod goldens;
mod test_attr;

/// Derive a native `quickcheck::Arbitrary` implementation (`#[quickcheck(...)]`).
#[proc_macro_derive(QuickcheckArbitrary, attributes(quickcheck))]
pub fn derive_quickcheck_arbitrary(input: TokenStream) -> TokenStream {
  let input = parse_macro_input!(input as DeriveInput);
  expand(input)
    .unwrap_or_else(Error::into_compile_error)
    .into()
}

/// Property-test attribute with per-argument `#[strategy(path)]` overrides, runner tuning, and
/// non-panicking `quickcheck_assert!` / `quickcheck_assert_eq!` / `quickcheck_assert_ne!` helpers.
#[proc_macro_attribute]
pub fn quickcheck(args: TokenStream, item: TokenStream) -> TokenStream {
  let args = TokenStream2::from(args);
  let item = parse_macro_input!(item as ItemFn);
  test_attr::expand(args, item)
    .unwrap_or_else(Error::into_compile_error)
    .into()
}

fn box_default() -> Option<fuzzor_codegen::derive::BoxDefault> {
  #[cfg(feature = "std")]
  {
    Some(fuzzor_codegen::derive::BoxDefault::Std)
  }
  #[cfg(all(not(feature = "std"), feature = "alloc"))]
  {
    Some(fuzzor_codegen::derive::BoxDefault::Alloc)
  }
  #[cfg(all(not(feature = "std"), not(feature = "alloc")))]
  {
    None
  }
}

fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
  let spec = attrs::parse_derive_spec(&input)?;
  fuzzor_codegen::derive::expand_derive(&input, &spec, box_default())
}
