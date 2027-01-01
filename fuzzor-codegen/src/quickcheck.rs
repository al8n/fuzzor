//! Writes `quickcheck::Arbitrary`.

use std::{cell::RefCell, collections::HashSet};

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{Error, Ident, LitStr, Member, Path, Type, WherePredicate, parse_quote};

use crate::{
  layers::{Kind, Layer, Pointer, Role, is_phantom_data},
  model::{Arg, Body, By, Item, Library, Make, Rules, Through},
  recursion::{Place, check_end, check_rules, cycle, fits, make_takes, variant_height},
};

const LIBRARY: Library = Library::Quickcheck;

/// Writes the implementation of `quickcheck::Arbitrary` for a type.
///
/// A type that holds itself takes `Gen::size` as a budget: about so many values of the types of
/// its cycle come out.
///
/// # Errors
///
/// If no variant can be made, if a value could not end, or if a word stands on a type that it
/// does not speak of.
pub fn expand(item: &Item) -> syn::Result<TokenStream> {
  Emitter::new(item).expand()
}

struct Emitter<'a> {
  item: &'a Item,
  qc: &'a Path,
  rt: TokenStream,
  /// The names of the written code. Their prefix keeps them from a constant parameter, which a
  /// pattern would take for a constant.
  g: Ident,
  b: Ident,
  s: Ident,
  v: Ident,
  x: Ident,
  out: Ident,
  bounds: RefCell<Vec<WherePredicate>>,
}

impl<'a> Emitter<'a> {
  fn new(item: &'a Item) -> Self {
    let suffix = item
      .generics
      .const_params()
      .map(|param| param.ident.to_string())
      .filter(|name| name.starts_with("__fuzzor_"))
      .map(|name| name.len())
      .max()
      .map_or_else(String::new, |longest| "_".repeat(longest));
    let ident = |name: &str| Ident::new(&format!("__fuzzor_{name}{suffix}"), Span::mixed_site());
    let runtime = &item.paths.runtime;
    Self {
      item,
      qc: &item.paths.libraries.quickcheck,
      rt: quote!(#runtime::quickcheck),
      g: ident("g"),
      b: ident("b"),
      s: ident("s"),
      v: ident("v"),
      x: ident("x"),
      out: ident("out"),
      bounds: RefCell::default(),
    }
  }

  fn expand(self) -> syn::Result<TokenStream> {
    let Self {
      item, qc, rt, g, b, ..
    } = &self;
    let group = item.groups.get(LIBRARY);
    let variants: Vec<Vec<Place<'_>>> = match &item.body {
      Body::Struct(fields) => vec![Place::all(fields, LIBRARY)],
      Body::Enum(variants) => variants
        .iter()
        .filter(|variant| !variant.skip && variant.groups.quickcheck.generate.is_none())
        .map(|variant| Place::all(&variant.fields, LIBRARY))
        .collect(),
    };
    let make = group.make.clone().or(&item.make);
    let from_fields = group.generate.is_none() && make == Make::Typed;
    let by_function = match &item.body {
      Body::Enum(all) => all
        .iter()
        .any(|variant| !variant.skip && variant.groups.quickcheck.generate.is_some()),
      Body::Struct(_) => false,
    };
    if from_fields {
      for place in variants.iter().flatten() {
        check_rules(item, LIBRARY, place)?;
      }
      if !by_function {
        check_end(item, &variants)?;
      }
    }

    let arbitrary = match (&group.generate, &make) {
      (Some(function), _) => self.call(function, quote!(make), quote!(#g)),
      (None, Make::Typed) => self.by_fields()?,
      (None, make) => {
        let itself = Layer {
          ty: parse_quote!(Self),
          generic: !item.generics.params.is_empty(),
          kind: Kind::Tuple(Vec::new()),
        };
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
        let value = self.make(&itself, &rules, shared, &item.name.to_string());
        if shared {
          quote!({ let [#b] = #rt::shares(#g); #value })
        } else {
          value
        }
      }
    };
    let shrink = match &group.shrink {
      Some(function) => self.call(function, quote!(look), quote!(self)),
      None if from_fields => self.shrink(),
      None => quote!(#rt::nothing()),
    };

    let cycle = cycle(item, LIBRARY, &variants);
    let (items, inside) = (&cycle.items, &cycle.inside);
    let name = &item.name;
    let (impl_generics, ty_generics, _) = item.generics.split_for_impl();
    let where_clause = self.where_clause();
    let boxed = group
      .boxed
      .as_ref()
      .map_or_else(|| quote!(#rt::Box), |path| path.to_token_stream());
    Ok(quote! {
      const _: () = {
        #items
        #[automatically_derived]
        #[allow(unused_braces, clippy::all)]
        impl #impl_generics #qc::Arbitrary for #name #ty_generics #where_clause {
          fn arbitrary(#g: &mut #qc::Gen) -> Self {
            #inside
            #arbitrary
          }

          fn shrink(&self) -> #boxed<dyn ::core::iter::Iterator<Item = Self>> {
            #shrink
          }
        }
      };
    })
  }

  fn where_clause(&self) -> TokenStream {
    let item = self.item;
    let mut predicates: Vec<WherePredicate> = item
      .generics
      .where_clause
      .iter()
      .flat_map(|clause| clause.predicates.iter().cloned())
      .collect();
    let own = &item.groups.get(LIBRARY).bounds;
    if !own.is_empty() {
      predicates.extend(own.iter().cloned());
    } else if !item.bounds.is_empty() {
      predicates.extend(item.bounds.iter().cloned());
    } else {
      if !item.generics.params.is_empty() {
        predicates.push(parse_quote!(Self: ::core::clone::Clone + 'static));
      }
      let mut seen = HashSet::new();
      predicates.extend(
        self
          .bounds
          .borrow()
          .iter()
          .filter(|bound| seen.insert(bound.to_token_stream().to_string()))
          .cloned(),
      );
    }
    if predicates.is_empty() {
      TokenStream::new()
    } else {
      quote!(where #(#predicates),*)
    }
  }

  fn bound(&self, ty: &impl ToTokens, by: TokenStream) {
    self.bounds.borrow_mut().push(parse_quote!(#ty: #by));
  }

  /// Calls a function that the user gave. A path is called as it stands, so that its argument may
  /// be a reference to what the field derefs to; for a closure, `helper` says the types.
  fn call(&self, function: &Arg, helper: TokenStream, argument: TokenStream) -> TokenStream {
    let rt = &self.rt;
    let called = function.function();
    match function {
      Arg::Path(_) => quote!(#called(#argument)),
      Arg::Expr(_) => quote!(#rt::#helper(#argument, #called)),
    }
  }

  // Making a value.

  fn by_fields(&self) -> syn::Result<TokenStream> {
    let variants = match &self.item.body {
      Body::Struct(fields) => {
        let name = self.item.name.to_string();
        return Ok(self.construct(quote!(Self), &Place::all(fields, LIBRARY), &name));
      }
      Body::Enum(variants) => variants,
    };
    let (g, rt) = (&self.g, &self.rt);
    let made: Vec<_> = variants
      .iter()
      .filter(|variant| !variant.skip)
      .map(|variant| {
        let group = &variant.groups.quickcheck;
        let places = Place::all(&variant.fields, LIBRARY);
        (variant, group, places)
      })
      .collect();
    if made.is_empty() {
      return Err(Error::new(
        variants
          .first()
          .map_or_else(|| self.item.name.span(), |variant| variant.name.span()),
        "there is no variant to make: every one is skipped",
      ));
    }
    let mut choices = Vec::new();
    let mut arms = Vec::new();
    for (index, (variant, group, places)) in made.iter().enumerate() {
      let weight = group
        .weight
        .as_ref()
        .or(variant.weight.as_ref())
        .map_or_else(|| quote!(1), Arg::value);
      let height = variant_height(self.item, LIBRARY, places, group.generate.is_some());
      choices.push(quote!((#weight, #height)));
      let name = &variant.name;
      let value = match &group.generate {
        Some(function) => self.call(function, quote!(make), quote!(#g)),
        None => self.construct(
          quote!(Self::#name),
          places,
          &format!("{}::{name}", self.item.name),
        ),
      };
      arms.push(quote!(#index => #value,));
    }
    let type_name = LitStr::new(&self.item.name.to_string(), Span::call_site());
    Ok(quote! {
      match #rt::pick(#g, #type_name, &[#(#choices),*]) {
        #(#arms)*
        _ => ::core::unreachable!(),
      }
    })
  }

  fn construct(&self, path: TokenStream, places: &[Place<'_>], name: &str) -> TokenStream {
    let (g, b, rt) = (&self.g, &self.b, &self.rt);
    let mut shares = Vec::new();
    let mut values = Vec::new();
    for place in places {
      let member = &place.member;
      let what = format!("{name}::{}", member.to_token_stream());
      let value = match place.generate {
        Some(function) => {
          if place.takes {
            self.call(function, quote!(make), quote!(&mut #rt::child(#g, #b)))
          } else {
            self.call(function, quote!(make), quote!(#g))
          }
        }
        None => self.make(place.layer, &place.rules, place.takes, &what),
      };
      if place.takes {
        let share = format_ident!("{b}{}", shares.len(), span = b.span());
        values.push(quote!(#member: { let #b = #share; #value }));
        shares.push(share);
      } else {
        values.push(quote!(#member: #value));
      }
    }
    let value = quote!(#path { #(#values),* });
    if shares.is_empty() {
      value
    } else {
      quote!({ let [#(#shares),*] = #rt::shares(#g); #value })
    }
  }

  /// A value of `layer`, where the rules begin. `shared`: the name `b` holds a share.
  fn make(&self, layer: &Layer, rules: &Rules, shared: bool, what: &str) -> TokenStream {
    let ty = &layer.ty;
    match &rules.make {
      Make::Typed => self.layer(layer, rules, shared, what),
      Make::Default => {
        if layer.generic {
          self.bound(ty, quote!(::core::default::Default));
        }
        quote!(<#ty as ::core::default::Default>::default())
      }
      Make::Always(value) => value.value(),
      Make::Through(through) => self.through(ty, through, shared, what),
    }
  }

  fn through(&self, ty: &Type, through: &Through, shared: bool, what: &str) -> TokenStream {
    let (g, qc, rt) = (&self.g, self.qc, &self.rt);
    let (source, source_ty) = match &through.source {
      Some((source, rules)) => {
        let value = self.make(source, rules, shared, what);
        let ty = &source.ty;
        (quote!(|#g: &mut #qc::Gen| -> #ty { #value }), quote!(#ty))
      }
      None => (quote!(<_ as #qc::Arbitrary>::arbitrary), quote!(_)),
    };
    let what = LitStr::new(what, Span::call_site());
    let attempts =
      |attempts: &Option<Arg>| attempts.as_ref().map_or_else(|| quote!(100), Arg::value);
    match &through.by {
      By::From => {
        quote!(#rt::through(#g, #source, <#ty as ::core::convert::From<#source_ty>>::from))
      }
      By::Map(function) => {
        let function = function.function();
        quote!(#rt::through(#g, #source, #function))
      }
      By::TryFrom { attempts: n } => {
        let n = attempts(n);
        quote! {
          #rt::try_through(#g, #n, #what, #source, <#ty as ::core::convert::TryFrom<#source_ty>>::try_from)
        }
      }
      By::TryMap {
        function,
        attempts: n,
      } => {
        let (n, function) = (attempts(n), function.function());
        quote!(#rt::try_through(#g, #n, #what, #source, #function))
      }
    }
  }

  fn arbitrary(&self, layer: &Layer) -> TokenStream {
    let (ty, g, qc) = (&layer.ty, &self.g, self.qc);
    if layer.generic {
      self.bound(ty, quote!(#qc::Arbitrary));
    }
    quote!(<#ty as #qc::Arbitrary>::arbitrary(#g))
  }

  fn layer(&self, layer: &Layer, rules: &Rules, shared: bool, what: &str) -> TokenStream {
    let (g, b, qc, rt) = (&self.g, &self.b, self.qc, &self.rt);
    if !layer.is_recursive() {
      if shared {
        let value = self.layer(layer, rules, false, what);
        return quote!({ let #g = &mut #rt::child(#g, #b); #value });
      }
      if rules.is_empty() && known(layer) && !ends_in_text(layer) {
        return self.arbitrary(layer);
      }
    }
    let none = Rules::default();
    let each = rules.each.as_deref().unwrap_or(&none);
    let budget = if shared {
      quote!(::core::option::Option::Some(#b))
    } else {
      quote!(::core::option::Option::None)
    };
    let len = length(rules, &self.item.paths.runtime);
    let inside = |value: TokenStream| quote!(|#g: &mut #qc::Gen, #b| #value);
    match &layer.kind {
      Kind::Optional(inner) => {
        let inner = inside(self.make(inner, rules, shared, what));
        quote!(#rt::optional(#g, #budget, #inner))
      }
      Kind::Boxed(_, inner) => {
        let (ty, inner_ty) = (&layer.ty, &inner.ty);
        let inner = self.make(inner, rules, shared, what);
        quote!(<#ty as ::core::convert::From<#inner_ty>>::from(#inner))
      }
      Kind::List(collection, inner) => {
        if layer.generic && (!collection.native || is_binary_heap(&layer.ty)) {
          let item = &inner.ty;
          self.bound(&layer.ty, quote!(::core::iter::FromIterator<#item>));
        }
        let inner = inside(self.make(inner, each, shared, what));
        quote!(#rt::list(#g, #budget, #len, #inner))
      }
      Kind::Set(_, inner) => {
        if layer.generic {
          let item = &inner.ty;
          self.bound(
            &layer.ty,
            quote!(::core::iter::FromIterator<#item> + ::core::iter::Extend<#item>),
          );
        }
        let inner = inside(self.make(inner, each, shared, what));
        quote!(#rt::set(#g, #budget, #len, #what, #inner))
      }
      Kind::Map(_, key, value) => {
        if layer.generic {
          let (key_ty, value_ty) = (&key.ty, &value.ty);
          self.bound(
            &layer.ty,
            quote!(
              ::core::iter::FromIterator<(#key_ty, #value_ty)>
                + ::core::iter::Extend<(#key_ty, #value_ty)>
            ),
          );
        }
        let parts = [
          (&**key, rules.key.as_deref().unwrap_or(&none)),
          (&**value, rules.value.as_deref().unwrap_or(&none)),
        ];
        let pair = inside(self.tuple(&parts, shared, what));
        quote!(#rt::set(#g, #budget, #len, #what, #pair))
      }
      Kind::Tuple(parts) => {
        let parts: Vec<_> = parts.iter().map(|part| (part, &none)).collect();
        self.tuple(&parts, shared, what)
      }
      Kind::Array(inner) => {
        let inner = inside(self.make(inner, each, shared, what));
        quote!(#rt::array(#g, #budget, #inner))
      }
      Kind::Text { native: true } if rules.is_empty() => {
        let ty = &layer.ty;
        quote!(#rt::plain_text::<#ty>(#g))
      }
      Kind::Text { .. } => {
        let char = self.make(&a_char(), each, false, what);
        quote!(#rt::text(#g, #len, |#g: &mut #qc::Gen| #char))
      }
      Kind::Leaf(leaf) if leaf.role != Role::Plain => {
        if leaf.role == Role::Cycle {
          if leaf.arguments.is_empty() {
            if layer.generic {
              self.bound(&layer.ty, quote!(#qc::Arbitrary));
            }
          } else {
            for parameter in &leaf.parameters {
              self.bound(parameter, quote!(#qc::Arbitrary));
            }
          }
        }
        let ty = &layer.ty;
        quote!(<#ty as #qc::Arbitrary>::arbitrary(&mut #rt::child(#g, #b)))
      }
      Kind::Leaf(_) => match &rules.range {
        Some(range) => {
          let range = range.value();
          quote!(#rt::range(#g, #range))
        }
        None if is_phantom_data(&layer.ty) => quote!(::core::marker::PhantomData),
        None => self.arbitrary(layer),
      },
    }
  }

  /// The parts that go round divide the share among them.
  fn tuple(&self, parts: &[(&Layer, &Rules)], shared: bool, what: &str) -> TokenStream {
    let b = &self.b;
    let takers = parts.iter().filter(|(part, _)| part.is_recursive()).count() as u32;
    let values = parts
      .iter()
      .map(|(part, rules)| self.make(part, rules, shared, what));
    let tuple = quote!((#(#values,)*));
    if shared && takers > 1 {
      quote!({ let #b = #b.divided(#takers); #tuple })
    } else {
      tuple
    }
  }

  // Shrinking a value.

  fn shrink(&self) -> TokenStream {
    let variants = match &self.item.body {
      Body::Struct(fields) => {
        return self.shrink_fields(&Place::all(fields, LIBRARY), None);
      }
      Body::Enum(variants) => variants,
    };
    let rt = &self.rt;
    let arms = variants.iter().map(|variant| {
      let name = &variant.name;
      let group = &variant.groups.quickcheck;
      let value = match &group.shrink {
        _ if variant.skip => quote!(#rt::nothing()),
        Some(function) => self.call(function, quote!(look), quote!(self)),
        None if group.generate.is_some() => quote!(#rt::nothing()),
        None => self.shrink_fields(&Place::all(&variant.fields, LIBRARY), Some(name)),
      };
      quote!(Self::#name { .. } => #value,)
    });
    quote!(match self { #(#arms)* })
  }

  fn shrink_fields(&self, places: &[Place<'_>], variant: Option<&Ident>) -> TokenStream {
    let (s, v, x, out, rt) = (&self.s, &self.v, &self.x, &self.out, &self.rt);
    // Binds `x` to a field of `s`, and does `then`.
    let on =
      |member: &Member, borrow: TokenStream, then: TokenStream, other: TokenStream| match variant {
        None => quote!({ let #x = #borrow #s.#member; #then }),
        Some(name) => quote! {
          match #s {
            Self::#name { #member: #x, .. } => #then,
            #[allow(unreachable_patterns)]
            _ => { #other }
          }
        },
      };
    let mut calls = Vec::new();
    for place in places {
      if place.generate.is_some() || place.rules.make != Make::Typed {
        continue;
      }
      if let Some(visit) = self.visit(place.layer) {
        let visit = on(
          &place.member,
          quote!(&),
          quote!({ #visit }),
          TokenStream::new(),
        );
        calls.push(quote!(.children(|#s: &Self, #out| #visit)));
      }
    }
    for place in places {
      let shrinks = match (place.shrink, place.generate) {
        (Some(function), _) => self.call(function, quote!(look), quote!(#x)),
        (None, Some(_)) => continue,
        (None, None) => match self.shrink_layer(place.layer, &place.rules) {
          Some(shrinks) => shrinks,
          None => continue,
        },
      };
      let get = on(&place.member, quote!(&), shrinks, quote!(#rt::nothing()));
      let set = on(
        &place.member,
        quote!(&mut),
        quote!(*#x = #v),
        TokenStream::new(),
      );
      calls.push(quote!(.part(|#s: &Self| #get, |#s: &mut Self, #v| #set)));
    }
    if calls.is_empty() {
      quote!(#rt::nothing())
    } else {
      quote!(#rt::shrinker(self)#(#calls)*.done())
    }
  }

  /// Puts every value of the type itself that is inside `x` into `out`.
  fn visit(&self, layer: &Layer) -> Option<TokenStream> {
    let (x, out) = (&self.x, &self.out);
    match &layer.kind {
      Kind::Leaf(leaf) => {
        (leaf.role == Role::Itself).then(|| quote!(#out.push(::core::clone::Clone::clone(#x));))
      }
      Kind::Optional(inner) => {
        let inner = self.visit(inner)?;
        Some(quote!(if let ::core::option::Option::Some(#x) = #x { #inner }))
      }
      Kind::List(_, inner) | Kind::Set(_, inner) | Kind::Array(inner) => {
        let inner = self.visit(inner)?;
        Some(quote!(for #x in #x { #inner }))
      }
      Kind::Boxed(_, inner) => {
        let inner = self.visit(inner)?;
        Some(quote!({ let #x = ::core::ops::Deref::deref(#x); #inner }))
      }
      Kind::Map(_, key, value) => {
        let parts: Vec<_> = [(quote!(0), key), (quote!(1), value)]
          .into_iter()
          .filter_map(|(i, part)| Some((i, self.visit(part)?)))
          .map(|(i, visit)| quote!({ let #x = #x.#i; #visit }))
          .collect();
        (!parts.is_empty()).then(|| quote!(for #x in #x { #(#parts)* }))
      }
      Kind::Tuple(parts) => {
        let parts: Vec<_> = parts
          .iter()
          .enumerate()
          .filter_map(|(i, part)| Some((syn::Index::from(i), self.visit(part)?)))
          .map(|(i, visit)| quote!({ let #x = &#x.#i; #visit }))
          .collect();
        (!parts.is_empty()).then(|| quote!(#(#parts)*))
      }
      Kind::Text { .. } => None,
    }
  }

  /// The smaller values of `x`, a reference to a value of `layer`. `None`: there are none.
  fn shrink_layer(&self, layer: &Layer, rules: &Rules) -> Option<TokenStream> {
    let (s, v, x, qc, rt) = (&self.s, &self.v, &self.x, self.qc, &self.rt);
    if rules.make != Make::Typed {
      return None;
    }
    if matches!(layer.kind, Kind::Leaf(_)) && is_phantom_data(&layer.ty) {
      return None;
    }
    if rules.is_empty()
      && (matches!(layer.kind, Kind::Leaf(_))
        || (!layer.generic || !layer.is_recursive()) && known(layer))
    {
      let ty = &layer.ty;
      return Some(quote!(<#ty as #qc::Arbitrary>::shrink(#x)));
    }
    let none = Rules::default();
    let len = length(rules, &self.item.paths.runtime);
    let inside = |layer: &Layer, rules: &Rules| {
      let inner = self
        .shrink_layer(layer, rules)
        .unwrap_or_else(|| quote!(#rt::nothing()));
      quote!(|#x| #inner)
    };
    let each = rules.each.as_deref().unwrap_or(&none);
    let tuple = |parts: &[(&Layer, &Rules)]| {
      let parts = parts.iter().enumerate().filter_map(|(i, (part, rules))| {
        let inner = self.shrink_layer(part, rules)?;
        let i = syn::Index::from(i);
        Some(quote!(.part(|#s| { let #x = &#s.#i; #inner }, |#s, #v| #s.#i = #v)))
      });
      quote!(#rt::shrinker(#x)#(#parts)*.done())
    };
    Some(match &layer.kind {
      Kind::Optional(inner) => {
        let inner = inside(inner, rules);
        quote!(#rt::shrink_optional(#x, #inner))
      }
      Kind::Boxed(_, inner) => {
        let inner = inside(inner, rules);
        quote!(#rt::shrink_boxed(#x, #inner))
      }
      Kind::List(_, inner) | Kind::Set(_, inner) => {
        let inner = inside(inner, each);
        quote!(#rt::shrink_list(#x, #len, #inner))
      }
      Kind::Map(_, key, value) => {
        let pair = tuple(&[
          (key, rules.key.as_deref().unwrap_or(&none)),
          (value, rules.value.as_deref().unwrap_or(&none)),
        ]);
        quote!(#rt::shrink_list(#x, #len, |#x| #pair))
      }
      Kind::Tuple(parts) => {
        let parts: Vec<_> = parts.iter().map(|part| (part, &none)).collect();
        tuple(&parts)
      }
      Kind::Array(inner) => {
        let inner = inside(inner, each);
        quote!(#rt::shrink_array(#x, #inner))
      }
      Kind::Text { .. } => {
        let inner = inside(&a_char(), each);
        quote!(#rt::shrink_text(#x, #len, #inner))
      }
      Kind::Leaf(_) => {
        let range = rules.range.as_ref()?.value();
        quote!(#rt::shrink_range(#x, #range))
      }
    })
  }
}

fn length(rules: &Rules, runtime: &Path) -> TokenStream {
  match &rules.len {
    Some(len) => {
      let len = len.value();
      quote!(::core::option::Option::Some(#runtime::range::ends::<usize>(&(#len))))
    }
    None => quote!(::core::option::Option::None),
  }
}

fn a_char() -> Layer {
  Layer::read(&parse_quote!(::core::primitive::char), &Default::default())
}

fn is_binary_heap(ty: &Type) -> bool {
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

/// Whether quickcheck has an implementation for everything that is around the leaves.
fn known(layer: &Layer) -> bool {
  let own = match &layer.kind {
    Kind::List(collection, _) | Kind::Set(collection, _) | Kind::Map(collection, ..) => {
      collection.native
    }
    Kind::Boxed(pointer, _) => {
      matches!(pointer, Pointer::Box) || matches!(pointer, Pointer::Arc) && !layer.generic
    }
    Kind::Text { native } => *native,
    Kind::Tuple(parts) => parts.len() <= 8,
    Kind::Leaf(_) => !is_phantom_data(&layer.ty),
    Kind::Optional(_) | Kind::Array(_) => true,
  };
  own && layer.inner().into_iter().all(known)
}

/// Whether a text is made with the size of the field itself: in a small value that size can be
/// near 0, and nearly every text would be empty.
fn ends_in_text(layer: &Layer) -> bool {
  match &layer.kind {
    Kind::Text { .. } => true,
    Kind::Optional(_) | Kind::Boxed(..) | Kind::Tuple(_) | Kind::Array(_) => {
      layer.inner().into_iter().any(ends_in_text)
    }
    _ => false,
  }
}
