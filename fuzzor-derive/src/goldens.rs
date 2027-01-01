//! Token-for-token expansion golden tests for every derive type and
//! `#[quickcheck]` function in `quickcheck-richderive/tests/` and
//! `quickcheck-richderive/README.md`.

use std::{
  fs,
  path::{Path, PathBuf},
};

use proc_macro2::TokenStream as TokenStream2;
use quote::ToTokens;
use syn::{Attribute, DeriveInput, Item, ItemFn, Meta, Token, punctuated::Punctuated};

#[cfg(any(feature = "std", feature = "alloc"))]
const TEST_FILES: &[(&str, &str)] = &[
  ("box_path.rs", "tests_box_path.tokens"),
  ("container_with.rs", "tests_container_with.tokens"),
  ("crate_path.rs", "tests_crate_path.tokens"),
  ("enums.rs", "tests_enums.tokens"),
  ("generics.rs", "tests_generics.tokens"),
  ("hygiene.rs", "tests_hygiene.tokens"),
  ("structs.rs", "tests_structs.tokens"),
  ("test_attr.rs", "tests_test_attr.tokens"),
  ("with_mod.rs", "tests_with_mod.tokens"),
];

fn workspace_root() -> PathBuf {
  PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    .parent()
    .expect("fuzzor-derive sits inside workspace root")
    .to_path_buf()
}

fn tests_dir() -> PathBuf {
  workspace_root().join("quickcheck-richderive").join("tests")
}

#[cfg(any(feature = "std", feature = "alloc"))]
fn readme_path() -> PathBuf {
  workspace_root()
    .join("quickcheck-richderive")
    .join("README.md")
}

fn goldens_root() -> PathBuf {
  workspace_root().join("goldens")
}

fn has_arbitrary_derive(attrs: &[Attribute]) -> bool {
  attrs.iter().any(|attr| {
    if !attr.path().is_ident("derive") {
      return false;
    }
    let Ok(paths) = attr.parse_args_with(Punctuated::<syn::Path, Token![,]>::parse_terminated)
    else {
      return false;
    };
    paths.iter().any(|path| {
      path
        .segments
        .last()
        .is_some_and(|seg| seg.ident == "Arbitrary" || seg.ident == "DeriveArbitrary")
    })
  })
}

fn take_quickcheck_attr(attrs: &mut Vec<Attribute>) -> Option<TokenStream2> {
  let idx = attrs.iter().position(|attr| {
    attr
      .path()
      .segments
      .last()
      .is_some_and(|seg| seg.ident == "quickcheck")
  })?;
  let attr = attrs.remove(idx);
  let args = match attr.meta {
    Meta::Path(_) => TokenStream2::new(),
    Meta::List(list) => list.tokens,
    Meta::NameValue(_) => return None,
  };
  Some(args)
}

fn collect_from_items(
  items: &[Item],
  prefix: &str,
  derives: &mut Vec<(String, DeriveInput)>,
  test_fns: &mut Vec<(String, TokenStream2, ItemFn)>,
) {
  for item in items {
    match item {
      Item::Struct(s) if has_arbitrary_derive(&s.attrs) => {
        let name = format!("{prefix}struct {}", s.ident);
        let input: DeriveInput =
          syn::parse2(s.to_token_stream()).expect("parse struct as DeriveInput");
        derives.push((name, input));
      }
      Item::Enum(e) if has_arbitrary_derive(&e.attrs) => {
        let name = format!("{prefix}enum {}", e.ident);
        let input: DeriveInput =
          syn::parse2(e.to_token_stream()).expect("parse enum as DeriveInput");
        derives.push((name, input));
      }
      Item::Fn(f) => {
        let mut cloned = f.clone();
        if let Some(args) = take_quickcheck_attr(&mut cloned.attrs) {
          let name = format!("{prefix}fn {}", cloned.sig.ident);
          test_fns.push((name, args, cloned));
        }
      }
      Item::Mod(m) => {
        if let Some((_, inner)) = &m.content {
          let next_prefix = format!("{prefix}{}::", m.ident);
          collect_from_items(inner, &next_prefix, derives, test_fns);
        }
      }
      _ => {}
    }
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
fn extract_readme_rust_blocks(markdown: &str) -> Vec<String> {
  let mut blocks = Vec::new();
  let mut in_rust = false;
  let mut current = String::new();
  for line in markdown.lines() {
    let trimmed = line.trim();
    if !in_rust {
      if trimmed.starts_with("```rust") {
        in_rust = true;
        current.clear();
      }
    } else if trimmed == "```" {
      in_rust = false;
      blocks.push(std::mem::take(&mut current));
    } else {
      current.push_str(line);
      current.push('\n');
    }
  }
  blocks
}

fn render_entries(
  derives: Vec<(String, DeriveInput)>,
  test_fns: Vec<(String, TokenStream2, ItemFn)>,
) -> String {
  let mut out = String::new();
  for (name, input) in derives {
    let expanded =
      crate::expand(input).unwrap_or_else(|e| panic!("derive expansion failed for `{name}`: {e}"));
    let text = expanded.to_string();
    assert!(
      !text.contains("fuzzor") && !text.contains("quickcheck_richderive"),
      "derive expansion for `{name}` must not name our crates:\n{text}"
    );
    out.push_str("=== ");
    out.push_str(&name);
    out.push_str(" ===\n");
    out.push_str(&text);
    out.push('\n');
  }
  for (name, args, item_fn) in test_fns {
    let expanded = crate::test_attr::expand(args, item_fn)
      .unwrap_or_else(|e| panic!("#[quickcheck] expansion failed for `{name}`: {e}"));
    let text = expanded.to_string();
    assert!(
      !text.contains("fuzzor") && !text.contains("quickcheck_richderive"),
      "#[quickcheck] expansion for `{name}` must not name our crates:\n{text}"
    );
    out.push_str("=== ");
    out.push_str(&name);
    out.push_str(" ===\n");
    out.push_str(&text);
    out.push('\n');
  }
  out
}

fn check_golden(golden_path: &Path, actual: &str) {
  let expected = fs::read_to_string(golden_path)
    .unwrap_or_else(|e| panic!("missing golden {}: {e}", golden_path.display()));
  assert_eq!(
    actual,
    expected,
    "token-for-token expansion drifted from {}",
    golden_path.display()
  );
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn expansions_match_goldens_token_for_token() {
  let tier = if cfg!(feature = "std") {
    "std"
  } else {
    "alloc"
  };
  let tier_dir = goldens_root().join(tier);

  let mut total_test_derives = 0usize;
  let mut total_test_fns = 0usize;
  for &(src_file, golden_file) in TEST_FILES {
    let src = fs::read_to_string(tests_dir().join(src_file))
      .unwrap_or_else(|e| panic!("read {src_file}: {e}"));
    let parsed = syn::parse_file(&src).unwrap_or_else(|e| panic!("parse {src_file}: {e}"));
    let mut derives = Vec::new();
    let mut test_fns = Vec::new();
    collect_from_items(&parsed.items, "", &mut derives, &mut test_fns);
    total_test_derives += derives.len();
    total_test_fns += test_fns.len();
    let rendered = render_entries(derives, test_fns);
    check_golden(&tier_dir.join(golden_file), &rendered);
  }
  assert_eq!(
    total_test_derives, 46,
    "expected all 46 derive types in tests/"
  );
  assert_eq!(
    total_test_fns, 18,
    "expected all 18 #[quickcheck] fns in tests/"
  );

  let readme = fs::read_to_string(readme_path()).expect("read README.md");
  let mut readme_derives = Vec::new();
  let mut readme_fns = Vec::new();
  for (idx, block) in extract_readme_rust_blocks(&readme).into_iter().enumerate() {
    let Ok(parsed) = syn::parse_file(&block) else {
      continue;
    };
    let prefix = format!("block_{}::", idx + 1);
    collect_from_items(&parsed.items, &prefix, &mut readme_derives, &mut readme_fns);
  }
  assert_eq!(
    readme_derives.len(),
    9,
    "expected all 9 derive types in README.md"
  );
  assert_eq!(
    readme_fns.len(),
    6,
    "expected all 6 #[quickcheck] fns in README.md"
  );
  let rendered = render_entries(readme_derives, readme_fns);
  check_golden(&tier_dir.join("readme.tokens"), &rendered);
}

#[cfg(all(not(feature = "std"), not(feature = "alloc")))]
#[test]
fn no_box_feature_requires_explicit_box_override() {
  let src = fs::read_to_string(tests_dir().join("box_path.rs")).expect("read box_path.rs");
  let parsed = syn::parse_file(&src).expect("parse box_path.rs");
  let mut derives = Vec::new();
  let mut test_fns = Vec::new();
  collect_from_items(&parsed.items, "", &mut derives, &mut test_fns);
  assert_eq!(derives.len(), 2);
  let rendered = render_entries(derives, test_fns);
  check_golden(
    &goldens_root().join("std").join("tests_box_path.tokens"),
    &rendered,
  );

  let plain: DeriveInput = syn::parse_quote!(
    #[derive(Clone)]
    struct Plain {
      x: u8,
    }
  );
  let err = crate::expand(plain).unwrap_err().to_string();
  assert!(err.contains("no `Box` type available"), "{err}");
}

/// A type that holds itself gets no runtime part from this entry either.
#[cfg(feature = "std")]
#[test]
fn a_type_that_holds_itself() {
  let parsed: syn::File = syn::parse_quote! {
    #[derive(Clone, Arbitrary)]
    struct Tree<T> {
      value: T,
      left: Option<Box<Tree<T>>>,
      children: Vec<Self>,
    }

    #[derive(Clone, Arbitrary)]
    enum Expr {
      Lit(u32),
      Add(Box<Expr>, Box<Expr>),
      #[quickcheck(skip)]
      Call { callee: Box<Expr>, args: Vec<Expr> },
    }
  };
  let mut derives = Vec::new();
  let mut test_fns = Vec::new();
  collect_from_items(&parsed.items, "", &mut derives, &mut test_fns);
  assert_eq!(derives.len(), 2);
  let rendered = render_entries(derives, test_fns);
  assert!(!rendered.contains("fuzzor"));
  check_golden(
    &goldens_root().join("std").join("holds_itself.tokens"),
    &rendered,
  );
}
