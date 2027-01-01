//! Helpers shared across the code emitters.

use std::{cell::RefCell, collections::HashSet};

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::{Error, Generics, Ident, Lifetime, Path, Type, WherePredicate, parse_quote};

use crate::{
  layers::{Collection, Kind, Layer},
  model::{Arg, Body, Item, ItemGroup, Library, Make, Rules, Variant, VariantGroup},
  recursion::{Place, check_end, check_rules},
};

/// A suffix that avoids colliding with any `__fuzzor_*` const or lifetime parameter of `generics`.
pub(crate) fn hygiene_suffix(generics: &Generics) -> String {
  let names = generics
    .const_params()
    .map(|param| param.ident.to_string())
    .chain(
      generics
        .lifetimes()
        .map(|param| param.lifetime.ident.to_string()),
    );
  names
    .filter(|name| name.starts_with("__fuzzor_"))
    .map(|name| name.len())
    .max()
    .map_or_else(String::new, |longest| "_".repeat(longest))
}

pub(crate) fn ident(name: &str, suffix: &str) -> Ident {
  Ident::new(&format!("__fuzzor_{name}{suffix}"), Span::mixed_site())
}

/// Validated per-library view of an [`Item`] before emission.
pub(crate) struct Prepared<'a> {
  pub(crate) group: &'a ItemGroup,
  pub(crate) make: Make,
  pub(crate) from_fields: bool,
  pub(crate) variants: Vec<Vec<Place<'a>>>,
}

impl<'a> Prepared<'a> {
  pub(crate) fn new(item: &'a Item, library: Library) -> syn::Result<Self> {
    let group = item.groups.get(library);
    let variants: Vec<Vec<Place<'_>>> = match &item.body {
      Body::Struct(fields) => vec![Place::all(fields, library)],
      Body::Enum(variants) => variants
        .iter()
        .filter(|variant| !variant.skip && variant.groups.get(library).generate.is_none())
        .map(|variant| Place::all(&variant.fields, library))
        .collect(),
    };
    let make = group.make.clone().or(&item.make);
    let from_fields = group.generate.is_none() && make == Make::Typed;
    let by_function = match &item.body {
      Body::Enum(all) => all
        .iter()
        .any(|variant| !variant.skip && variant.groups.get(library).generate.is_some()),
      Body::Struct(_) => false,
    };
    if from_fields {
      for place in variants.iter().flatten() {
        check_rules(item, library, place)?;
      }
      if !by_function {
        check_end(item, &variants)?;
      }
    }
    Ok(Self {
      group,
      make,
      from_fields,
      variants,
    })
  }
}

pub(crate) fn whole_layer(item: &Item) -> Layer {
  Layer {
    ty: parse_quote!(Self),
    generic: !item.generics.params.is_empty(),
    kind: Kind::Tuple(Vec::new()),
  }
}

pub(crate) fn where_predicates(
  item: &Item,
  library: Library,
  extra: impl IntoIterator<Item = WherePredicate>,
  inferred: &[WherePredicate],
) -> Vec<WherePredicate> {
  let mut predicates: Vec<WherePredicate> = item
    .generics
    .where_clause
    .iter()
    .flat_map(|clause| clause.predicates.iter().cloned())
    .collect();
  let own = &item.groups.get(library).bounds;
  if !own.is_empty() {
    predicates.extend(own.iter().cloned());
  } else if !item.bounds.is_empty() {
    predicates.extend(item.bounds.iter().cloned());
  } else {
    predicates.extend(extra);
    let mut seen = HashSet::new();
    predicates.extend(
      inferred
        .iter()
        .filter(|bound| seen.insert(bound.to_token_stream().to_string()))
        .cloned(),
    );
  }
  predicates
}

pub(crate) fn where_clause(
  item: &Item,
  library: Library,
  extra: impl IntoIterator<Item = WherePredicate>,
  inferred: &[WherePredicate],
) -> TokenStream {
  let predicates = where_predicates(item, library, extra, inferred);
  if predicates.is_empty() {
    TokenStream::new()
  } else {
    quote!(where #(#predicates),*)
  }
}

pub(crate) fn active_variants<'a>(
  item: &'a Item,
  library: Library,
  variants: &'a [Variant],
) -> syn::Result<Vec<(&'a Variant, &'a VariantGroup, Vec<Place<'a>>)>> {
  let made: Vec<_> = variants
    .iter()
    .filter(|variant| !variant.skip)
    .map(|variant| {
      let group = variant.groups.get(library);
      let places = Place::all(&variant.fields, library);
      (variant, group, places)
    })
    .collect();
  if made.is_empty() {
    return Err(Error::new(
      variants
        .first()
        .map_or_else(|| item.name.span(), |variant| variant.name.span()),
      "there is no variant to make: every one is skipped",
    ));
  }
  Ok(made)
}

pub(crate) fn variant_weight(variant: &Variant, group: &VariantGroup) -> TokenStream {
  group
    .weight
    .as_ref()
    .or(variant.weight.as_ref())
    .map_or_else(|| quote!(1), Arg::value)
}

/// Calls a function that the user gave. A path is called as it stands, so that its argument may
/// be a reference to what the field derefs to; for a closure, `helper` says the types.
pub(crate) fn call(
  rt: &TokenStream,
  function: &Arg,
  helper: TokenStream,
  argument: TokenStream,
) -> TokenStream {
  let called = function.function();
  match function {
    Arg::Path(_) => quote!(#called(#argument)),
    Arg::Expr(_) => quote!(#rt::#helper(#argument, #called)),
  }
}

pub(crate) fn attempts(attempts: &Option<Arg>) -> TokenStream {
  attempts.as_ref().map_or_else(|| quote!(100), Arg::value)
}

pub(crate) fn length(rules: &Rules, runtime: &Path) -> TokenStream {
  match &rules.len {
    Some(len) => {
      let len = len.value();
      quote!(::core::option::Option::Some(#runtime::range::ends::<usize>(&(#len))))
    }
    None => quote!(::core::option::Option::None),
  }
}

pub(crate) fn a_char() -> Layer {
  Layer::read(&parse_quote!(::core::primitive::char), &Default::default())
}

pub(crate) fn is_binary_heap(ty: &Type) -> bool {
  match ty {
    Type::Paren(inner) => is_binary_heap(&inner.elem),
    Type::Group(inner) => is_binary_heap(&inner.elem),
    Type::Path(path) if path.qself.is_none() => path
      .path
      .segments
      .last()
      .is_some_and(|segment| segment.ident == "BinaryHeap"),
    _ => false,
  }
}

pub(crate) fn push_bound(
  bounds: &RefCell<Vec<WherePredicate>>,
  ty: &impl ToTokens,
  by: TokenStream,
) {
  bounds.borrow_mut().push(parse_quote!(#ty: #by));
}

pub(crate) fn bound_list(
  bounds: &RefCell<Vec<WherePredicate>>,
  layer: &Layer,
  collection: Collection,
  inner: &Layer,
) {
  if layer.generic && (!collection.native || is_binary_heap(&layer.ty)) {
    let item = &inner.ty;
    push_bound(bounds, &layer.ty, quote!(::core::iter::FromIterator<#item>));
  }
}

pub(crate) fn bound_borrowed_iter(bounds: &RefCell<Vec<WherePredicate>>, ty: &Type, suffix: &str) {
  let lt = Lifetime::new(&format!("'__fuzzor_it{suffix}"), Span::mixed_site());
  bounds
    .borrow_mut()
    .push(parse_quote!(for<#lt> &#lt #ty: ::core::iter::IntoIterator));
}

pub(crate) fn bound_set(
  bounds: &RefCell<Vec<WherePredicate>>,
  layer: &Layer,
  collection: Collection,
  inner: &Layer,
  suffix: &str,
) {
  if layer.generic {
    let item = &inner.ty;
    push_bound(
      bounds,
      &layer.ty,
      quote!(::core::iter::FromIterator<#item> + ::core::iter::Extend<#item>),
    );
    if !collection.native {
      bound_borrowed_iter(bounds, &layer.ty, suffix);
    }
  }
}

pub(crate) fn bound_map(
  bounds: &RefCell<Vec<WherePredicate>>,
  layer: &Layer,
  collection: Collection,
  key: &Layer,
  value: &Layer,
  suffix: &str,
) {
  if layer.generic {
    let (key_ty, value_ty) = (&key.ty, &value.ty);
    push_bound(
      bounds,
      &layer.ty,
      quote!(
        ::core::iter::FromIterator<(#key_ty, #value_ty)>
          + ::core::iter::Extend<(#key_ty, #value_ty)>
      ),
    );
    if !collection.native {
      bound_borrowed_iter(bounds, &layer.ty, suffix);
    }
  }
}

/// Refuses `shrink` and `box` on a library that does not shrink.
pub(crate) fn check_no_shrink(item: &Item, library: Library, name: &str) -> syn::Result<()> {
  let group = item.groups.get(library);
  if let Some(shrink) = &group.shrink {
    return Err(Error::new_spanned(
      shrink.function(),
      format!("`{name}` has no `shrink`"),
    ));
  }
  if let Some(boxed) = &group.boxed {
    return Err(Error::new_spanned(
      boxed,
      format!("`{name}` has no `shrink`, so `box` has no meaning here"),
    ));
  }
  let check_fields = |fields: &crate::model::Fields| -> syn::Result<()> {
    for field in fields.as_slice() {
      if let Some(shrink) = &field.groups.get(library).shrink {
        return Err(Error::new_spanned(
          shrink.function(),
          format!("`{name}` has no `shrink`"),
        ));
      }
    }
    Ok(())
  };
  match &item.body {
    Body::Struct(fields) => check_fields(fields),
    Body::Enum(variants) => {
      for variant in variants {
        if let Some(shrink) = &variant.groups.get(library).shrink {
          return Err(Error::new_spanned(
            shrink.function(),
            format!("`{name}` has no `shrink`"),
          ));
        }
        check_fields(&variant.fields)?;
      }
      Ok(())
    }
  }
}
