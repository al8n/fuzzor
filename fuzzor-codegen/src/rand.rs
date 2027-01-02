//! Writes `rand::distr::Distribution` for `fuzzor::Budget` and `rand::distr::StandardUniform`.

use std::cell::RefCell;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{Ident, LitStr, Path, Type, WherePredicate, parse_quote};

use crate::{
  emit::{
    Prepared, a_char, active_variants, attempts, bound_list, bound_map, bound_set, call,
    check_no_shrink, hygiene_suffix, ident, length, push_bound, variant_weight, where_clause,
    whole_layer,
  },
  layers::{Kind, Layer, Role, is_phantom_data},
  model::{Arg, Body, By, Item, Library, Make, Rules, Through},
  recursion::{Place, cycle, fits, layer_is_recursive, make_takes, replace_self, variant_height},
};

const LIBRARY: Library = Library::Rand;

/// Writes `Distribution<T> for Budget` and `Distribution<T> for StandardUniform`.
///
/// The emitted code needs no allocator unless the type itself allocates.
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
  rand: &'a Path,
  rt: TokenStream,
  suffix: String,
  rng: Ident,
  r: Ident,
  b: Ident,
  rest: Ident,
  bounds: RefCell<Vec<WherePredicate>>,
}

impl<'a> Emitter<'a> {
  fn new(item: &'a Item) -> Self {
    let suffix = hygiene_suffix(&item.generics);
    let rng_extra = item
      .generics
      .type_params()
      .map(|param| param.ident.to_string())
      .filter(|name| name.starts_with("FuzzorR"))
      .map(|name| name.len())
      .max()
      .map_or_else(String::new, |longest| "R".repeat(longest));
    let runtime = &item.paths.runtime;
    Self {
      item,
      rand: &item.paths.libraries.rand,
      rt: quote!(#runtime::rand),
      rng: Ident::new(&format!("FuzzorR{rng_extra}"), Span::mixed_site()),
      r: ident("r", &suffix),
      b: ident("b", &suffix),
      rest: ident("rest", &suffix),
      suffix,
      bounds: RefCell::default(),
    }
  }

  fn expand(self) -> syn::Result<TokenStream> {
    check_no_shrink(self.item, LIBRARY, "rand")?;
    let Prepared {
      group,
      make,
      variants,
      ..
    } = Prepared::new(self.item, LIBRARY)?;

    let item = self.item;
    let rand = self.rand;
    let rt = &self.rt;
    let (rng, r, b) = (&self.rng, &self.r, &self.b);

    let body = match (&group.generate, &make) {
      (Some(function), _) => self.call(function, quote!(make), quote!(#r)),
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
        let value = self.make(&itself, &rules, shared, &item.name.to_string());
        if shared {
          quote!({ let [#b] = #rt::shares(#b, #r); #value })
        } else {
          value
        }
      }
    };

    let cycle = cycle(item, LIBRARY, &variants);
    let items = &cycle.items;
    let name = &item.name;
    let (impl_generics, ty_generics, _) = item.generics.split_for_impl();
    let itself = quote!(#name #ty_generics);
    let impl_generics = replace_self(impl_generics.to_token_stream(), name, &itself);
    let inside = replace_self(cycle.inside, name, &itself);
    let body = replace_self(body, name, &itself);
    let where_clause = replace_self(
      where_clause(item, LIBRARY, None, &self.bounds.borrow()),
      name,
      &itself,
    );

    Ok(quote! {
      const _: () = {
        #items
        #[automatically_derived]
        #[allow(unused_braces, unused_parens, unused_variables, clippy::all)]
        impl #impl_generics #rand::distr::Distribution<#itself> for #rt::Budget #where_clause {
          fn sample<#rng: #rand::Rng + ?::core::marker::Sized>(&self, #r: &mut #rng) -> #itself {
            #inside
            let #b = *self;
            #body
          }
        }
        #[automatically_derived]
        #[allow(unused_braces, unused_parens, clippy::all)]
        impl #impl_generics #rand::distr::Distribution<#itself> for #rand::distr::StandardUniform #where_clause {
          fn sample<#rng: #rand::Rng + ?::core::marker::Sized>(&self, #r: &mut #rng) -> #itself {
            <#rt::Budget as #rand::distr::Distribution<#itself>>::sample(&#rt::Budget::default(), #r)
          }
        }
      };
    })
  }

  fn bound(&self, ty: &impl ToTokens, by: TokenStream) {
    push_bound(&self.bounds, ty, by);
  }

  fn bound_budget(&self, ty: &impl ToTokens) {
    let (rt, rand) = (&self.rt, self.rand);
    self
      .bounds
      .borrow_mut()
      .push(parse_quote!(#rt::Budget: #rand::distr::Distribution<#ty>));
  }

  fn call(&self, function: &Arg, helper: TokenStream, argument: TokenStream) -> TokenStream {
    call(&self.rt, function, helper, argument)
  }

  // Making a value.

  fn by_fields(&self) -> syn::Result<TokenStream> {
    let variants = match &self.item.body {
      Body::Struct(fields) => {
        let ident = &self.item.name;
        let name = ident.to_string();
        return Ok(self.construct(quote!(#ident), &Place::all(fields, LIBRARY), &name));
      }
      Body::Enum(variants) => variants,
    };
    let (r, b, rt) = (&self.r, &self.b, &self.rt);
    let type_ident = &self.item.name;
    let made = active_variants(self.item, LIBRARY, variants)?;
    let mut choices = Vec::new();
    let mut arms = Vec::new();
    for (index, (variant, group, places)) in made.iter().enumerate() {
      let weight = variant_weight(variant, group);
      let height = variant_height(self.item, LIBRARY, places, group.generate.is_some());
      choices.push(quote!((#weight, #height)));
      let name = &variant.name;
      let value = match &group.generate {
        Some(function) => self.call(function, quote!(make), quote!(#r)),
        None => self.construct(
          quote!(#type_ident::#name),
          places,
          &format!("{type_ident}::{name}"),
        ),
      };
      arms.push(quote!(#index => #value,));
    }
    let type_name = LitStr::new(&type_ident.to_string(), Span::call_site());
    Ok(quote! {
      match #rt::pick(#b, #r, #type_name, &[#(#choices),*]) {
        #(#arms)*
        _ => ::core::unreachable!(),
      }
    })
  }

  fn construct(&self, path: TokenStream, places: &[Place<'_>], name: &str) -> TokenStream {
    if places.is_empty() {
      return quote!(#path {});
    }
    let (r, b, rest, rt) = (&self.r, &self.b, &self.rest, &self.rt);
    let has_recursive = places.iter().any(|place| place.takes);
    let has_rest = places
      .iter()
      .any(|place| !place.takes && place.generate.is_none());
    let mut shares = Vec::new();
    let mut values = Vec::new();
    for place in places {
      let member = &place.member;
      let what = format!("{name}::{}", member.to_token_stream());
      if place.takes {
        let share = format_ident!("{b}{}", shares.len(), span = b.span());
        let value = match place.generate {
          Some(function) => self.call(function, quote!(make_with), quote!(#r, #share)),
          None => {
            let expr = self.make(place.layer, &place.rules, true, &what);
            quote!({ let #b = #share; #expr })
          }
        };
        values.push(quote!(#member: #value));
        shares.push(share);
      } else {
        let value = match place.generate {
          Some(function) => self.call(function, quote!(make), quote!(#r)),
          None => {
            let expr = self.make(place.layer, &place.rules, false, &what);
            if has_recursive {
              quote!({ let #b = #rest; #expr })
            } else {
              expr
            }
          }
        };
        values.push(quote!(#member: #value));
      }
    }
    let value = quote!(#path { #(#values),* });
    if has_recursive {
      let rest_let = has_rest.then(|| quote!(let #rest = #rt::rest(#b);));
      quote!({
        let [#(#shares),*] = #rt::shares(#b, #r);
        #rest_let
        #value
      })
    } else if has_rest {
      quote!({
        let #b = #rt::rest(#b);
        #value
      })
    } else {
      value
    }
  }

  /// A value of `layer`, where the rules begin. `shared`: `self.b` holds a recursive share.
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
    let (rng, r, b, rand, rt) = (&self.rng, &self.r, &self.b, self.rand, &self.rt);
    let (source, source_ty) = match &through.source {
      Some((source, rules)) => {
        let value = self.make(source, rules, shared, what);
        let ty = &source.ty;
        (quote!(|#r: &mut #rng| -> #ty { #value }), quote!(#ty))
      }
      None => (
        quote!(|#r: &mut #rng| <#rt::Budget as #rand::distr::Distribution<_>>::sample(&#b, #r)),
        quote!(_),
      ),
    };
    let what = LitStr::new(what, Span::call_site());
    match &through.by {
      By::From => {
        quote!(#rt::through(#r, #source, <#ty as ::core::convert::From<#source_ty>>::from))
      }
      By::Map(function) => {
        let function = function.function();
        quote!(#rt::through(#r, #source, #function))
      }
      By::TryFrom { attempts: n } => {
        let n = attempts(n);
        quote! {
          #rt::try_through(#r, #n, #what, #source, <#ty as ::core::convert::TryFrom<#source_ty>>::try_from)
        }
      }
      By::TryMap {
        function,
        attempts: n,
      } => {
        let (n, function) = (attempts(n), function.function());
        quote!(#rt::try_through(#r, #n, #what, #source, #function))
      }
    }
  }

  fn layer(&self, layer: &Layer, rules: &Rules, shared: bool, what: &str) -> TokenStream {
    if !layer_is_recursive(layer, rules) && shared {
      return self.layer(layer, rules, false, what);
    }
    let (rng, r, b, rand, rt) = (&self.rng, &self.r, &self.b, self.rand, &self.rt);
    let none = Rules::default();
    let each = rules.each.as_deref().unwrap_or(&none);
    let len = length(rules, &self.item.paths.runtime);
    let inside = |value: TokenStream| quote!(|#r: &mut #rng, #b: #rt::Budget| #value);
    match &layer.kind {
      Kind::Optional(inner) => {
        let inner = inside(self.make(inner, rules, shared, what));
        quote!(#rt::optional(#b, #shared, #r, #inner))
      }
      Kind::Boxed(_, inner) => {
        let (ty, inner_ty) = (&layer.ty, &inner.ty);
        let inner = self.make(inner, rules, shared, what);
        quote!(<#ty as ::core::convert::From<#inner_ty>>::from(#inner))
      }
      Kind::List(collection, inner) => {
        bound_list(&self.bounds, layer, *collection, inner);
        let inner = inside(self.make(inner, each, shared, what));
        quote!(#rt::list(#b, #shared, #len, #r, #inner))
      }
      Kind::Set(collection, inner) => {
        bound_set(&self.bounds, layer, *collection, inner, &self.suffix);
        let inner = inside(self.make(inner, each, shared, what));
        let what = LitStr::new(what, Span::call_site());
        quote!(#rt::set(#b, #shared, #len, #what, #r, #inner))
      }
      Kind::Map(collection, key, value) => {
        bound_map(&self.bounds, layer, *collection, key, value, &self.suffix);
        let parts = [
          (&**key, rules.key.as_deref().unwrap_or(&none)),
          (&**value, rules.value.as_deref().unwrap_or(&none)),
        ];
        let pair = inside(self.tuple(&parts, shared, what));
        let what = LitStr::new(what, Span::call_site());
        quote!(#rt::set(#b, #shared, #len, #what, #r, #pair))
      }
      Kind::Tuple(parts) => {
        let parts: Vec<_> = parts.iter().map(|part| (part, &none)).collect();
        self.tuple(&parts, shared, what)
      }
      Kind::Array(inner) => {
        let inner = inside(self.make(inner, each, shared, what));
        quote!(#rt::array(#b, #shared, #r, #inner))
      }
      Kind::Text { fixed, .. } => {
        if each.is_empty() {
          let ch = if *fixed {
            quote!(#rt::ascii)
          } else {
            quote!(#rt::character)
          };
          quote!(#rt::text(#b, #len, #r, #ch))
        } else {
          let ch = self.make(&a_char(), each, false, what);
          quote!(#rt::text(#b, #len, #r, |#r: &mut #rng| #ch))
        }
      }
      Kind::Leaf(_) if rules.range.is_some() => {
        let range = rules.range.as_ref().unwrap().value();
        quote!(#rt::range(#r, #range))
      }
      Kind::Leaf(leaf) if leaf.role != Role::Plain => {
        if leaf.role == Role::Cycle {
          if leaf.arguments.is_empty() {
            if layer.generic {
              self.bound_budget(&layer.ty);
            }
          } else {
            for parameter in &leaf.parameters {
              self.bound_budget(parameter);
            }
          }
        }
        let ty = &layer.ty;
        quote!(<#rt::Budget as #rand::distr::Distribution<#ty>>::sample(&#b, #r))
      }
      Kind::Leaf(_) => {
        if is_phantom_data(&layer.ty) {
          quote!(::core::marker::PhantomData)
        } else if layer.generic {
          let ty = &layer.ty;
          self.bound_budget(ty);
          quote!(<#rt::Budget as #rand::distr::Distribution<#ty>>::sample(&#b, #r))
        } else {
          let ty = &layer.ty;
          quote!({
            #[allow(unused_imports)]
            use #rt::{ByBudget as _, ByRand as _};
            (&&#rt::Leaf::<#ty>::new()).fill(#r, #b)
          })
        }
      }
    }
  }

  /// Recursive parts in a tuple divide the share among them.
  fn tuple(&self, parts: &[(&Layer, &Rules)], shared: bool, what: &str) -> TokenStream {
    let b = &self.b;
    let takers = parts
      .iter()
      .filter(|(part, rules)| layer_is_recursive(part, rules))
      .count() as u32;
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
}
