//! Parsing of `#[quickcheck(...)]` attribute arguments and per-parameter `#[strategy(...)]`
//! attributes before handing off to `fuzzor_codegen::test_attr`.

use std::collections::HashSet;

use fuzzor_codegen::test_attr::{
  ArgPlan, TestAttrSpec, expand_test_attr, reject_unsupported_signature,
};
use proc_macro2::{Span, TokenStream as TokenStream2};
use syn::{
  Attribute, Error, FnArg, Ident, ItemFn, LitInt, LitStr, Pat, PatType, Path, Signature, Token,
  ext::IdentExt,
  parse::{Parse, ParseStream},
  parse_str,
  punctuated::Punctuated,
  spanned::Spanned,
};

pub(crate) fn expand(args: TokenStream2, mut item: ItemFn) -> syn::Result<TokenStream2> {
  let spec = parse_test_attr_args(args)?;
  reject_unsupported_signature(&item.sig)?;
  let plans = build_arg_plans(&mut item.sig)?;
  expand_test_attr(&spec, &item, &plans)
}

fn parse_test_attr_args(tokens: TokenStream2) -> syn::Result<TestAttrSpec> {
  if tokens.is_empty() {
    return Ok(TestAttrSpec::default());
  }
  let parsed: ParsedTestAttrArgs = syn::parse2(tokens)?;
  Ok(parsed.0)
}

struct ParsedTestAttrArgs(TestAttrSpec);

impl Parse for ParsedTestAttrArgs {
  fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
    let mut out = TestAttrSpec::default();
    let mut seen: HashSet<String> = HashSet::new();
    let entries: Punctuated<KvEntry, Token![,]> = Punctuated::parse_terminated(input)?;

    for entry in entries {
      let key_str = entry.key.to_string();
      if !seen.insert(key_str.clone()) {
        return Err(Error::new(
          entry.key.span(),
          format!("duplicate key `{key_str}` in #[quickcheck_richderive::quickcheck(...)]"),
        ));
      }

      match key_str.as_str() {
        "cases" => out.cases = parse_u64(&entry, "cases")?,
        "max_tests" => out.max_tests = parse_u64(&entry, "max_tests")?,
        "gen_size" => out.gen_size = parse_usize(&entry, "gen_size")?,
        "min_tests_passed" => {
          out.min_tests_passed = Some(parse_u64(&entry, "min_tests_passed")?);
        }
        "crate" => out.crate_path = Some(expect_path_string(&entry, "crate")?),
        _ => {
          return Err(Error::new(
            entry.key.span(),
            format!(
              "unknown key `{key_str}` in #[quickcheck_richderive::quickcheck(...)]; \
               expected one of `cases`, `max_tests`, `gen_size`, `min_tests_passed`, or \
               `crate`. For a per-argument generator, attach `#[strategy(path)]` to the \
               fn parameter instead. (Note: deterministic seeding via `seed` is not \
               supported by upstream `quickcheck`; see the README's reference table.)"
            ),
          ));
        }
      }
    }

    Ok(Self(out))
  }
}

struct KvEntry {
  key: Ident,
  value: KvValue,
}

impl Parse for KvEntry {
  fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
    let key: Ident = Ident::parse_any(input)?;
    let _eq: Token![=] = input.parse()?;
    let value: KvValue = input.parse()?;
    Ok(Self { key, value })
  }
}

enum KvValue {
  Int(LitInt),
  Str(LitStr),
}

impl KvValue {
  fn span(&self) -> Span {
    match self {
      Self::Int(lit) => lit.span(),
      Self::Str(lit) => lit.span(),
    }
  }
}

impl Parse for KvValue {
  fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
    let lookahead = input.lookahead1();
    if lookahead.peek(LitInt) {
      Ok(Self::Int(input.parse()?))
    } else if lookahead.peek(LitStr) {
      Ok(Self::Str(input.parse()?))
    } else {
      Err(lookahead.error())
    }
  }
}

fn parse_u64(entry: &KvEntry, key: &str) -> syn::Result<u64> {
  match &entry.value {
    KvValue::Int(lit) => lit
      .base10_parse::<u64>()
      .map_err(|e| Error::new(lit.span(), format!("`{key}` must fit in `u64`: {e}"))),
    KvValue::Str(_) => Err(Error::new(
      entry.value.span(),
      format!("`{key}` expects an integer literal, not a string"),
    )),
  }
}

fn parse_usize(entry: &KvEntry, key: &str) -> syn::Result<usize> {
  match &entry.value {
    KvValue::Int(lit) => lit
      .base10_parse::<usize>()
      .map_err(|e| Error::new(lit.span(), format!("`{key}` must fit in `usize`: {e}"))),
    KvValue::Str(_) => Err(Error::new(
      entry.value.span(),
      format!("`{key}` expects an integer literal, not a string"),
    )),
  }
}

fn expect_path_string(entry: &KvEntry, key: &str) -> syn::Result<Path> {
  let lit = match &entry.value {
    KvValue::Str(lit) => lit,
    KvValue::Int(_) => {
      return Err(Error::new(
        entry.value.span(),
        format!("`{key}` expects a string literal path (e.g. `{key} = \"::quickcheck\"`)"),
      ));
    }
  };
  parse_str::<Path>(&lit.value()).map_err(|e| Error::new(lit.span(), e))
}

fn build_arg_plans(sig: &mut Signature) -> syn::Result<Vec<ArgPlan>> {
  let mut plans: Vec<ArgPlan> = Vec::with_capacity(sig.inputs.len());

  for input in sig.inputs.iter_mut() {
    match input {
      FnArg::Typed(PatType { attrs, pat, ty, .. }) => {
        let (ident, mutability) = match pat.as_ref() {
          Pat::Ident(pi) => (pi.ident.clone(), pi.mutability.is_some()),
          other => {
            return Err(Error::new(
              other.span(),
              "internal: non-ident pattern reached arg-plan builder",
            ));
          }
        };

        let mut strategy_path: Option<Path> = None;
        let mut passthrough: Vec<Attribute> = Vec::with_capacity(attrs.len());

        for attr in attrs.drain(..) {
          if attr.path().is_ident("strategy") {
            if strategy_path.is_some() {
              return Err(Error::new(
                attr.span(),
                format!(
                  "duplicate `#[strategy(...)]` on parameter `{ident}` — \
                   each parameter accepts at most one strategy attribute"
                ),
              ));
            }
            let path: Path = attr.parse_args::<Path>().map_err(|e| {
              Error::new(
                e.span(),
                format!("`#[strategy(...)]` expects a path (e.g. `#[strategy(my::gen)]`): {e}"),
              )
            })?;
            strategy_path = Some(path);
          } else {
            passthrough.push(attr);
          }
        }

        plans.push(ArgPlan {
          ident,
          mutability,
          ty: (**ty).clone(),
          strategy_path,
          passthrough_attrs: passthrough,
        });
      }
      FnArg::Receiver(r) => {
        return Err(Error::new(
          r.span(),
          "#[quickcheck_richderive::quickcheck] expects free functions, not methods",
        ));
      }
    }
  }

  Ok(plans)
}
