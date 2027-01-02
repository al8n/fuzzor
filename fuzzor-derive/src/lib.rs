#![cfg_attr(docsrs, feature(doc_cfg))]

//! Procedural macro entry points and attribute parsing for `fuzzor`.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use syn::{DeriveInput, Error, ItemFn, parse_macro_input};

mod attrs;
#[cfg(test)]
mod goldens;
mod item;
mod test_attr;

/// Writes `quickcheck::Arbitrary` for a struct or an enum.
///
/// The type has to be `Clone`. What a field or a type is to do otherwise stands in
/// `#[quickcheck(..)]`; functions and paths are written in quotes.
///
/// | On | Word | |
/// |---|---|---|
/// | type, variant, field | `arbitrary = "f"` | `f(&mut Gen)` makes the value |
/// | type, variant, field | `shrink = "f"` | `f(&value)` gives the smaller values |
/// | type, variant, field | `with = "module"` | both, by `module::arbitrary` and `module::shrink` |
/// | field | `default` | always `Default::default()` |
/// | field | `recursive` | the field leads back to the type through other types |
/// | variant | `skip` | is never made |
/// | type | `bound = "T: Arbitrary"` | in place of the inferred predicates |
/// | type | `crate = "a::quickcheck"` | another path to the `quickcheck` that `fuzzor` hands on |
/// | type | `box = "a::Box"` | another path to `Box` |
///
/// # Types that hold themselves
///
/// A field that names the type itself needs no word. The size of the `Gen` is then about the
/// number of values in all. In a cycle over several types each field that leads round says
/// `recursive`; one that was forgotten does not compile.
///
/// ```ignore
/// #[derive(Clone, Debug, fuzzor::QuickcheckArbitrary)]
/// struct Folder {
///   name: String,
///   #[quickcheck(recursive)]
///   entries: Vec<Entry>,
/// }
///
/// #[derive(Clone, Debug, fuzzor::QuickcheckArbitrary)]
/// enum Entry {
///   File(String),
///   Folder(#[quickcheck(recursive)] Folder),
/// }
/// ```
///
/// A function on a field with `recursive` is handed a `Gen` with the field's share. A generic
/// container says `recursive` on the field that holds its parameter. `recursive = list` is for a
/// list whose name does not say that it is one, and `recursive = false` for a type that only has
/// the same name.
#[proc_macro_derive(QuickcheckArbitrary, attributes(quickcheck))]
pub fn derive_quickcheck_arbitrary(input: TokenStream) -> TokenStream {
  let input = parse_macro_input!(input as DeriveInput);
  item::read(&input)
    .and_then(|item| fuzzor_codegen::quickcheck::expand(&item))
    .unwrap_or_else(Error::into_compile_error)
    .into()
}

/// Writes `arbitrary::Arbitrary` for a struct or an enum.
#[proc_macro_derive(ArbitraryArbitrary)]
pub fn derive_arbitrary_arbitrary(input: TokenStream) -> TokenStream {
  let input = parse_macro_input!(input as DeriveInput);
  item::read_plain(&input)
    .and_then(|item| fuzzor_codegen::arbitrary::expand(&item))
    .unwrap_or_else(Error::into_compile_error)
    .into()
}

/// Writes `proptest::arbitrary::Arbitrary` for a struct or an enum.
#[proc_macro_derive(ProptestArbitrary)]
pub fn derive_proptest_arbitrary(input: TokenStream) -> TokenStream {
  let input = parse_macro_input!(input as DeriveInput);
  item::read_plain(&input)
    .and_then(|item| fuzzor_codegen::proptest::expand(&item))
    .unwrap_or_else(Error::into_compile_error)
    .into()
}

/// Writes `rand::distr::Distribution` for `fuzzor::Budget` and `rand::distr::StandardUniform` for
/// a struct or an enum.
#[proc_macro_derive(RandDistribution)]
pub fn derive_rand_distribution(input: TokenStream) -> TokenStream {
  let input = parse_macro_input!(input as DeriveInput);
  item::read_plain(&input)
    .and_then(|item| fuzzor_codegen::rand::expand(&item))
    .unwrap_or_else(Error::into_compile_error)
    .into()
}

/// Derive a native `quickcheck::Arbitrary` implementation (`#[quickcheck(...)]`) that names
/// `quickcheck` alone, and no runtime part.
#[proc_macro_derive(StandaloneQuickcheckArbitrary, attributes(quickcheck))]
pub fn derive_standalone_quickcheck_arbitrary(input: TokenStream) -> TokenStream {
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
