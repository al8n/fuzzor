//! Model and code generation for `#[quickcheck]` test function expansions.

use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::{
  Attribute, Error, FnArg, Ident, ItemFn, Pat, PatType, Path, ReturnType, Safety, Signature, Type,
  spanned::Spanned,
};

/// Runner configuration and crate path for a `#[quickcheck]` test function.
#[derive(Clone, Debug)]
pub struct TestAttrSpec {
  /// `cases = N` — `.tests(N)`. Default `100`.
  pub cases: u64,
  /// `max_tests = N` — `.max_tests(N)` (discard cap). Default `10_000`.
  pub max_tests: u64,
  /// `gen_size = N` — `Gen::new(N)`. Default `100`.
  pub gen_size: usize,
  /// `min_tests_passed = N` — `.min_tests_passed(N)`. `None` omits the call.
  pub min_tests_passed: Option<u64>,
  /// `crate = "path"` — base path for quickcheck symbols. Default `::quickcheck`.
  pub crate_path: Option<Path>,
}

impl Default for TestAttrSpec {
  fn default() -> Self {
    Self {
      cases: 100,
      max_tests: 10_000,
      gen_size: 100,
      min_tests_passed: None,
      crate_path: None,
    }
  }
}

impl TestAttrSpec {
  /// Returns the configured quickcheck crate path, defaulting to `::quickcheck`.
  pub fn crate_path_or_default(&self) -> Path {
    self
      .crate_path
      .clone()
      .unwrap_or_else(|| syn::parse_quote!(::quickcheck))
  }
}

/// Description of one positional argument of a `#[quickcheck]` test function.
#[derive(Clone, Debug)]
pub struct ArgPlan {
  /// Original parameter identifier from the user's signature.
  pub ident: Ident,
  /// Whether the parameter binding carried `mut`.
  pub mutability: bool,
  /// Declared parameter type.
  pub ty: Type,
  /// Optional custom generator path for this parameter.
  pub strategy_path: Option<Path>,
  /// Non-strategy attributes preserved on the inner function parameter.
  pub passthrough_attrs: Vec<Attribute>,
}

/// Reject function signature shapes that cannot survive the wrapper expansion.
pub fn reject_unsupported_signature(sig: &Signature) -> syn::Result<()> {
  if let Some(variadic) = &sig.variadic {
    return Err(Error::new(
      variadic.span(),
      "#[quickcheck_richderive::quickcheck] does not support variadic functions",
    ));
  }
  for input in &sig.inputs {
    match input {
      FnArg::Receiver(r) => {
        return Err(Error::new(
          r.span(),
          "#[quickcheck_richderive::quickcheck] expects free functions, not methods (no `self`)",
        ));
      }
      FnArg::Typed(PatType { pat, .. }) => match pat.as_ref() {
        Pat::Ident(_) => {}
        _ => {
          return Err(Error::new(
            pat.span(),
            "#[quickcheck_richderive::quickcheck] expects each fn argument to be a plain \
             identifier (no patterns); rebind inside the body if you need destructuring",
          ));
        }
      },
    }
  }
  Ok(())
}

/// Expand a `#[quickcheck]` test function from its parsed [`TestAttrSpec`] and [`ArgPlan`] list.
pub fn expand_test_attr(
  spec: &TestAttrSpec,
  item: &ItemFn,
  plans: &[ArgPlan],
) -> syn::Result<TokenStream2> {
  let qc = spec.crate_path_or_default();

  let inner_fn_ident: Ident = Ident::new("__qrd_inner", Span::mixed_site());
  let wrapper_fn_ident: Ident = Ident::new("__qrd_wrapper", Span::mixed_site());
  let g_param: Ident = Ident::new("__qrd_g", Span::mixed_site());

  let newtype_defs: Vec<TokenStream2> = plans
    .iter()
    .filter_map(|p| newtype_def(p, &g_param, &qc))
    .collect();

  let wrapper_params: Vec<TokenStream2> = plans
    .iter()
    .map(|p| {
      let pname = wrapper_param_ident(&p.ident);
      let pty = wrapper_param_type(p);
      quote!(#pname: #pty)
    })
    .collect();

  let inner_call_args: Vec<TokenStream2> = plans
    .iter()
    .map(|p| {
      let pname = wrapper_param_ident(&p.ident);
      if p.strategy_path.is_some() {
        quote!(#pname.0)
      } else {
        quote!(#pname)
      }
    })
    .collect();

  let wrapper_fn_type_inputs: Vec<TokenStream2> = plans.iter().map(wrapper_param_type).collect();

  let return_ty = match &item.sig.output {
    ReturnType::Default => quote!(()),
    ReturnType::Type(_, ty) => quote!(#ty),
  };

  let inner_params: Vec<TokenStream2> = plans
    .iter()
    .map(|p| {
      let id = &p.ident;
      let ty = &p.ty;
      let attrs = &p.passthrough_attrs;
      if p.mutability {
        quote!(#(#attrs)* mut #id: #ty)
      } else {
        quote!(#(#attrs)* #id: #ty)
      }
    })
    .collect();

  let inner_item = rewrite_to_inner(item, &inner_fn_ident, &inner_params, &return_ty)?;

  let cases = spec.cases;
  let max_tests = spec.max_tests;
  let gen_size = spec.gen_size;
  let min_chain = match spec.min_tests_passed {
    Some(n) => quote!(.min_tests_passed(#n)),
    None => quote!(),
  };

  let outer_name = &item.sig.ident;
  let outer_attrs = &item.attrs;
  let prop_macros = quickcheck_assert_macros(&qc);

  Ok(quote! {
    #(#outer_attrs)*
    #[test]
    fn #outer_name() {
      // `quickcheck_assert!` family — in scope for the user's body via macro_rules
      // textual hoisting.
      #prop_macros

      // Re-emit the user's fn verbatim, renamed to the inner ident.
      #inner_item

      // Per-strategy newtypes (zero of them if no overrides).
      #(#newtype_defs)*

      // The wrapper-fn whose signature is what `.quickcheck()` will run
      // through `Testable`. It accepts the per-arg `Arbitrary` types
      // (overridden or natural) and forwards to `__qrd_inner`.
      fn #wrapper_fn_ident(#(#wrapper_params),*) -> #return_ty {
        #inner_fn_ident(#(#inner_call_args),*)
      }

      #qc::QuickCheck::new()
        .rng(#qc::Gen::new(#gen_size))
        .tests(#cases)
        .max_tests(#max_tests)
        #min_chain
        .quickcheck(#wrapper_fn_ident as fn(#(#wrapper_fn_type_inputs),*) -> #return_ty);
    }
  })
}

fn quickcheck_assert_macros(qc: &Path) -> TokenStream2 {
  quote! {
    macro_rules! quickcheck_assert {
      ($cond:expr $(,)?) => {
        if !($cond) {
          return #qc::TestResult::error(
            ::core::concat!(::core::file!(), ":", ::core::line!(), ": ", ::core::stringify!($cond))
          );
        }
      };
      ($cond:expr, $($fmt:tt)+) => {
        if !($cond) {
          return #qc::TestResult::error(
            ::std::format!(
              "{}:{}: {}: {}",
              ::core::file!(),
              ::core::line!(),
              ::core::stringify!($cond),
              ::core::format_args!($($fmt)+)
            )
          );
        }
      };
    }

    macro_rules! quickcheck_assert_eq {
      ($left:expr, $right:expr $(,)?) => {
        {
          let __qrd_left = &($left);
          let __qrd_right = &($right);
          if !(*__qrd_left == *__qrd_right) {
            return #qc::TestResult::error(
              ::std::format!(
                "{}:{}: {} == {} failed: left = {:?}, right = {:?}",
                ::core::file!(),
                ::core::line!(),
                ::core::stringify!($left),
                ::core::stringify!($right),
                __qrd_left,
                __qrd_right,
              )
            );
          }
        }
      };
      ($left:expr, $right:expr, $($fmt:tt)+) => {
        {
          let __qrd_left = &($left);
          let __qrd_right = &($right);
          if !(*__qrd_left == *__qrd_right) {
            return #qc::TestResult::error(
              ::std::format!(
                "{}:{}: {} == {} failed: left = {:?}, right = {:?}: {}",
                ::core::file!(),
                ::core::line!(),
                ::core::stringify!($left),
                ::core::stringify!($right),
                __qrd_left,
                __qrd_right,
                ::core::format_args!($($fmt)+),
              )
            );
          }
        }
      };
    }

    macro_rules! quickcheck_assert_ne {
      ($left:expr, $right:expr $(,)?) => {
        {
          let __qrd_left = &($left);
          let __qrd_right = &($right);
          if !(*__qrd_left != *__qrd_right) {
            return #qc::TestResult::error(
              ::std::format!(
                "{}:{}: {} != {} failed: left = {:?}, right = {:?}",
                ::core::file!(),
                ::core::line!(),
                ::core::stringify!($left),
                ::core::stringify!($right),
                __qrd_left,
                __qrd_right,
              )
            );
          }
        }
      };
      ($left:expr, $right:expr, $($fmt:tt)+) => {
        {
          let __qrd_left = &($left);
          let __qrd_right = &($right);
          if !(*__qrd_left != *__qrd_right) {
            return #qc::TestResult::error(
              ::std::format!(
                "{}:{}: {} != {} failed: left = {:?}, right = {:?}: {}",
                ::core::file!(),
                ::core::line!(),
                ::core::stringify!($left),
                ::core::stringify!($right),
                __qrd_left,
                __qrd_right,
                ::core::format_args!($($fmt)+),
              )
            );
          }
        }
      };
    }
  }
}

fn rewrite_to_inner(
  item: &ItemFn,
  inner_ident: &Ident,
  inner_params: &[TokenStream2],
  return_ty: &TokenStream2,
) -> syn::Result<TokenStream2> {
  let constness = &item.sig.constness;
  let asyncness = &item.sig.asyncness;
  if asyncness.is_some() {
    return Err(Error::new(
      asyncness.span(),
      "#[quickcheck_richderive::quickcheck] does not support `async fn` — \
       quickcheck has no async test runner; remove `async` or wait for upstream support",
    ));
  }
  let safety = &item.sig.safety;
  if let Safety::Unsafe(unsafe_token) = safety {
    return Err(Error::new(
      unsafe_token.span(),
      "#[quickcheck_richderive::quickcheck] does not support `unsafe fn`",
    ));
  }
  let abi = &item.sig.abi;
  let generics = &item.sig.generics;
  if !generics.params.is_empty() {
    return Err(Error::new(
      generics.span(),
      "#[quickcheck_richderive::quickcheck] does not support generic functions",
    ));
  }
  let where_clause = &generics.where_clause;
  let body = &item.block;

  Ok(quote! {
    #constness #asyncness #safety #abi fn #inner_ident #generics(#(#inner_params),*) -> #return_ty #where_clause
      #body
  })
}

fn newtype_def(plan: &ArgPlan, g_param: &Ident, qc: &Path) -> Option<TokenStream2> {
  let path = plan.strategy_path.as_ref()?;
  let ty = &plan.ty;
  let nt_name = newtype_ident(&plan.ident);

  Some(quote! {
    #[derive(::core::clone::Clone)]
    #[allow(non_camel_case_types)]
    struct #nt_name(#ty);

    impl ::core::fmt::Debug for #nt_name {
      fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        ::core::fmt::Debug::fmt(&self.0, f)
      }
    }

    impl #qc::Arbitrary for #nt_name {
      fn arbitrary(#g_param: &mut #qc::Gen) -> Self {
        Self(#path(#g_param))
      }
      fn shrink(&self) -> ::std::boxed::Box<dyn ::core::iter::Iterator<Item = Self>> {
        ::std::boxed::Box::new(
          <#ty as #qc::Arbitrary>::shrink(&self.0).map(#nt_name)
        )
      }
    }
  })
}

fn newtype_ident(arg: &Ident) -> Ident {
  format_ident!("__QrdArg_{}", arg, span = Span::mixed_site())
}

fn wrapper_param_ident(arg: &Ident) -> Ident {
  format_ident!("__qrd_arg_{}", arg, span = Span::mixed_site())
}

fn wrapper_param_type(plan: &ArgPlan) -> TokenStream2 {
  if plan.strategy_path.is_some() {
    let nt = newtype_ident(&plan.ident);
    quote!(#nt)
  } else {
    let ty = &plan.ty;
    quote!(#ty)
  }
}
