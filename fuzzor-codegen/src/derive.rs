//! Model and code generation for `quickcheck::Arbitrary` derive implementations.

use std::collections::HashSet;

use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::{
  Data, DataEnum, DeriveInput, Error, Fields, Ident, Path, Token, Type, WherePredicate,
  punctuated::Punctuated,
};

/// Default `Box` spelling used for `shrink`'s return type when the container sets no explicit
/// `box = "..."` path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxDefault {
  /// Emit `::std::boxed::Box`.
  Std,
  /// Emit a self-contained `extern crate alloc as <alias>;` and `<alias>::boxed::Box`.
  Alloc,
}

/// Container-level options for deriving `quickcheck::Arbitrary`.
#[derive(Clone, Debug, Default)]
pub struct ContainerSpec {
  /// Base path for emitted `Arbitrary` / `Gen` (default `::quickcheck`).
  pub crate_path: Option<Path>,
  /// Explicit `where`-clause predicates replacing inferred bounds when non-empty.
  pub bounds: Vec<WherePredicate>,
  /// Module exporting both `arbitrary` and `shrink` for the whole container.
  pub with: Option<Path>,
  /// Function generating the whole container value.
  pub arbitrary: Option<Path>,
  /// Function shrinking the whole container value.
  pub shrink: Option<Path>,
  /// Explicit `Box` type path overriding `BoxDefault`.
  pub box_path: Option<Path>,
}

impl ContainerSpec {
  /// Returns the configured quickcheck crate path, defaulting to `::quickcheck`.
  pub fn crate_path_or_default(&self) -> Path {
    self
      .crate_path
      .clone()
      .unwrap_or_else(|| syn::parse_quote!(::quickcheck))
  }
}

/// Field-level options for a struct field or an enum variant field.
#[derive(Clone, Debug, Default)]
pub struct FieldSpec {
  /// Module exporting `arbitrary` and `shrink` for this field.
  pub with: Option<Path>,
  /// Function generating this field.
  pub arbitrary: Option<Path>,
  /// Function shrinking this field.
  pub shrink: Option<Path>,
  /// Generate via `Default::default()` and hold constant when shrinking.
  pub default: bool,
}

/// Variant-level options for an enum variant, together with its per-field options.
#[derive(Clone, Debug, Default)]
pub struct VariantSpec {
  /// Exclude this variant from `arbitrary` selection.
  pub skip: bool,
  /// Module exporting `arbitrary` and `shrink` for this variant.
  pub with: Option<Path>,
  /// Function generating this variant.
  pub arbitrary: Option<Path>,
  /// Function shrinking this variant.
  pub shrink: Option<Path>,
  /// Per-field options matching the variant's declared fields in order.
  pub fields: Vec<FieldSpec>,
}

/// Per-field or per-variant model paired with the target item's `syn::Data`.
#[derive(Clone, Debug)]
pub enum BodySpec {
  /// Struct fields in declaration order.
  Struct(Vec<FieldSpec>),
  /// Enum variants in declaration order.
  Enum(Vec<VariantSpec>),
  /// Union target (rejected during expansion).
  Union,
}

/// Complete derive model handed to [`expand_derive`].
#[derive(Clone, Debug)]
pub struct DeriveSpec {
  /// Container-level options.
  pub container: ContainerSpec,
  /// Per-field or per-variant options.
  pub body: BodySpec,
}

/// Expand a `quickcheck::Arbitrary` implementation from a parsed `DeriveInput` and its [`DeriveSpec`].
pub fn expand_derive(
  input: &DeriveInput,
  spec: &DeriveSpec,
  box_default: Option<BoxDefault>,
) -> syn::Result<TokenStream2> {
  let qc = spec.container.crate_path_or_default();

  // Allocates all macro-internal identifiers so none collides with a user
  // `const` parameter of the same spelling (which bypasses macro hygiene).
  let hyg = Hygiene::new(input);

  // The `&mut Gen` parameter ident, shared by the impl signature and every
  // generated body (collision-free + `mixed_site`).
  let g = hyg.ident("__quickcheck_g");

  // `Box` for `shrink`'s return: an explicit `box = "..."`, or the feature
  // default. `box_prelude` carries the `extern crate alloc` alias for the
  // self-contained alloc default (empty otherwise).
  let (box_prelude, box_ty) = box_setup(&spec.container, &hyg, box_default)?;

  let name = &input.ident;
  let (impl_generics, ty_generics, _) = input.generics.split_for_impl();
  let where_clause = build_where_clause(input, spec, &qc);

  let (arbitrary_body, shrink_body) = match (&input.data, &spec.body) {
    (Data::Struct(data), BodySpec::Struct(field_specs)) => struct_bodies(
      name,
      &data.fields,
      field_specs,
      &spec.container,
      &g,
      &hyg,
      &box_ty,
      &qc,
    ),
    (Data::Enum(data), BodySpec::Enum(variant_specs)) => enum_bodies(
      name,
      data,
      variant_specs,
      &spec.container,
      &g,
      &hyg,
      &box_ty,
      &qc,
    )?,
    (Data::Union(_), _) | (_, BodySpec::Union) => {
      return Err(Error::new_spanned(
        input,
        "`#[derive(Arbitrary)]` does not support unions",
      ));
    }
    _ => {
      return Err(Error::new_spanned(
        input,
        "internal: derive body spec does not match item kind",
      ));
    }
  };

  Ok(quote! {
    const _: () = {
      #box_prelude
      // `#[automatically_derived]` marks this as derive output (and is exempt
      // from `non_local_definitions`); the `allow` is defensive across rustc
      // versions, with `unknown_lints` keeping it valid on toolchains predating
      // the lint.
      #[automatically_derived]
      #[allow(unknown_lints, non_local_definitions)]
      impl #impl_generics #qc::Arbitrary for #name #ty_generics #where_clause {
        fn arbitrary(#g: &mut #qc::Gen) -> Self {
          #arbitrary_body
        }

        fn shrink(&self) -> #box_ty<dyn ::core::iter::Iterator<Item = Self>> {
          #shrink_body
        }
      }
    };
  })
}

/// Allocates macro-internal identifiers that cannot collide with the target
/// type's generic parameters.
struct Hygiene {
  suffix: String,
}

impl Hygiene {
  fn new(input: &DeriveInput) -> Self {
    let max_trailing_underscores = input
      .generics
      .type_params()
      .map(|p| p.ident.to_string())
      .chain(input.generics.const_params().map(|p| p.ident.to_string()))
      .filter(|name| name.starts_with("__quickcheck_"))
      .map(|name| name.chars().rev().take_while(|&c| c == '_').count())
      .max();
    let suffix = match max_trailing_underscores {
      Some(k) => "_".repeat(k + 1),
      None => String::new(),
    };
    Self { suffix }
  }

  /// A `mixed_site` identifier for `base`, suffixed so it cannot collide with a
  /// user `const` parameter.
  fn ident(&self, base: &str) -> Ident {
    Ident::new(&format!("{base}{}", self.suffix), Span::mixed_site())
  }
}

/// `Box` selection for `shrink`'s return type, returned as `(prelude, box_path)`.
fn box_setup(
  container: &ContainerSpec,
  hyg: &Hygiene,
  box_default: Option<BoxDefault>,
) -> syn::Result<(TokenStream2, Path)> {
  if let Some(p) = &container.box_path {
    return Ok((TokenStream2::new(), p.clone()));
  }
  match box_default {
    Some(BoxDefault::Std) => Ok((TokenStream2::new(), syn::parse_quote!(::std::boxed::Box))),
    Some(BoxDefault::Alloc) => {
      let alias = hyg.ident("__quickcheck_alloc");
      Ok((
        quote!(extern crate alloc as #alias;),
        syn::parse_quote!(#alias::boxed::Box),
      ))
    }
    None => Err(Error::new(
      Span::call_site(),
      "quickcheck-derive: no `Box` type available — enable the `std` (default) or \
       `alloc` feature, or set a container `#[quickcheck(box = \"...\")]`",
    )),
  }
}

/// Build the `where` clause for the impl.
fn build_where_clause(input: &DeriveInput, spec: &DeriveSpec, qc: &Path) -> TokenStream2 {
  let mut predicates: Punctuated<WherePredicate, Token![,]> = input
    .generics
    .where_clause
    .as_ref()
    .map(|w| w.predicates.clone())
    .unwrap_or_default();

  if spec.container.bounds.is_empty() {
    if !input.generics.params.is_empty() {
      predicates.push(syn::parse_quote!(Self: ::core::clone::Clone + 'static));
    }
    for ty in inferred_field_types(input, spec, |a| {
      a.with.is_none() && a.arbitrary.is_none() && !a.default
    }) {
      predicates.push(syn::parse_quote!(#ty: #qc::Arbitrary));
    }
    for ty in inferred_field_types(input, spec, |a| a.default) {
      predicates.push(syn::parse_quote!(#ty: ::core::default::Default));
    }
  } else {
    for predicate in &spec.container.bounds {
      predicates.push(predicate.clone());
    }
  }

  if predicates.is_empty() {
    quote!()
  } else {
    quote!(where #predicates)
  }
}

/// The set of field types that should receive an inferred bound, deduplicated in first-seen order.
fn inferred_field_types(
  input: &DeriveInput,
  spec: &DeriveSpec,
  select: fn(&FieldSpec) -> bool,
) -> Vec<Type> {
  let param_idents: Vec<Ident> = input
    .generics
    .type_params()
    .map(|p| p.ident.clone())
    .chain(input.generics.const_params().map(|p| p.ident.clone()))
    .collect();
  if param_idents.is_empty() {
    return Vec::new();
  }

  let mut tys: Vec<Type> = Vec::new();

  if spec.container.with.is_none() && spec.container.arbitrary.is_none() {
    match (&input.data, &spec.body) {
      (Data::Struct(data), BodySpec::Struct(field_specs)) => {
        collect_field_types(&data.fields, field_specs, select, &mut tys);
      }
      (Data::Enum(data), BodySpec::Enum(variant_specs)) => {
        for (variant, vattrs) in data.variants.iter().zip(variant_specs) {
          if vattrs.skip || vattrs.with.is_some() || vattrs.arbitrary.is_some() {
            continue;
          }
          collect_field_types(&variant.fields, &vattrs.fields, select, &mut tys);
        }
      }
      _ => {}
    }
  }

  let mut seen = HashSet::new();
  tys
    .into_iter()
    .filter(|ty| param_idents.iter().any(|p| type_uses_param(ty, p)))
    .filter(|ty| seen.insert(quote!(#ty).to_string()))
    .collect()
}

fn collect_field_types(
  fields: &Fields,
  field_specs: &[FieldSpec],
  select: fn(&FieldSpec) -> bool,
  out: &mut Vec<Type>,
) {
  for (field, attrs) in fields.iter().zip(field_specs) {
    if select(attrs) {
      out.push(field.ty.clone());
    }
  }
}

fn type_uses_param(ty: &Type, ident: &Ident) -> bool {
  fn tokens_contain_ident(tokens: TokenStream2, ident: &Ident) -> bool {
    use proc_macro2::TokenTree;
    tokens.into_iter().any(|tt| match tt {
      TokenTree::Ident(i) => &i == ident,
      TokenTree::Group(g) => tokens_contain_ident(g.stream(), ident),
      _ => false,
    })
  }
  tokens_contain_ident(quote!(#ty), ident)
}

/// How a single field is generated by `arbitrary`.
fn field_arbitrary_expr(attrs: &FieldSpec, g: &Ident, qc: &Path) -> TokenStream2 {
  if let Some(with) = &attrs.with {
    quote!(#with::arbitrary(#g))
  } else if let Some(arb) = &attrs.arbitrary {
    quote!(#arb(#g))
  } else if attrs.default {
    quote!(::core::default::Default::default())
  } else {
    quote!(#qc::Arbitrary::arbitrary(#g))
  }
}

/// Whether a field participates in shrinking.
fn field_is_shrinkable(attrs: &FieldSpec) -> bool {
  if attrs.default {
    return false;
  }
  if attrs.arbitrary.is_some() && attrs.shrink.is_none() {
    return false;
  }
  true
}

/// The per-field shrink iterator expression.
fn field_shrink_iter(attrs: &FieldSpec, access: &TokenStream2, qc: &Path) -> TokenStream2 {
  if let Some(with) = &attrs.with {
    quote!(#with::shrink(#access))
  } else if let Some(shrink) = &attrs.shrink {
    quote!(#shrink(#access))
  } else {
    quote!(#qc::Arbitrary::shrink(#access))
  }
}

/// Generate the `arbitrary` + `shrink` bodies for a struct.
#[allow(clippy::too_many_arguments)]
fn struct_bodies(
  name: &Ident,
  fields: &Fields,
  field_attrs: &[FieldSpec],
  container: &ContainerSpec,
  g: &Ident,
  hyg: &Hygiene,
  box_ty: &Path,
  qc: &Path,
) -> (TokenStream2, TokenStream2) {
  let arbitrary = if let Some(with) = &container.with {
    quote!(#with::arbitrary(#g))
  } else if let Some(arb) = &container.arbitrary {
    quote!(#arb(#g))
  } else {
    let ctor = build_ctor(quote!(#name), fields, field_attrs, g, qc);
    quote!(#ctor)
  };

  let shrink = if let Some(with) = &container.with {
    quote!(#with::shrink(self))
  } else if let Some(shrink) = &container.shrink {
    quote!(#shrink(self))
  } else if container.arbitrary.is_some() {
    empty_iter(box_ty)
  } else {
    struct_shrink(fields, field_attrs, hyg, box_ty, qc)
  };

  (arbitrary, shrink)
}

/// Generate the `arbitrary` + `shrink` bodies for an enum.
#[allow(clippy::too_many_arguments)]
fn enum_bodies(
  name: &Ident,
  data: &DataEnum,
  variant_specs: &[VariantSpec],
  container: &ContainerSpec,
  g: &Ident,
  hyg: &Hygiene,
  box_ty: &Path,
  qc: &Path,
) -> syn::Result<(TokenStream2, TokenStream2)> {
  let arbitrary = if let Some(with) = &container.with {
    quote!(#with::arbitrary(#g))
  } else if let Some(arb) = &container.arbitrary {
    quote!(#arb(#g))
  } else {
    enum_arbitrary(name, data, variant_specs, g, qc)?
  };

  let shrink = if let Some(with) = &container.with {
    quote!(#with::shrink(self))
  } else if let Some(shrink) = &container.shrink {
    quote!(#shrink(self))
  } else if container.arbitrary.is_some() {
    empty_iter(box_ty)
  } else {
    enum_shrink(name, data, variant_specs, hyg, box_ty, qc)
  };

  Ok((arbitrary, shrink))
}

fn build_ctor(
  path: TokenStream2,
  fields: &Fields,
  field_attrs: &[FieldSpec],
  g: &Ident,
  qc: &Path,
) -> TokenStream2 {
  match fields {
    Fields::Named(named) => {
      let inits = named.named.iter().zip(field_attrs).map(|(f, attrs)| {
        let ident = f.ident.as_ref().expect("named field has ident");
        let expr = field_arbitrary_expr(attrs, g, qc);
        quote!(#ident: #expr)
      });
      quote!(#path { #(#inits),* })
    }
    Fields::Unnamed(unnamed) => {
      let inits = unnamed.unnamed.iter().zip(field_attrs).map(|(_, attrs)| {
        let expr = field_arbitrary_expr(attrs, g, qc);
        quote!(#expr)
      });
      quote!(#path ( #(#inits),* ))
    }
    Fields::Unit => quote!(#path),
  }
}

fn struct_shrink(
  fields: &Fields,
  field_attrs: &[FieldSpec],
  hyg: &Hygiene,
  box_ty: &Path,
  qc: &Path,
) -> TokenStream2 {
  let chain = hyg.ident("__quickcheck_chain");
  let base = hyg.ident("__quickcheck_base");
  let out = hyg.ident("__quickcheck_out");
  let v = hyg.ident("__quickcheck_v");
  let mut clauses = Vec::new();

  for (member, attrs) in members(fields).zip(field_attrs) {
    if !field_is_shrinkable(attrs) {
      continue;
    }
    let access = quote!(&self.#member);
    let iter = field_shrink_iter(attrs, &access, qc);
    clauses.push(quote! {
      {
        let #base = ::core::clone::Clone::clone(self);
        #chain = #box_ty::new(#chain.chain(
          (#iter).map(move |#v| {
            let mut #out = ::core::clone::Clone::clone(&#base);
            #out.#member = #v;
            #out
          })
        ));
      }
    });
  }

  if clauses.is_empty() {
    return empty_iter(box_ty);
  }

  quote! {
    let mut #chain: #box_ty<dyn ::core::iter::Iterator<Item = Self>> =
      #box_ty::new(::core::iter::empty());
    #(#clauses)*
    #chain
  }
}

fn members(fields: &Fields) -> impl Iterator<Item = syn::Member> + '_ {
  fields.iter().enumerate().map(|(i, f)| match &f.ident {
    Some(ident) => syn::Member::Named(ident.clone()),
    None => syn::Member::Unnamed(syn::Index::from(i)),
  })
}

fn enum_arbitrary(
  name: &Ident,
  data: &DataEnum,
  variant_specs: &[VariantSpec],
  g: &Ident,
  qc: &Path,
) -> syn::Result<TokenStream2> {
  let mut indices = Vec::new();
  let mut arms = Vec::new();
  let mut all_skipped_span: Option<Span> = None;

  for (variant, vattrs) in data.variants.iter().zip(variant_specs) {
    if vattrs.skip {
      if all_skipped_span.is_none() {
        all_skipped_span = Some(variant.ident.span());
      }
      continue;
    }

    let arm_index = indices.len();
    indices.push(arm_index);

    let vname = &variant.ident;
    let path = quote!(#name::#vname);

    let build = if let Some(with) = &vattrs.with {
      quote!(#with::arbitrary(#g))
    } else if let Some(arb) = &vattrs.arbitrary {
      quote!(#arb(#g))
    } else {
      build_ctor(path, &variant.fields, &vattrs.fields, g, qc)
    };

    let lit = syn::Index::from(arm_index);
    arms.push(quote!(#lit => #build,));
  }

  if indices.is_empty() {
    let span = all_skipped_span.unwrap_or_else(|| name.span());
    return Err(Error::new(
      span,
      "all enum variants are `#[quickcheck(skip)]`; `arbitrary` cannot pick a variant",
    ));
  }

  let index_lits = indices.iter().map(|i| syn::Index::from(*i));

  Ok(quote! {
    match *#g.choose(&[#(#index_lits),*]).unwrap() {
      #(#arms)*
      _ => unreachable!(),
    }
  })
}

fn enum_shrink(
  name: &Ident,
  data: &DataEnum,
  variant_specs: &[VariantSpec],
  hyg: &Hygiene,
  box_ty: &Path,
  qc: &Path,
) -> TokenStream2 {
  let empty = empty_iter(box_ty);
  let mut arms = Vec::new();

  for (variant, vattrs) in data.variants.iter().zip(variant_specs) {
    let vname = &variant.ident;

    let arm = if vattrs.skip {
      let pattern = variant_wildcard_pattern(name, vname, &variant.fields);
      quote!(#pattern => { #empty } , )
    } else if let Some(with) = &vattrs.with {
      let pattern = variant_wildcard_pattern(name, vname, &variant.fields);
      quote!(#pattern => { #with::shrink(self) } , )
    } else if let Some(shrink) = &vattrs.shrink {
      let pattern = variant_wildcard_pattern(name, vname, &variant.fields);
      quote!(#pattern => { #shrink(self) } , )
    } else if vattrs.arbitrary.is_some() {
      let pattern = variant_wildcard_pattern(name, vname, &variant.fields);
      quote!(#pattern => { #empty } , )
    } else {
      let (pattern, body) = variant_shrink(
        name,
        vname,
        &variant.fields,
        &vattrs.fields,
        hyg,
        box_ty,
        qc,
      );
      quote!(#pattern => { #body } , )
    };

    arms.push(arm);
  }

  if arms.is_empty() {
    return empty_iter(box_ty);
  }

  quote! {
    match self {
      #(#arms)*
    }
  }
}

fn variant_wildcard_pattern(name: &Ident, vname: &Ident, fields: &Fields) -> TokenStream2 {
  match fields {
    Fields::Named(_) => quote!(#name::#vname { .. }),
    Fields::Unnamed(_) => quote!(#name::#vname ( .. )),
    Fields::Unit => quote!(#name::#vname),
  }
}

fn variant_shrink(
  name: &Ident,
  vname: &Ident,
  fields: &Fields,
  field_attrs: &[FieldSpec],
  hyg: &Hygiene,
  box_ty: &Path,
  qc: &Path,
) -> (TokenStream2, TokenStream2) {
  let shrinkable: Vec<usize> = field_attrs
    .iter()
    .enumerate()
    .filter(|(_, a)| field_is_shrinkable(a))
    .map(|(i, _)| i)
    .collect();

  if matches!(fields, Fields::Unit) || shrinkable.is_empty() {
    return (
      variant_wildcard_pattern(name, vname, fields),
      empty_iter(box_ty),
    );
  }

  let chain = hyg.ident("__quickcheck_chain");
  let base = hyg.ident("__quickcheck_base");
  let out = hyg.ident("__quickcheck_out");
  let v = hyg.ident("__quickcheck_v");
  let slot = hyg.ident("__quickcheck_slot");

  let bindings: Vec<(usize, Ident)> = shrinkable
    .iter()
    .map(|&i| (i, hyg.ident(&format!("__quickcheck_field{i}"))))
    .collect();

  let outer_pattern = variant_bind_pattern(name, vname, fields, &bindings);
  let field_count = fields.len();

  let mut clauses = Vec::new();
  for (i, binding) in &bindings {
    let iter = field_shrink_iter(&field_attrs[*i], &quote!(#binding), qc);
    let slot_pattern = variant_slot_pattern(name, vname, fields, *i, field_count, &slot);
    clauses.push(quote! {
      {
        let #base = ::core::clone::Clone::clone(self);
        #chain = #box_ty::new(#chain.chain(
          (#iter).map(move |#v| {
            let mut #out = ::core::clone::Clone::clone(&#base);
            // `out` is always this variant, but a `match` (not `if let`) keeps
            // this warning-free for single-variant enums, where an `if let`
            // would be irrefutable. The wildcard is unreachable only for
            // single-variant enums, hence the `allow`.
            match &mut #out {
              #slot_pattern => *#slot = #v,
              #[allow(unreachable_patterns)]
              _ => {}
            }
            #out
          })
        ));
      }
    });
  }

  let body = quote! {
    let mut #chain: #box_ty<dyn ::core::iter::Iterator<Item = Self>> =
      #box_ty::new(::core::iter::empty());
    #(#clauses)*
    #chain
  };

  (outer_pattern, body)
}

fn variant_bind_pattern(
  name: &Ident,
  vname: &Ident,
  fields: &Fields,
  bindings: &[(usize, Ident)],
) -> TokenStream2 {
  match fields {
    Fields::Named(named) => {
      let binds = named.named.iter().enumerate().filter_map(|(i, f)| {
        bindings.iter().find(|(bi, _)| *bi == i).map(|(_, ident)| {
          let fname = f.ident.as_ref().expect("named field has ident");
          quote!(#fname: #ident)
        })
      });
      quote!(#name::#vname { #(#binds,)* .. })
    }
    Fields::Unnamed(unnamed) => {
      let elems =
        (0..unnamed.unnamed.len()).map(|i| match bindings.iter().find(|(bi, _)| *bi == i) {
          Some((_, ident)) => quote!(#ident),
          None => quote!(_),
        });
      quote!(#name::#vname ( #(#elems),* ))
    }
    Fields::Unit => unreachable!(),
  }
}

fn variant_slot_pattern(
  name: &Ident,
  vname: &Ident,
  fields: &Fields,
  index: usize,
  field_count: usize,
  slot: &Ident,
) -> TokenStream2 {
  match fields {
    Fields::Named(named) => {
      let fname = named.named[index]
        .ident
        .as_ref()
        .expect("named field has ident");
      quote!(#name::#vname { #fname: #slot, .. })
    }
    Fields::Unnamed(_) => {
      let elems = (0..field_count).map(|i| if i == index { quote!(#slot) } else { quote!(_) });
      quote!(#name::#vname ( #(#elems),* ))
    }
    Fields::Unit => unreachable!(),
  }
}

fn empty_iter(box_ty: &Path) -> TokenStream2 {
  quote!(#box_ty::new(::core::iter::empty()))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn callable_without_proc_macro_like_build_script() {
    let input: DeriveInput = syn::parse_quote!(
      struct Point {
        x: i32,
        y: i32,
      }
    );
    let spec = DeriveSpec {
      container: ContainerSpec::default(),
      body: BodySpec::Struct(vec![FieldSpec::default(), FieldSpec::default()]),
    };
    let tokens = expand_derive(&input, &spec, Some(BoxDefault::Std)).unwrap();
    let text = tokens.to_string();
    assert!(
      text.contains("impl :: quickcheck :: Arbitrary for Point"),
      "{text}"
    );
    assert!(
      !text.contains("fuzzor") && !text.contains("quickcheck_richderive"),
      "{text}"
    );
  }
}
