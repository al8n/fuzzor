//! How a type that holds itself is taken apart: which fields take a share of the budget, where a
//! value ends, and the constants that find a cycle which nobody named. The same for every library.

use std::collections::HashSet;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::{Error, Expr, ExprLit, ExprRange, Ident, Lit, Member, Type};

use crate::{
  layers::{Kind, Layer, Role, is_phantom_data, is_primitive},
  model::{Arg, Body, By, Field, Fields, Group, Item, Library, Make, Rules},
};

/// A field, with what one library is told laid over what all are told.
pub(crate) struct Place<'a> {
  pub(crate) member: Member,
  pub(crate) layer: &'a Layer,
  pub(crate) rules: Rules,
  pub(crate) generate: Option<&'a Arg>,
  pub(crate) shrink: Option<&'a Arg>,
  /// The field was explicitly marked `recursive`.
  pub(crate) marked: bool,
  /// It is handed a share of the budget.
  pub(crate) takes: bool,
}

impl<'a> Place<'a> {
  pub(crate) fn all(fields: &'a Fields, library: Library) -> Vec<Self> {
    fields
      .members()
      .map(|(member, field)| Self::new(member, field, library))
      .collect()
  }

  fn new(member: Member, field: &'a Field, library: Library) -> Self {
    let Group {
      rules,
      generate,
      shrink,
    } = field.groups.get(library);
    let mut place = Self {
      member,
      layer: &field.layer,
      rules: field.rules.overlaid(rules),
      generate: generate.as_ref(),
      shrink: shrink.as_ref(),
      marked: field.recursive,
      takes: false,
    };
    place.takes = match place.generate {
      Some(_) => field.recursive,
      None => place
        .source_and_rules()
        .is_some_and(|(layer, rules)| layer_is_recursive(layer, rules)),
    };
    place
  }

  /// What is made by its type: the field, or the value that the field is made from, with its
  /// rules.
  fn source_and_rules(&self) -> Option<(&Layer, &Rules)> {
    if self.generate.is_some() {
      return None;
    }
    source_and_rules(&self.rules.make, self.layer, &self.rules)
  }

  fn end(&self) -> End {
    match self.source_and_rules() {
      _ if !self.takes => End::Flat,
      Some((layer, rules)) => End::of(layer, rules),
      None => End::CanBeEmpty,
    }
  }
}

fn source_and_rules<'a>(
  make: &'a Make,
  layer: &'a Layer,
  rules: &'a Rules,
) -> Option<(&'a Layer, &'a Rules)> {
  match make {
    Make::Typed => Some((layer, rules)),
    Make::Default | Make::Always(_) => None,
    Make::Through(through) => through.source.as_ref().map(|(layer, rules)| (layer, rules)),
  }
}

/// Whether `layer` under `rules` holds a leaf that goes round. A leaf with a `range` is a number,
/// whatever its name, so it never goes round.
pub(crate) fn layer_is_recursive(layer: &Layer, rules: &Rules) -> bool {
  match &rules.make {
    Make::Default | Make::Always(_) => return false,
    Make::Through(through) => {
      return through
        .source
        .as_ref()
        .is_some_and(|(source, rules)| layer_is_recursive(source, rules));
    }
    Make::Typed => {}
  }
  let none = Rules::default();
  match &layer.kind {
    Kind::Leaf(leaf) => leaf.role != Role::Plain && rules.range.is_none(),
    Kind::Optional(inner) | Kind::Boxed(_, inner) => layer_is_recursive(inner, rules),
    Kind::List(_, inner) | Kind::Set(_, inner) | Kind::Array(inner) => {
      layer_is_recursive(inner, rules.each.as_deref().unwrap_or(&none))
    }
    Kind::Map(_, key, value) => {
      layer_is_recursive(key, rules.key.as_deref().unwrap_or(&none))
        || layer_is_recursive(value, rules.value.as_deref().unwrap_or(&none))
    }
    Kind::Tuple(parts) => parts.iter().any(|part| layer_is_recursive(part, &none)),
    Kind::Text { .. } => false,
  }
}

/// How a value ends when no budget is left, seen from one type alone.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum End {
  /// Nothing in it goes round.
  Flat,
  /// Everything that goes round can be empty.
  CanBeEmpty,
  /// It must hold a value of another type, which has to end by itself.
  Elsewhere,
  /// It must hold the type itself.
  Never,
}

impl End {
  fn of_all(places: &[Place<'_>]) -> Self {
    places.iter().map(Place::end).max().unwrap_or(Self::Flat)
  }

  fn of(layer: &Layer, rules: &Rules) -> Self {
    if !layer_is_recursive(layer, rules) {
      return Self::Flat;
    }
    let none = Rules::default();
    match &layer.kind {
      Kind::Optional(_) | Kind::List(..) | Kind::Set(..) | Kind::Map(..) => Self::CanBeEmpty,
      Kind::Boxed(_, inner) => Self::of(inner, rules),
      Kind::Array(inner) => Self::of(inner, rules.each.as_deref().unwrap_or(&none)),
      Kind::Tuple(parts) => parts
        .iter()
        .map(|part| Self::of(part, &none))
        .max()
        .unwrap_or(Self::Flat),
      Kind::Leaf(leaf) if leaf.role == Role::Itself => Self::Never,
      Kind::Leaf(_) => Self::Elsewhere,
      Kind::Text { .. } => Self::Flat,
    }
  }
}

/// Refuses a type of which no value could end.
pub(crate) fn check_end(item: &Item, variants: &[Vec<Place<'_>>]) -> syn::Result<()> {
  if variants
    .iter()
    .any(|places| End::of_all(places) < End::Never)
  {
    return Ok(());
  }
  let Some(place) = variants
    .iter()
    .flatten()
    .find(|place| place.end() == End::Never)
  else {
    return Ok(());
  };
  let name = &item.name;
  Err(Error::new_spanned(
    &place.layer.ty,
    match item.body {
      Body::Struct(_) => format!(
        "every `{name}` would hold another `{name}` here, without end; put it in an `Option` or a list"
      ),
      Body::Enum(_) => format!(
        "every variant of `{name}` holds another `{name}`, without end; add one that does not, or put this one in an `Option` or a list"
      ),
    },
  ))
}

/// Refuses words that say nothing about the layers they stand on.
pub(crate) fn check_rules(item: &Item, library: Library, place: &Place<'_>) -> syn::Result<()> {
  if place.generate.is_some() {
    return Ok(());
  }
  let inferred = item.bounds.is_empty() && item.groups.get(library).bounds.is_empty();
  fits(place.layer, &place.rules, inferred)
}

fn refuse<T>(at: &Arg, message: &str) -> syn::Result<T> {
  Err(Error::new_spanned(at.function(), message))
}

pub(crate) fn fits(layer: &Layer, rules: &Rules, inferred: bool) -> syn::Result<()> {
  if let Make::Typed = rules.make {
    return fits_layer(layer, rules, inferred);
  }
  if let Some(arg) = rules.range.as_ref().or(rules.len.as_ref()) {
    return refuse(
      arg,
      "this speaks of a value that is made from another one, or is always the same; to limit the other one, write it inside `from(type = .., ..)`",
    );
  }
  let Make::Through(through) = &rules.make else {
    return Ok(());
  };
  match (&through.source, &through.by) {
    (Some((source, rules)), _) => fits(source, rules, inferred),
    (None, By::Map(function) | By::TryMap { function, .. }) if layer.generic && inferred => refuse(
      function,
      "the type that this function takes is not known here, so no bound can be written for it; write `from(type = .., map = ..)`, or `bound`",
    ),
    (None, _) => Ok(()),
  }
}

fn fits_layer(layer: &Layer, rules: &Rules, inferred: bool) -> syn::Result<()> {
  let none = Rules::default();
  let inside = |rules: &Option<Box<Rules>>, layer: &Layer| {
    fits(layer, rules.as_deref().unwrap_or(&none), inferred)
  };
  let only = |range: bool, len: bool, each: bool, pair: bool| {
    let range_word = rules.range.as_ref().filter(|_| !range);
    let len_word = rules.len.as_ref().filter(|_| !len);
    if let Some(arg) = range_word {
      return refuse(
        arg,
        "`range` speaks of a number or a `char`; for those inside a list, a set, a map or a text write `each(range = ..)`, `key(..)` or `value(..)`",
      );
    }
    if let Some(arg) = len_word {
      return refuse(arg, "`len` speaks of a list, a set, a map or a text");
    }
    let other = match (&rules.each, rules.key.as_ref().or(rules.value.as_ref())) {
      (Some(_), _) if !each => "`each` speaks of what is inside a list, a set, an array or a text",
      (_, Some(_)) if !pair => "`key` and `value` speak of a map",
      _ => return Ok(()),
    };
    Err(Error::new_spanned(&layer.ty, other))
  };
  match &layer.kind {
    Kind::Optional(inner) | Kind::Boxed(_, inner) => fits(inner, rules, inferred),
    Kind::List(collection, inner) | Kind::Set(collection, inner) => {
      only(false, true, true, false)?;
      check_len(layer, collection.fixed, rules)?;
      inside(&rules.each, inner)
    }
    Kind::Map(collection, key, value) => {
      only(false, true, false, true)?;
      check_len(layer, collection.fixed, rules)?;
      inside(&rules.key, key)?;
      inside(&rules.value, value)
    }
    Kind::Tuple(parts) => {
      only(false, false, false, false)?;
      parts
        .iter()
        .try_for_each(|part| fits(part, &none, inferred))
    }
    Kind::Array(inner) => {
      only(false, false, true, false)?;
      inside(&rules.each, inner)
    }
    Kind::Text { fixed, .. } => {
      only(false, true, true, false)?;
      check_len(layer, *fixed, rules)
    }
    Kind::Leaf(_) => only(true, false, false, false),
  }
}

fn check_len(layer: &Layer, fixed: bool, rules: &Rules) -> syn::Result<()> {
  match &rules.len {
    None if fixed => Err(Error::new_spanned(
      &layer.ty,
      "this holds a fixed number of values at most, which a macro cannot read; say how many to make: `len = 0..=N`",
    )),
    Some(len) if layer_is_recursive(layer, rules) && starts_above_zero(len) => refuse(
      len,
      "a list that leads back to its own type has to be able to be empty; let `len` begin at 0",
    ),
    _ => Ok(()),
  }
}

fn starts_above_zero(arg: &Arg) -> bool {
  let Arg::Expr(Expr::Range(ExprRange {
    start: Some(start), ..
  })) = arg
  else {
    return false;
  };
  matches!(&**start, Expr::Lit(ExprLit { lit: Lit::Int(n), .. }) if n.base10_digits() != "0")
}

fn library_marker(library: Library) -> TokenStream {
  match library {
    Library::Quickcheck => quote!(Quickcheck),
    Library::Arbitrary => quote!(Arbitrary),
    Library::Proptest => quote!(Proptest),
    Library::Rand => quote!(Rand),
  }
}

/// Whether `make` draws from a layer that goes round.
pub(crate) fn make_takes(make: &Make) -> bool {
  match make {
    Make::Through(through) => through
      .source
      .as_ref()
      .is_some_and(|(layer, rules)| source_takes(layer, rules)),
    Make::Typed | Make::Default | Make::Always(_) => false,
  }
}

fn source_takes(layer: &Layer, rules: &Rules) -> bool {
  layer_is_recursive(layer, rules)
}

/// The cycle leaf types that a value must hold even when no budget is left.
fn required_types<'a>(places: &'a [Place<'_>]) -> Vec<&'a Type> {
  let mut out = Vec::new();
  for place in places {
    if !place.takes || place.generate.is_some() {
      continue;
    }
    must_hold_make(place.layer, &place.rules, &mut out);
  }
  dedup_types(&mut out);
  out
}

fn dedup_types(types: &mut Vec<&Type>) {
  let mut seen = HashSet::new();
  types.retain(|ty| seen.insert(ty.to_token_stream().to_string()));
}

fn must_hold_make<'a>(layer: &'a Layer, rules: &'a Rules, out: &mut Vec<&'a Type>) {
  match &rules.make {
    Make::Typed => must_hold_layer(layer, Some(rules), out),
    Make::Default | Make::Always(_) => {}
    Make::Through(through) => {
      if let Some((source, rules)) = &through.source {
        must_hold_make(source, rules, out);
      }
    }
  }
}

fn must_hold_layer<'a>(layer: &'a Layer, rules: Option<&'a Rules>, out: &mut Vec<&'a Type>) {
  let range = rules.is_some_and(|rules| rules.range.is_some());
  match &layer.kind {
    Kind::Optional(_) | Kind::List(..) | Kind::Set(..) | Kind::Map(..) | Kind::Text { .. } => {}
    Kind::Boxed(_, inner) => must_hold_layer(inner, rules, out),
    Kind::Array(inner) => must_hold_layer(inner, rules.and_then(|r| r.each.as_deref()), out),
    Kind::Tuple(parts) => {
      for part in parts {
        must_hold_layer(part, None, out);
      }
    }
    Kind::Leaf(leaf) if leaf.role != Role::Plain && !range => out.push(&layer.ty),
    Kind::Leaf(_) => {}
  }
}

fn height_body(req: &[&Type], rt: &syn::Path, marker: &TokenStream) -> TokenStream {
  if req.is_empty() {
    return quote! {
      if __fuzzor_fuel == 0 {
        ::core::option::Option::None
      } else {
        ::core::option::Option::Some(1)
      }
    };
  }
  quote! {
    if __fuzzor_fuel == 0 {
      return ::core::option::Option::None;
    }
    let mut __fuzzor_h: u32 = 0;
    #(
      match #rt::cycle::Probe::<#rt::cycle::#marker, #req>::height(__fuzzor_fuel - 1) {
        ::core::option::Option::Some(__fuzzor_n) => {
          if __fuzzor_n > __fuzzor_h {
            __fuzzor_h = __fuzzor_n;
          }
        }
        ::core::option::Option::None => return ::core::option::Option::None,
      }
    )*
    ::core::option::Option::Some(__fuzzor_h.saturating_add(1))
  }
}

/// A function expression `fn(u32) -> Option<u32>` giving the lowest height of one variant.
pub(crate) fn variant_height(
  item: &Item,
  library: Library,
  places: &[Place<'_>],
  generated: bool,
) -> TokenStream {
  let rt = &item.paths.runtime;
  let marker = library_marker(library);
  let body = if generated {
    height_body(&[], rt, &marker)
  } else {
    let req = required_types(places);
    height_body(&req, rt, &marker)
  };
  quote!(|__fuzzor_fuel: u32| -> ::core::option::Option<u32> { #body })
}

fn item_height(item: &Item, library: Library, rt: &syn::Path, marker: &TokenStream) -> TokenStream {
  let group = item.groups.get(library);
  let make = group.make.clone().or(&item.make);
  if group.generate.is_some() {
    return height_body(&[], rt, marker);
  }
  match &make {
    Make::Default | Make::Always(_) => height_body(&[], rt, marker),
    Make::Through(through) => {
      let mut req = Vec::new();
      if let Some((source, rules)) = &through.source {
        must_hold_make(source, rules, &mut req);
      }
      dedup_types(&mut req);
      height_body(&req, rt, marker)
    }
    Make::Typed => match &item.body {
      Body::Struct(fields) => {
        let places = Place::all(fields, library);
        let req = required_types(&places);
        height_body(&req, rt, marker)
      }
      Body::Enum(variants) => {
        let mut weights = Vec::new();
        let mut heights = Vec::new();
        for variant in variants.iter().filter(|variant| !variant.skip) {
          let vgroup = variant.groups.get(library);
          let weight = vgroup
            .weight
            .as_ref()
            .or(variant.weight.as_ref())
            .map_or_else(|| quote!(1u32), Arg::value);
          let places = Place::all(&variant.fields, library);
          let height = variant_height(item, library, &places, vgroup.generate.is_some());
          weights.push(weight);
          heights.push(height);
        }
        quote! {
          if __fuzzor_fuel == 0 {
            return ::core::option::Option::None;
          }
          let mut __fuzzor_best: ::core::option::Option<u32> = ::core::option::Option::None;
          #(
            if (#weights) != 0 {
              let __fuzzor_v: fn(u32) -> ::core::option::Option<u32> = #heights;
              if let ::core::option::Option::Some(__fuzzor_h) = __fuzzor_v(__fuzzor_fuel) {
                __fuzzor_best = ::core::option::Option::Some(match __fuzzor_best {
                  ::core::option::Option::Some(__fuzzor_cur) if __fuzzor_cur < __fuzzor_h => __fuzzor_cur,
                  _ => __fuzzor_h,
                });
              }
            }
          )*
          __fuzzor_best
        }
      }
    },
  }
}

/// The constants of a type that tell a cycle which nobody named, and the checks of the fields
/// that were named.
///
/// `MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE` asks the same constant of every type that the fields
/// name and that takes no share. Round a cycle it is endless, and the compiler refuses it, with
/// that name and the places of the types.
pub(crate) fn cycle(item: &Item, library: Library, variants: &[Vec<Place<'_>>]) -> Cycle {
  let rt = &item.paths.runtime;
  let marker = library_marker(library);
  let group = item.groups.get(library);
  let make = group.make.clone().or(&item.make);
  let whole = group.generate.is_some() || make != Make::Typed;

  let mut asked: Vec<&Type> = Vec::new();
  let mut named: Vec<TokenStream> = Vec::new();
  if let (None, Make::Through(through)) = (&group.generate, &make) {
    if let Some((source, rules)) = &through.source {
      ask(source, rules, &mut asked);
      if make_takes(&make) {
        named.extend(shares_reach(source, rules, false, rt, &marker));
      }
    }
  }
  if !whole {
    for place in variants.iter().flatten() {
      if let Some((source, rules)) = place.source_and_rules() {
        ask(source, rules, &mut asked);
        if place.takes {
          named.extend(shares_reach(source, rules, place.marked, rt, &marker));
        }
      }
    }
  }
  dedup_types(&mut asked);

  let takes = whole || variants.iter().flatten().any(|place| place.takes);
  let uses_param = !whole
    && variants.iter().flatten().any(|place| {
      !place.takes && place.generate.is_none() && source_uses_param(place.layer, &place.rules)
    });
  let height = item_height(item, library, rt, &marker);
  let name = &item.name;
  let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();
  let plain = item.generics.params.is_empty();
  let checks = if named.is_empty() {
    TokenStream::new()
  } else {
    quote!(#(#rt::cycle::check_share(#named);)*)
  };
  let (beside, inside) = if plain {
    let itself = quote!(#name #ty_generics);
    let beside = replace_self(
      quote! {
        const _: () = {
          let () = <#name as #rt::cycle::Cycle<#rt::cycle::#marker>>::MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE;
          #checks
        };
      },
      name,
      &itself,
    );
    (beside, TokenStream::new())
  } else {
    let inside = quote! {
      const {
        let () = <#name #ty_generics as #rt::cycle::Cycle<#rt::cycle::#marker>>::MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE;
        #checks
      }
    };
    (TokenStream::new(), inside)
  };
  Cycle {
    items: quote! {
      #[allow(unused_imports)]
      use #rt::cycle::Foreign as _;
      #[automatically_derived]
      #[allow(unused_braces, clippy::all)]
      impl #impl_generics #rt::cycle::Cycle<#rt::cycle::#marker> for #name #ty_generics #where_clause {
        const TAKES: bool = #takes;
        const USES_PARAM: bool = #uses_param;
        const MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE: () = {
          #(let () = #rt::cycle::Probe::<#rt::cycle::#marker, #asked>::MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE;)*
        };
        fn height(__fuzzor_fuel: u32) -> ::core::option::Option<u32> {
          #height
        }
      }
      #beside
    },
    inside,
  }
}

pub(crate) struct Cycle {
  /// To stand beside the implementation.
  pub(crate) items: TokenStream,
  /// To stand inside the function that makes a value: what can only be asked when the parameters
  /// are known.
  pub(crate) inside: TokenStream,
}

/// Replaces `Self` with the type's own name and parameters in code written outside an `impl` for
/// the type itself.
///
/// - `Self::X` becomes `<itself>::X` so generic associated paths stay valid in expression and type
///   position.
/// - `Self(..)` and `Self { .. }` (outside return/item type positions such as `-> Self { .. }`)
///   become the bare type name so generic tuple and struct constructors compile cleanly.
pub(crate) fn replace_self(tokens: TokenStream, name: &Ident, itself: &TokenStream) -> TokenStream {
  let mut out = Vec::new();
  let mut iter = tokens.into_iter().peekable();
  let mut prev_dash = false;
  let mut prev_type_ctx = false;
  while let Some(tree) = iter.next() {
    match tree {
      TokenTree::Ident(ident) if ident == "Self" => {
        let mut look = iter.clone();
        let next = look.next();
        let followed_by_path = matches!(
          (&next, look.next()),
          (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b)))
            if a.as_char() == ':' && a.spacing() == Spacing::Joint && b.as_char() == ':'
        );
        let followed_by_tuple = matches!(
          &next,
          Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis
        );
        let followed_by_struct = !prev_type_ctx
          && matches!(
            &next,
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace
          );
        if followed_by_path {
          out.extend(quote!(<#itself>));
        } else if followed_by_tuple || followed_by_struct {
          out.extend(name.to_token_stream());
        } else {
          out.extend(itself.clone());
        }
        prev_dash = false;
        prev_type_ctx = false;
      }
      TokenTree::Group(group) => {
        let mut rebuilt = proc_macro2::Group::new(
          group.delimiter(),
          replace_self(group.stream(), name, itself),
        );
        rebuilt.set_span(group.span());
        out.push(TokenTree::Group(rebuilt));
        prev_dash = false;
        prev_type_ctx = false;
      }
      TokenTree::Punct(punct) => {
        let is_arrow = prev_dash && punct.as_char() == '>';
        prev_dash = punct.as_char() == '-' && punct.spacing() == Spacing::Joint;
        prev_type_ctx = is_arrow;
        out.push(TokenTree::Punct(punct));
      }
      TokenTree::Ident(ident) => {
        prev_dash = false;
        prev_type_ctx = matches!(
          ident.to_string().as_str(),
          "for" | "impl" | "trait" | "type" | "struct" | "enum" | "union"
        );
        out.push(TokenTree::Ident(ident));
      }
      other => {
        prev_dash = false;
        prev_type_ctx = false;
        out.push(other);
      }
    }
  }
  out.into_iter().collect()
}

/// The types that no share is handed to.
fn ask<'a>(layer: &'a Layer, rules: &'a Rules, out: &mut Vec<&'a Type>) {
  fn visit<'a>(layer: &'a Layer, rules: Option<&'a Rules>, out: &mut Vec<&'a Type>) {
    if let Some(rules) = rules {
      match &rules.make {
        Make::Default | Make::Always(_) => return,
        Make::Through(through) => {
          if let Some((source, rules)) = &through.source {
            visit(source, Some(rules), out);
          }
          return;
        }
        Make::Typed => {}
      }
    }
    match &layer.kind {
      Kind::Leaf(leaf) => {
        if leaf.role == Role::Plain && rules.is_none_or(|r| r.range.is_none()) {
          out.push(&layer.ty);
          out.extend(&leaf.arguments);
        }
      }
      Kind::Optional(inner) | Kind::Boxed(_, inner) => visit(inner, rules, out),
      Kind::List(_, inner) | Kind::Set(_, inner) | Kind::Array(inner) => {
        visit(inner, rules.and_then(|r| r.each.as_deref()), out);
      }
      Kind::Map(_, key, value) => {
        visit(key, rules.and_then(|r| r.key.as_deref()), out);
        visit(value, rules.and_then(|r| r.value.as_deref()), out);
      }
      Kind::Tuple(parts) => {
        for part in parts {
          visit(part, None, out);
        }
      }
      Kind::Text { .. } => {}
    }
  }
  visit(layer, Some(rules), out);
  out.retain(|ty| !is_primitive(ty) && !is_phantom_data(ty));
}

/// Whether a generated source mentions a type parameter outside `PhantomData`.
fn source_uses_param(layer: &Layer, rules: &Rules) -> bool {
  match &rules.make {
    Make::Default | Make::Always(_) => false,
    Make::Through(through) => through
      .source
      .as_ref()
      .is_some_and(|(source, rules)| source_uses_param(source, rules)),
    Make::Typed => layer
      .leaves()
      .iter()
      .any(|(leaf_layer, leaf)| !is_phantom_data(&leaf_layer.ty) && !leaf.parameters.is_empty()),
  }
}

/// Whether one of the leaves that are handed a share passes it on. `None`: one is the type itself.
fn shares_reach(
  layer: &Layer,
  rules: &Rules,
  marked: bool,
  rt: &syn::Path,
  marker: &TokenStream,
) -> Option<TokenStream> {
  fn collect<'a>(
    layer: &'a Layer,
    rules: Option<&'a Rules>,
    itself: &mut bool,
    cycles: &mut Vec<&'a Type>,
  ) {
    if let Some(rules) = rules {
      match &rules.make {
        Make::Default | Make::Always(_) => return,
        Make::Through(through) => {
          if let Some((source, rules)) = &through.source {
            collect(source, Some(rules), itself, cycles);
          }
          return;
        }
        Make::Typed => {}
      }
    }
    match &layer.kind {
      Kind::Leaf(leaf) => {
        if rules.is_some_and(|r| r.range.is_some()) {
          return;
        }
        match leaf.role {
          Role::Itself => *itself = true,
          Role::Cycle => cycles.push(&layer.ty),
          Role::Plain => {}
        }
      }
      Kind::Optional(inner) | Kind::Boxed(_, inner) => collect(inner, rules, itself, cycles),
      Kind::List(_, inner) | Kind::Set(_, inner) | Kind::Array(inner) => {
        collect(inner, rules.and_then(|r| r.each.as_deref()), itself, cycles);
      }
      Kind::Map(_, key, value) => {
        collect(key, rules.and_then(|r| r.key.as_deref()), itself, cycles);
        collect(
          value,
          rules.and_then(|r| r.value.as_deref()),
          itself,
          cycles,
        );
      }
      Kind::Tuple(parts) => {
        for part in parts {
          collect(part, None, itself, cycles);
        }
      }
      Kind::Text { .. } => {}
    }
  }
  let mut itself = false;
  let mut cycles = Vec::new();
  collect(layer, Some(rules), &mut itself, &mut cycles);
  if itself || cycles.is_empty() {
    return None;
  }
  let takers = cycles.into_iter().map(|ty| {
    if marked {
      quote!(#rt::cycle::Probe::<#rt::cycle::#marker, #ty>::TAKES)
    } else {
      quote!(!#rt::cycle::Probe::<#rt::cycle::#marker, #ty>::USES_PARAM || #rt::cycle::Probe::<#rt::cycle::#marker, #ty>::TAKES)
    }
  });
  Some(quote!(#(#takers)||*))
}
