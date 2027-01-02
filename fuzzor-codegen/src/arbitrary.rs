//! Writes `arbitrary::Arbitrary`.

use std::cell::RefCell;

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote};
use syn::{
  GenericParam, Ident, Lifetime, LifetimeParam, LitStr, Path, Type, WherePredicate, parse_quote,
};

use crate::{
  emit::{
    Prepared, a_char, active_variants, attempts, bound_list, bound_map, bound_set, call,
    check_no_shrink, hygiene_suffix, ident, length, push_bound, variant_weight, where_predicates,
    whole_layer,
  },
  layers::{Kind, Layer, Pointer, Role, is_phantom_data},
  model::{Arg, Body, By, Item, Library, Make, Rules, Through},
  recursion::{Place, cycle, fits, layer_is_recursive, make_takes, variant_height},
};

const LIBRARY: Library = Library::Arbitrary;

/// Writes the implementation of `arbitrary::Arbitrary` for a type.
///
/// Each recursive field reads from its own slice of the remaining octets (`left / (n - k + 2)`),
/// so every value ends whatever the input, except across a cycle inside a type that is not read
/// (such as `Result<_, Box<Self>>`). `size_hint` and `try_size_hint` do not recurse.
///
/// # Errors
///
/// If no variant can be made, if a value could not end, or if a word stands on a type or library
/// that it does not speak of.
pub fn expand(item: &Item) -> syn::Result<TokenStream> {
  Emitter::new(item).expand()
}

struct Emitter<'a> {
  item: &'a Item,
  arb: &'a Path,
  rt: TokenStream,
  suffix: String,
  lt: Lifetime,
  unify: Vec<Lifetime>,
  u: Ident,
  p: Ident,
  depth: Ident,
  recursive: bool,
  bounds: RefCell<Vec<WherePredicate>>,
}

impl<'a> Emitter<'a> {
  fn new(item: &'a Item) -> Self {
    let suffix = hygiene_suffix(&item.generics);
    let item_lifetimes: Vec<Lifetime> = item
      .generics
      .lifetimes()
      .map(|param| param.lifetime.clone())
      .collect();
    let fresh = || Lifetime::new(&format!("'__fuzzor_a{suffix}"), Span::mixed_site());
    let (lt, unify) = match item_lifetimes.as_slice() {
      [] => (fresh(), Vec::new()),
      [only] => (only.clone(), Vec::new()),
      many => (fresh(), many.to_vec()),
    };
    let runtime = &item.paths.runtime;
    Self {
      item,
      arb: &item.paths.libraries.arbitrary,
      rt: quote!(#runtime::arbitrary),
      lt,
      unify,
      u: ident("u", &suffix),
      p: ident("p", &suffix),
      depth: ident("depth", &suffix),
      recursive: false,
      suffix,
      bounds: RefCell::default(),
    }
  }

  fn expand(mut self) -> syn::Result<TokenStream> {
    check_no_shrink(self.item, LIBRARY, "arbitrary")?;
    let Prepared {
      group,
      make,
      variants,
      ..
    } = Prepared::new(self.item, LIBRARY)?;
    self.recursive = group.generate.is_none()
      && match &make {
        Make::Typed => variants.iter().flatten().any(|place| place.takes),
        other => make_takes(other),
      };
    let Self {
      item,
      arb,
      rt,
      lt,
      u,
      depth,
      ..
    } = &self;

    let arbitrary = match (&group.generate, &make) {
      (Some(function), _) => self.call(function, quote!(make), quote!(#u)),
      (None, Make::Typed) => self.by_fields()?,
      (None, make) => {
        let itself = whole_layer(item);
        let rules = Rules {
          make: make.clone(),
          ..Rules::default()
        };
        fits(
          &itself,
          &rules,
          item.bounds.is_empty() && group.bounds.is_empty(),
        )?;
        let shared = make_takes(make);
        let value = self.make(&itself, &rules, shared);
        if shared {
          quote!({
            let mut #u = #rt::part(#u, 0usize)?;
            let #u = &mut #u;
            #value
          })
        } else {
          value
        }
      }
    };

    let hint = match (&group.generate, &make) {
      (Some(_), _) => open_hint(),
      (None, Make::Typed) => self.hint_by_fields()?,
      (None, Make::Default | Make::Always(_)) => zero_hint(),
      (None, Make::Through(through)) if !make_takes(&make) => {
        self.hint_through(through, self.recursive)
      }
      (None, Make::Through(_)) => open_hint(),
    };

    let cycle = cycle(item, LIBRARY, &variants);
    let items = &cycle.items;
    let inside = self.maybe_unify(cycle.inside);
    let arbitrary = self.maybe_unify(arbitrary);
    let hint = self.maybe_unify(hint);

    let name = &item.name;
    let (impl_generics, ty_generics, extra_bounds) = self.split_generics();
    let predicates = where_predicates(item, LIBRARY, extra_bounds, &self.bounds.borrow());
    let where_clause = if predicates.is_empty() {
      TokenStream::new()
    } else {
      self.maybe_unify(quote!(where #(#predicates),*))
    };

    Ok(quote! {
      const _: () = {
        #items
        #[automatically_derived]
        #[allow(unused_braces, unused_parens, clippy::all)]
        impl #impl_generics #arb::Arbitrary<#lt> for #name #ty_generics #where_clause {
          fn arbitrary(#u: &mut #arb::Unstructured<#lt>) -> #arb::Result<Self> {
            #inside
            #arbitrary
          }

          #[inline]
          fn size_hint(#depth: usize) -> (usize, ::core::option::Option<usize>) {
            <Self as #arb::Arbitrary<#lt>>::try_size_hint(#depth).unwrap_or_default()
          }

          #[inline]
          fn try_size_hint(
            #depth: usize,
          ) -> ::core::result::Result<
            (usize, ::core::option::Option<usize>),
            #arb::MaxRecursionReached,
          > {
            #arb::size_hint::try_recursion_guard(#depth, |#depth| {
              let _ = #depth;
              ::core::result::Result::Ok(#hint)
            })
          }
        }
      };
    })
  }

  fn split_generics(&self) -> (TokenStream, TokenStream, Vec<WherePredicate>) {
    let (item, lt) = (self.item, &self.lt);
    let (_, ty_g, _) = item.generics.split_for_impl();
    if self.unify.is_empty() {
      if item.generics.lifetimes().next().is_some() {
        let (impl_g, _, _) = item.generics.split_for_impl();
        return (impl_g.to_token_stream(), ty_g.to_token_stream(), Vec::new());
      }
      let mut generics = item.generics.clone();
      generics
        .params
        .insert(0, GenericParam::Lifetime(LifetimeParam::new(lt.clone())));
      let (impl_g, _, _) = generics.split_for_impl();
      return (impl_g.to_token_stream(), ty_g.to_token_stream(), Vec::new());
    }
    let mut generics = item.generics.clone();
    let mut extra = Vec::new();
    let mut kept = syn::punctuated::Punctuated::new();
    kept.push(GenericParam::Lifetime(LifetimeParam::new(lt.clone())));
    for param in generics.params {
      if let GenericParam::Lifetime(lt_param) = param {
        if !lt_param.bounds.is_empty() {
          let bounds = &lt_param.bounds;
          extra.push(parse_quote!(#lt: #bounds));
        }
      } else {
        kept.push(param);
      }
    }
    generics.params = kept;
    let (impl_g, _, _) = generics.split_for_impl();
    (
      self.maybe_unify(impl_g.to_token_stream()),
      self.maybe_unify(ty_g.to_token_stream()),
      extra,
    )
  }

  fn maybe_unify(&self, tokens: TokenStream) -> TokenStream {
    if self.unify.is_empty() {
      tokens
    } else {
      replace_lifetimes(tokens, &self.unify, &self.lt)
    }
  }

  fn bound(&self, ty: &impl ToTokens, by: TokenStream) {
    push_bound(&self.bounds, ty, by);
  }

  fn call(&self, function: &Arg, helper: TokenStream, argument: TokenStream) -> TokenStream {
    call(&self.rt, function, helper, argument)
  }

  // Making a value.

  fn by_fields(&self) -> syn::Result<TokenStream> {
    let variants = match &self.item.body {
      Body::Struct(fields) => {
        return Ok(self.construct(quote!(Self), &Place::all(fields, LIBRARY)));
      }
      Body::Enum(variants) => variants,
    };
    let (u, rt) = (&self.u, &self.rt);
    let made = active_variants(self.item, LIBRARY, variants)?;
    let mut choices = Vec::new();
    let mut arms = Vec::new();
    for (index, (variant, group, places)) in made.iter().enumerate() {
      let weight = variant_weight(variant, group);
      let height = variant_height(self.item, LIBRARY, places, group.generate.is_some());
      choices.push(quote!((#weight, #height)));
      let name = &variant.name;
      let value = match &group.generate {
        Some(function) => self.call(function, quote!(make), quote!(#u)),
        None => self.construct(quote!(Self::#name), places),
      };
      arms.push(quote!(#index => #value,));
    }
    let type_name = LitStr::new(&self.item.name.to_string(), Span::call_site());
    Ok(quote! {
      match #rt::pick(#u, #type_name, &[#(#choices),*])? {
        #(#arms)*
        _ => ::core::unreachable!(),
      }
    })
  }

  fn construct(&self, path: TokenStream, places: &[Place<'_>]) -> TokenStream {
    let (u, p, rt) = (&self.u, &self.p, &self.rt);
    let total_takes = places.iter().filter(|place| place.takes).count();
    let (mut cuts, mut values) = (Vec::new(), Vec::new());
    for place in places {
      let member = &place.member;
      let value = if place.takes {
        let index = cuts.len();
        let following = total_takes - 1 - index;
        let part = format_ident!("{p}{index}", span = p.span());
        cuts.push(quote!(let mut #part = #rt::part(#u, #following)?;));
        match place.generate {
          Some(function) => self.call(function, quote!(make), quote!(&mut #part)),
          None => {
            let expr = self.make(place.layer, &place.rules, true);
            quote!({ let #u = &mut #part; #expr })
          }
        }
      } else {
        match place.generate {
          Some(function) => self.call(function, quote!(make), quote!(#u)),
          None => self.make(place.layer, &place.rules, false),
        }
      };
      values.push(quote!(#member: (#value)?));
    }
    let value = quote!(::core::result::Result::Ok(#path { #(#values),* }));
    if cuts.is_empty() {
      value
    } else {
      quote!({ #(#cuts)* #value })
    }
  }

  /// An expression of type `arbitrary::Result<layer.ty>`.
  fn make(&self, layer: &Layer, rules: &Rules, shared: bool) -> TokenStream {
    let ty = &layer.ty;
    match &rules.make {
      Make::Typed => self.layer(layer, rules, shared),
      Make::Default => {
        if layer.generic {
          self.bound(ty, quote!(::core::default::Default));
        }
        quote!(::core::result::Result::Ok(<#ty as ::core::default::Default>::default()))
      }
      Make::Always(value) => {
        let value = value.value();
        quote!(::core::result::Result::Ok(#value))
      }
      Make::Through(through) => self.through(ty, through, shared),
    }
  }

  fn through(&self, ty: &Type, through: &Through, shared: bool) -> TokenStream {
    let (u, arb, lt, rt) = (&self.u, self.arb, &self.lt, &self.rt);
    let spare = self.recursive && !shared;
    let (source, source_ty) = match &through.source {
      Some((source, rules)) => {
        let value = self.make(source, rules, shared);
        let sty = &source.ty;
        (
          quote!(|#u: &mut #arb::Unstructured<#lt>| -> #arb::Result<#sty> { #value }),
          quote!(#sty),
        )
      }
      None if spare && matches!(through.by, By::From | By::Map(_)) => {
        (quote!(#rt::leaf), quote!(_))
      }
      None => (quote!(<_ as #arb::Arbitrary<#lt>>::arbitrary), quote!(_)),
    };
    match &through.by {
      By::From => {
        quote!(#rt::through(#u, #source, <#ty as ::core::convert::From<#source_ty>>::from))
      }
      By::Map(function) => {
        let function = function.function();
        quote!(#rt::through(#u, #source, #function))
      }
      By::TryFrom { attempts: n } => {
        let n = attempts(n);
        quote! {
          #rt::try_through(#u, #n, #spare, #source, <#ty as ::core::convert::TryFrom<#source_ty>>::try_from)
        }
      }
      By::TryMap {
        function,
        attempts: n,
      } => {
        let (n, function) = (attempts(n), function.function());
        quote!(#rt::try_through(#u, #n, #spare, #source, #function))
      }
    }
  }

  fn arbitrary(&self, layer: &Layer) -> TokenStream {
    let (ty, u, arb, lt, rt) = (&layer.ty, &self.u, self.arb, &self.lt, &self.rt);
    if layer.generic {
      self.bound(ty, quote!(#arb::Arbitrary<#lt>));
    }
    if self.recursive {
      quote!(#rt::leaf::<#ty>(#u))
    } else {
      quote!(<#ty as #arb::Arbitrary<#lt>>::arbitrary(#u))
    }
  }

  fn layer(&self, layer: &Layer, rules: &Rules, shared: bool) -> TokenStream {
    let (u, arb, lt, rt) = (&self.u, self.arb, &self.lt, &self.rt);
    if !layer_is_recursive(layer, rules) {
      if shared {
        return self.layer(layer, rules, false);
      }
      if rules.is_empty() && known(layer) {
        return self.arbitrary(layer);
      }
    }
    let none = Rules::default();
    let each = rules.each.as_deref().unwrap_or(&none);
    let len = length(rules, &self.item.paths.runtime);
    let depth = &self.depth;
    let least = |hint: TokenStream| {
      quote!(#rt::least(|#depth| {
        let _ = #depth;
        ::core::result::Result::Ok(#hint)
      }))
    };
    let inside = |value: TokenStream| quote!(|#u: &mut #arb::Unstructured<#lt>| #value);
    match &layer.kind {
      Kind::Optional(inner) => {
        let inner = inside(self.make(inner, rules, shared));
        quote!(#rt::optional(#u, #shared, #inner))
      }
      Kind::Boxed(_, inner) => {
        let (ty, inner_ty) = (&layer.ty, &inner.ty);
        let inner = self.make(inner, rules, shared);
        quote!(::core::result::Result::Ok(<#ty as ::core::convert::From<#inner_ty>>::from((#inner)?)))
      }
      Kind::List(collection, inner) => {
        bound_list(&self.bounds, layer, *collection, inner);
        let min = if shared || rules.len.is_none() {
          quote!(1usize)
        } else {
          least(self.hint_make(inner, each, false))
        };
        let inner = inside(self.make(inner, each, shared));
        quote!(#rt::list(#u, #shared, #len, #min, #inner))
      }
      Kind::Set(collection, inner) => {
        bound_set(&self.bounds, layer, *collection, inner, &self.suffix);
        let min = if shared || rules.len.is_none() {
          quote!(1usize)
        } else {
          least(self.hint_make(inner, each, false))
        };
        let spare = self.recursive;
        let inner = inside(self.make(inner, each, shared));
        quote!(#rt::set(#u, #shared, #spare, #len, #min, #inner))
      }
      Kind::Map(collection, key, value) => {
        bound_map(&self.bounds, layer, *collection, key, value, &self.suffix);
        let parts = [
          (&**key, rules.key.as_deref().unwrap_or(&none)),
          (&**value, rules.value.as_deref().unwrap_or(&none)),
        ];
        let min = if shared || rules.len.is_none() {
          quote!(1usize)
        } else {
          let hints = [
            self.hint_make(key, parts[0].1, false),
            self.hint_make(value, parts[1].1, false),
          ];
          least(quote!(#arb::size_hint::and_all(&[#(#hints),*])))
        };
        let spare = self.recursive;
        let pair = inside(self.tuple(&parts, shared));
        quote!(#rt::set(#u, #shared, #spare, #len, #min, #pair))
      }
      Kind::Tuple(parts) => {
        let parts: Vec<_> = parts.iter().map(|part| (part, &none)).collect();
        self.tuple(&parts, shared)
      }
      Kind::Array(inner) => {
        let inner = inside(self.make(inner, each, shared));
        quote!(#rt::array(#u, #shared, #inner))
      }
      Kind::Text { fixed, .. } => {
        let ch = if each.is_empty() {
          if *fixed {
            quote!(#rt::ascii)
          } else {
            quote!(#rt::character)
          }
        } else {
          inside(self.make(&a_char(), each, false))
        };
        quote!(#rt::text(#u, #len, #ch))
      }
      Kind::Leaf(_) if rules.range.is_some() => {
        let range = rules.range.as_ref().unwrap().value();
        quote!(#rt::range(#u, #range))
      }
      Kind::Leaf(leaf) if leaf.role != Role::Plain => {
        if leaf.role == Role::Cycle {
          if leaf.arguments.is_empty() {
            if layer.generic {
              self.bound(&layer.ty, quote!(#arb::Arbitrary<#lt>));
            }
          } else {
            for parameter in &leaf.parameters {
              self.bound(parameter, quote!(#arb::Arbitrary<#lt>));
            }
          }
        }
        let ty = &layer.ty;
        quote!(<#ty as #arb::Arbitrary<#lt>>::arbitrary(#u))
      }
      Kind::Leaf(_) => {
        if is_phantom_data(&layer.ty) {
          quote!(::core::result::Result::Ok(::core::marker::PhantomData))
        } else {
          self.arbitrary(layer)
        }
      }
    }
  }

  /// Tuple parts that go round each receive their own slice via `part`.
  fn tuple(&self, parts: &[(&Layer, &Rules)], shared: bool) -> TokenStream {
    let (u, p, rt) = (&self.u, &self.p, &self.rt);
    let takers = usize::from(shared)
      * parts
        .iter()
        .filter(|(part, rules)| layer_is_recursive(part, rules))
        .count();
    if takers <= 1 {
      let values = parts.iter().map(|(part, rules)| {
        let expr = self.make(part, rules, shared);
        quote!((#expr)?)
      });
      return quote!(::core::result::Result::Ok((#(#values,)*)));
    }
    let (mut cuts, mut values) = (Vec::new(), Vec::new());
    for (part, rules) in parts {
      if layer_is_recursive(part, rules) {
        let index = cuts.len();
        let following = takers - 1 - index;
        let slice = format_ident!("{p}_t{index}", span = p.span());
        cuts.push(quote!(let mut #slice = #rt::part(#u, #following)?;));
        let expr = self.make(part, rules, true);
        values.push(quote!({ let #u = &mut #slice; (#expr)? }));
      } else {
        let expr = self.make(part, rules, false);
        values.push(quote!((#expr)?));
      }
    }
    quote!({ #(#cuts)* ::core::result::Result::Ok((#(#values,)*)) })
  }

  // Size hints: non-recursive and conservative whenever rules or recursion apply.

  fn hint_by_fields(&self) -> syn::Result<TokenStream> {
    let variants = match &self.item.body {
      Body::Struct(fields) => return Ok(self.hint_places(&Place::all(fields, LIBRARY))),
      Body::Enum(variants) => variants,
    };
    let rt = &self.rt;
    let entries: Vec<TokenStream> = active_variants(self.item, LIBRARY, variants)?
      .iter()
      .map(|(variant, group, places)| {
        let weight = variant_weight(variant, group);
        let vhint = match &group.generate {
          Some(_) => open_hint(),
          None => self.hint_places(places),
        };
        quote!((#weight, if (#weight) == 0 { (0usize, ::core::option::Option::None) } else { #vhint }))
      })
      .collect();
    Ok(quote!(#rt::enum_size_hint(&[#(#entries),*])))
  }

  fn hint_places(&self, places: &[Place<'_>]) -> TokenStream {
    let arb = self.arb;
    let hints: Vec<TokenStream> = places
      .iter()
      .map(|place| {
        if place.takes || place.generate.is_some() {
          open_hint()
        } else {
          self.hint_make(place.layer, &place.rules, self.recursive)
        }
      })
      .collect();
    if hints.is_empty() {
      zero_hint()
    } else {
      quote!(#arb::size_hint::and_all(&[#(#hints),*]))
    }
  }

  fn hint_make(&self, layer: &Layer, rules: &Rules, fallback: bool) -> TokenStream {
    match &rules.make {
      Make::Typed => self.hint_layer(layer, rules, fallback),
      Make::Default | Make::Always(_) => zero_hint(),
      Make::Through(through) => self.hint_through(through, fallback),
    }
  }

  fn hint_through(&self, through: &Through, fallback: bool) -> TokenStream {
    match (&through.by, &through.source) {
      (By::From | By::Map(_), Some((source, rules))) if !layer_is_recursive(source, rules) => {
        self.hint_make(source, rules, fallback)
      }
      _ => open_hint(),
    }
  }

  fn hint_layer(&self, layer: &Layer, rules: &Rules, fallback: bool) -> TokenStream {
    let (arb, lt, depth) = (self.arb, &self.lt, &self.depth);
    let leaf_hint = |ty: &Type| {
      let raw = quote!(<#ty as #arb::Arbitrary<#lt>>::try_size_hint(#depth)?);
      if fallback {
        quote!((0usize, (#raw).1))
      } else {
        raw
      }
    };
    if layer_is_recursive(layer, rules) {
      return open_hint();
    }
    if rules.is_empty() && known(layer) {
      return leaf_hint(&layer.ty);
    }
    match &layer.kind {
      Kind::Optional(inner) => {
        let inner = self.hint_make(inner, rules, fallback);
        let zero = zero_hint();
        quote!(#arb::size_hint::and(
          (1usize, ::core::option::Option::Some(1usize)),
          #arb::size_hint::or(#zero, #inner),
        ))
      }
      Kind::Boxed(_, inner) => self.hint_make(inner, rules, fallback),
      Kind::Tuple(parts) => {
        let none = Rules::default();
        let hints = parts
          .iter()
          .map(|part| self.hint_make(part, &none, fallback));
        quote!(#arb::size_hint::and_all(&[#(#hints),*]))
      }
      Kind::Leaf(_) if rules.range.is_none() && is_phantom_data(&layer.ty) => zero_hint(),
      Kind::Leaf(_) if rules.range.is_none() => leaf_hint(&layer.ty),
      _ => open_hint(),
    }
  }
}

fn open_hint() -> TokenStream {
  quote!((0usize, ::core::option::Option::None))
}

fn zero_hint() -> TokenStream {
  quote!((0usize, ::core::option::Option::Some(0usize)))
}

/// Whether `arbitrary` has an implementation for everything around the leaves.
fn known(layer: &Layer) -> bool {
  let own = match &layer.kind {
    Kind::List(collection, _) | Kind::Set(collection, _) | Kind::Map(collection, ..) => {
      collection.native
    }
    Kind::Boxed(pointer, _) => matches!(pointer, Pointer::Box | Pointer::Rc | Pointer::Arc),
    Kind::Text { native, .. } => *native,
    Kind::Tuple(parts) => parts.len() <= 26,
    Kind::Leaf(_) => !is_phantom_data(&layer.ty),
    Kind::Optional(_) | Kind::Array(_) => true,
  };
  own && layer.inner().into_iter().all(known)
}

/// Replaces any lifetime in `old` with `to`.
fn replace_lifetimes(tokens: TokenStream, old: &[Lifetime], to: &Lifetime) -> TokenStream {
  let mut iter = tokens.into_iter().peekable();
  let mut out = Vec::new();
  while let Some(tree) = iter.next() {
    match tree {
      TokenTree::Punct(p) if p.as_char() == '\'' && p.spacing() == proc_macro2::Spacing::Joint => {
        out.push(TokenTree::Punct(p));
        if let Some(TokenTree::Ident(id)) = iter.peek() {
          if old.iter().any(|lt| lt.ident == *id) {
            let mut rep = to.ident.clone();
            rep.set_span(id.span());
            iter.next();
            out.push(TokenTree::Ident(rep));
          }
        }
      }
      TokenTree::Group(g) => {
        let mut rebuilt =
          proc_macro2::Group::new(g.delimiter(), replace_lifetimes(g.stream(), old, to));
        rebuilt.set_span(g.span());
        out.push(TokenTree::Group(rebuilt));
      }
      other => out.push(other),
    }
  }
  out.into_iter().collect()
}
