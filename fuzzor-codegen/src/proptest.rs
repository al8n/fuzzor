//! Writes `proptest::arbitrary::Arbitrary`.

use std::cell::RefCell;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{Ident, LitStr, Path, Type, WherePredicate, parse_quote};

use crate::{
  emit::{
    Prepared, a_char, active_variants, bound_borrowed_iter, bound_list, call, check_no_shrink,
    hygiene_suffix, ident, length, push_bound, variant_weight, where_clause, whole_layer,
  },
  layers::{Kind, Layer, Pointer, Role, is_phantom_data},
  model::{Body, By, Item, Library, Make, Rules, Through},
  recursion::{Place, cycle, fits, layer_is_recursive, make_takes, variant_height},
};

const LIBRARY: Library = Library::Proptest;

/// Writes the implementation of `proptest::arbitrary::Arbitrary` for a type.
///
/// Types with a recursive place use `Budget` as `Parameters` and `BoxedStrategy<Self>` as
/// `Strategy`; all other types use `()` as `Parameters`.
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
  pt: &'a Path,
  rt: TokenStream,
  suffix: String,
  b: Ident,
  f: Ident,
  has_budget: bool,
  bounds: RefCell<Vec<WherePredicate>>,
}

impl<'a> Emitter<'a> {
  fn new(item: &'a Item) -> Self {
    let suffix = hygiene_suffix(&item.generics);
    let runtime = &item.paths.runtime;
    Self {
      item,
      pt: &item.paths.libraries.proptest,
      rt: quote!(#runtime::proptest),
      b: ident("b", &suffix),
      f: ident("f", &suffix),
      suffix,
      has_budget: false,
      bounds: RefCell::default(),
    }
  }

  fn expand(mut self) -> syn::Result<TokenStream> {
    check_no_shrink(self.item, LIBRARY, "proptest")?;
    let Prepared {
      group,
      make,
      variants,
      ..
    } = Prepared::new(self.item, LIBRARY)?;
    self.has_budget = match (&group.generate, &make) {
      (Some(_), _) => false,
      (None, Make::Typed) => variants.iter().flatten().any(|place| place.takes),
      (None, make) => make_takes(make),
    };

    let item = self.item;
    let pt = self.pt;
    let rt = self.rt.clone();
    let b = self.b.clone();

    let body = match (&group.generate, &make) {
      (Some(function), _) => {
        let strat = function.value();
        quote!(#rt::strategy(#strat))
      }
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
        let value = self.make(&itself, &rules, shared, false, &item.name.to_string());
        if shared {
          quote!(#rt::made(#b, move |[#b]| #value))
        } else {
          value
        }
      }
    };

    let cycle = cycle(item, LIBRARY, &variants);
    let (items, inside) = (&cycle.items, &cycle.inside);
    let name = &item.name;
    let (impl_generics, ty_generics, _) = item.generics.split_for_impl();
    let extra =
      (!item.generics.params.is_empty()).then(|| parse_quote!(Self: ::core::fmt::Debug + 'static));
    let where_clause = where_clause(item, LIBRARY, extra, &self.bounds.borrow());
    let (params_ty, param_pat) = if self.has_budget {
      (quote!(#rt::Budget), quote!(#b))
    } else {
      (quote!(()), quote!(_))
    };

    Ok(quote! {
      const _: () = {
        #items
        #[automatically_derived]
        #[allow(unused_braces, unused_parens, clippy::all)]
        impl #impl_generics #pt::arbitrary::Arbitrary for #name #ty_generics #where_clause {
          type Parameters = #params_ty;
          type Strategy = #pt::strategy::BoxedStrategy<Self>;

          fn arbitrary_with(#param_pat: #params_ty) -> #pt::strategy::BoxedStrategy<Self> {
            #inside
            #body
          }
        }
      };
    })
  }

  fn bound(&self, ty: &impl ToTokens, by: TokenStream) {
    push_bound(&self.bounds, ty, by);
  }

  fn bound_arbitrary(&self, ty: &Type) {
    let pt = self.pt;
    self.bound(ty, quote!(#pt::arbitrary::Arbitrary + 'static));
    self.bound(
      &quote!(<#ty as #pt::arbitrary::Arbitrary>::Strategy),
      quote!('static),
    );
  }

  // Making a strategy.

  fn by_fields(&self) -> syn::Result<TokenStream> {
    let variants = match &self.item.body {
      Body::Struct(fields) => {
        let name = self.item.name.to_string();
        return Ok(self.construct(quote!(Self), &Place::all(fields, LIBRARY), &name));
      }
      Body::Enum(variants) => variants,
    };
    let (b, rt) = (&self.b, &self.rt);
    let made = active_variants(self.item, LIBRARY, variants)?;
    let mut arms = Vec::new();
    for (variant, group, places) in &made {
      let weight = variant_weight(variant, group);
      let height = variant_height(self.item, LIBRARY, places, group.generate.is_some());
      let name = &variant.name;
      let arm_body = match &group.generate {
        Some(function) => {
          let strat = function.value();
          quote!(#rt::strategy(#strat))
        }
        None => self.construct(
          quote!(Self::#name),
          places,
          &format!("{}::{name}", self.item.name),
        ),
      };
      arms.push(quote!((#weight, #height, |#b: #rt::Budget| { let _ = #b; #arm_body })));
    }
    let type_name = LitStr::new(&self.item.name.to_string(), Span::call_site());
    let budget_arg = if self.has_budget {
      quote!(#b)
    } else {
      quote!(#rt::Budget::default())
    };
    Ok(quote!(#rt::arms(#budget_arg, #type_name, [#(#arms),*])))
  }

  fn construct(&self, path: TokenStream, places: &[Place<'_>], name: &str) -> TokenStream {
    let (b, pt, rt) = (&self.b, self.pt, &self.rt);
    let mut shares = Vec::new();
    let mut members = Vec::new();
    let mut strategies = Vec::new();
    for place in places {
      let member = &place.member;
      let what = format!("{name}::{}", member.to_token_stream());
      let strategy = if place.takes {
        let share = format_ident!("{b}{}", shares.len(), span = b.span());
        shares.push(share.clone());
        match place.generate {
          Some(function) => {
            let called = call(rt, function, quote!(make_with), quote!(#share));
            quote!(#rt::strategy(#called))
          }
          None => {
            let expr = self.make(place.layer, &place.rules, true, place.marked, &what);
            quote!({ let #b = #share; #expr })
          }
        }
      } else {
        match place.generate {
          Some(function) => {
            let strat = function.value();
            quote!(#rt::strategy(#strat))
          }
          None => self.make(place.layer, &place.rules, false, false, &what),
        }
      };
      members.push(member);
      strategies.push(strategy);
    }
    let built = if strategies.is_empty() {
      quote!(#pt::strategy::Strategy::boxed(#pt::strategy::LazyJust::new(|| #path {})))
    } else {
      let (tuple_expr, pat, vars) = pack_strategies(&strategies, &self.f);
      let assigns = members.iter().zip(&vars).map(|(m, v)| quote!(#m: #v));
      quote!(#pt::strategy::Strategy::boxed(#pt::strategy::Strategy::prop_map(#tuple_expr, |#pat| #path { #(#assigns),* })))
    };
    if shares.is_empty() {
      built
    } else {
      quote!(#rt::made(#b, move |[#(#shares),*]| #built))
    }
  }

  /// A `BoxedStrategy<layer.ty>`. `shared`: `self.b` holds the field's share.
  fn make(
    &self,
    layer: &Layer,
    rules: &Rules,
    shared: bool,
    marked: bool,
    what: &str,
  ) -> TokenStream {
    let (pt, ty) = (self.pt, &layer.ty);
    match &rules.make {
      Make::Typed => self.layer(layer, rules, shared, marked, what),
      Make::Default => {
        if layer.generic {
          self.bound(
            ty,
            quote!(::core::default::Default + ::core::fmt::Debug + 'static),
          );
        }
        quote!(#pt::strategy::Strategy::boxed(#pt::strategy::LazyJust::new(<#ty as ::core::default::Default>::default)))
      }
      Make::Always(value) => {
        let value = value.value();
        quote!(#pt::strategy::Strategy::boxed(#pt::strategy::LazyJust::new(move || #value)))
      }
      Make::Through(through) => self.through(ty, through, shared, marked, what),
    }
  }

  fn through(
    &self,
    ty: &Type,
    through: &Through,
    shared: bool,
    marked: bool,
    what: &str,
  ) -> TokenStream {
    let rt = &self.rt;
    let (source, source_ty) = match &through.source {
      Some((source, rules)) => {
        let strat = self.make(source, rules, shared, marked, what);
        let sty = &source.ty;
        (strat, quote!(#sty))
      }
      None => (quote!(#rt::any()), quote!(_)),
    };
    let what = LitStr::new(what, Span::call_site());
    match &through.by {
      By::From => {
        quote!(#rt::through::<#source_ty, #ty>(#source, <#ty as ::core::convert::From<#source_ty>>::from))
      }
      By::Map(function) => {
        let function = function.function();
        quote!(#rt::through::<#source_ty, #ty>(#source, #function))
      }
      By::TryFrom { .. } => {
        quote!(#rt::try_through::<#source_ty, #ty, _>(#source, #what, <#ty as ::core::convert::TryFrom<#source_ty>>::try_from))
      }
      By::TryMap { function, .. } => {
        let function = function.function();
        quote!(#rt::try_through::<#source_ty, #ty, _>(#source, #what, #function))
      }
    }
  }

  fn arbitrary(&self, layer: &Layer) -> TokenStream {
    let (ty, rt) = (&layer.ty, &self.rt);
    if layer.generic {
      self.bound_arbitrary(ty);
    }
    quote!(#rt::any::<#ty>())
  }

  fn layer(
    &self,
    layer: &Layer,
    rules: &Rules,
    shared: bool,
    marked: bool,
    what: &str,
  ) -> TokenStream {
    let (b, pt, rt) = (&self.b, self.pt, &self.rt);
    let runtime = &self.item.paths.runtime;
    if !layer_is_recursive(layer, rules) {
      if shared {
        return self.layer(layer, rules, false, false, what);
      }
      let budget_list = self.has_budget
        && rules.len.is_none()
        && matches!(layer.kind, Kind::List(..) | Kind::Set(..) | Kind::Map(..));
      if rules.is_empty() && !budget_list && known(layer) {
        return self.arbitrary(layer);
      }
    }
    let none = Rules::default();
    let each = rules.each.as_deref().unwrap_or(&none);
    let len = length(rules, runtime);
    let budget_opt = if shared || (self.has_budget && rules.len.is_none()) {
      quote!(::core::option::Option::Some(#b))
    } else {
      quote!(::core::option::Option::None)
    };
    let field_budget = if shared {
      quote!(::core::option::Option::Some(#b))
    } else {
      quote!(::core::option::Option::None)
    };
    let inside = |value: TokenStream| quote!(move |#b: #rt::Budget| { let _ = #b; #value });
    match &layer.kind {
      Kind::Optional(inner) => {
        let inner = inside(self.make(inner, rules, shared, marked, what));
        quote!(#rt::optional(#field_budget, #inner))
      }
      Kind::Boxed(_, inner) => {
        let (ty, inner_ty) = (&layer.ty, &inner.ty);
        let inner = self.make(inner, rules, shared, marked, what);
        quote!(#rt::through(#inner, <#ty as ::core::convert::From<#inner_ty>>::from))
      }
      Kind::List(collection, inner) => {
        bound_list(&self.bounds, layer, *collection, inner);
        let inner = inside(self.make(inner, each, shared, marked, what));
        quote!(#rt::list(#budget_opt, #len, #inner))
      }
      Kind::Set(collection, inner) => {
        if layer.generic {
          let (ty, item) = (&layer.ty, &inner.ty);
          self.bound(ty, quote!(::core::iter::FromIterator<#item>));
          if !collection.native {
            bound_borrowed_iter(&self.bounds, ty, &self.suffix);
          }
        }
        let inner = inside(self.make(inner, each, shared, marked, what));
        let what = LitStr::new(what, Span::call_site());
        quote!(#rt::set(#budget_opt, #len, #what, #inner))
      }
      Kind::Map(collection, key, value) => {
        if layer.generic {
          let (ty, k, v) = (&layer.ty, &key.ty, &value.ty);
          self.bound(ty, quote!(::core::iter::FromIterator<(#k, #v)>));
          if !collection.native {
            bound_borrowed_iter(&self.bounds, ty, &self.suffix);
          }
        }
        let parts = [
          (&**key, rules.key.as_deref().unwrap_or(&none)),
          (&**value, rules.value.as_deref().unwrap_or(&none)),
        ];
        let pair = inside(self.tuple(&parts, shared, marked, what));
        let what = LitStr::new(what, Span::call_site());
        quote!(#rt::set(#budget_opt, #len, #what, #pair))
      }
      Kind::Tuple(parts) => {
        let parts: Vec<_> = parts.iter().map(|part| (part, &none)).collect();
        self.tuple(&parts, shared, marked, what)
      }
      Kind::Array(inner) => {
        let inner = inside(self.make(inner, each, shared, marked, what));
        quote!(#rt::array(#field_budget, #inner))
      }
      Kind::Text { fixed, .. } => {
        let ch = if *fixed && each.is_empty() {
          quote!(#rt::ascii())
        } else {
          self.make(&a_char(), each, false, false, what)
        };
        let text_budget = if self.has_budget {
          quote!(::core::option::Option::Some(#b))
        } else {
          quote!(::core::option::Option::None)
        };
        quote!(#rt::text(#text_budget, #len, #ch))
      }
      Kind::Leaf(_) if rules.range.is_some() => {
        let range = rules.range.as_ref().unwrap().value();
        quote!(#rt::range(#range))
      }
      Kind::Leaf(leaf) if leaf.role == Role::Itself => {
        let ty = &layer.ty;
        quote!(<#ty as #pt::arbitrary::Arbitrary>::arbitrary_with(#b))
      }
      Kind::Leaf(leaf) if leaf.role == Role::Cycle => {
        let ty = &layer.ty;
        if leaf.arguments.is_empty() && layer.generic {
          self.bound_arbitrary(ty);
          self.bound(
            &quote!(<#ty as #pt::arbitrary::Arbitrary>::Parameters),
            quote!(#rt::Params),
          );
          quote!(#rt::hand::<#ty>(#b))
        } else {
          for parameter in &leaf.parameters {
            let pty: Type = parse_quote!(#parameter);
            self.bound_arbitrary(&pty);
          }
          if marked {
            quote!(#rt::must::<#ty>(#b))
          } else {
            quote!(#rt::hand::<#ty>(#b))
          }
        }
      }
      Kind::Leaf(_) => {
        if is_phantom_data(&layer.ty) {
          quote!(#pt::strategy::Strategy::boxed(#pt::strategy::Just(::core::marker::PhantomData)))
        } else {
          self.arbitrary(layer)
        }
      }
    }
  }

  fn tuple(
    &self,
    parts: &[(&Layer, &Rules)],
    shared: bool,
    marked: bool,
    what: &str,
  ) -> TokenStream {
    let (b, pt) = (&self.b, self.pt);
    let takers = parts
      .iter()
      .filter(|(part, rules)| layer_is_recursive(part, rules))
      .count() as u32;
    let strategies: Vec<TokenStream> = parts
      .iter()
      .map(|(part, rules)| self.make(part, rules, shared, marked, what))
      .collect();
    let (tuple_expr, pat, vars) = pack_strategies(&strategies, &self.f);
    let built = quote!(#pt::strategy::Strategy::boxed(#pt::strategy::Strategy::prop_map(#tuple_expr, |#pat| (#(#vars,)*))));
    if shared && takers > 1 {
      quote!({ let #b = #b.divided(#takers); #built })
    } else {
      built
    }
  }
}

/// Combines any number of strategies into nested tuples of at most 10 elements each (within
/// `proptest`'s tuple strategy impl limit) and returns `(expr, pattern, flat_vars)`.
fn pack_strategies(
  strategies: &[TokenStream],
  prefix: &Ident,
) -> (TokenStream, TokenStream, Vec<Ident>) {
  let vars: Vec<Ident> = (0..strategies.len())
    .map(|i| format_ident!("{prefix}{i}", span = prefix.span()))
    .collect();
  fn chunk(items: &[TokenStream], vars: &[Ident]) -> (TokenStream, TokenStream) {
    if items.len() == 1 {
      let (e, v) = (&items[0], &vars[0]);
      return (quote!(#e), quote!(#v));
    }
    if items.len() <= 10 {
      return (quote!((#(#items,)*)), quote!((#(#vars,)*)));
    }
    let mid = items.len() / 2;
    let (le, lp) = chunk(&items[..mid], &vars[..mid]);
    let (re, rp) = chunk(&items[mid..], &vars[mid..]);
    (quote!((#le, #re)), quote!((#lp, #rp)))
  }
  let (expr, pat) = chunk(strategies, &vars);
  (expr, pat, vars)
}

/// Whether `proptest` has an `Arbitrary` implementation for everything around the leaves in both
/// `std` and `alloc` builds.
fn known(layer: &Layer) -> bool {
  let own = match &layer.kind {
    Kind::List(collection, _) | Kind::Set(collection, _) | Kind::Map(collection, ..) => {
      collection.native
    }
    Kind::Boxed(pointer, _) => matches!(pointer, Pointer::Box | Pointer::Rc | Pointer::Arc),
    // Route all texts through `rt::text` so `no_std + alloc` works and leaf texts keep floor 8.
    Kind::Text { .. } => false,
    Kind::Tuple(parts) => parts.len() <= 10,
    Kind::Leaf(_) => !is_phantom_data(&layer.ty),
    Kind::Optional(_) | Kind::Array(_) => true,
  };
  own && layer.inner().into_iter().all(known)
}
