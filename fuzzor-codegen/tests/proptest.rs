//! Code generation and refusal checks for `fuzzor_codegen::proptest`.

use fuzzor_codegen::{
  layers::{Layer, Recursive, Scope},
  model::{Arg, Body, By, Field, Fields, Item, Make, Paths, Rules, Through, Variant},
  proptest,
};
use syn::{Generics, Ident, Type, parse_quote};

fn field(ty: Type, generics: &Generics) -> Field {
  let name: Ident = parse_quote!(Node);
  Field::new(Layer::read(
    &ty,
    &Scope {
      name: Some(&name),
      generics: Some(generics),
      recursive: Recursive::Inferred,
    },
  ))
}

fn of(generics: Generics, body: Body) -> Result<String, String> {
  let item = Item::new(parse_quote!(Node), generics, body, Paths::default());
  proptest::expand(&item)
    .map(|code| code.to_string())
    .map_err(|error| error.to_string())
}

fn with(ty: Type, rules: Rules) -> Result<String, String> {
  let mut f = field(ty, &Generics::default());
  f.rules = rules;
  of(Generics::default(), Body::Struct(Fields::Unnamed(vec![f])))
}

fn variants(types: Vec<Vec<Type>>) -> Result<String, String> {
  let variants = types.into_iter().enumerate().map(|(i, types)| {
    let fields = types.into_iter().map(|ty| field(ty, &Generics::default()));
    Variant::new(
      quote::format_ident!("V{i}"),
      Fields::Unnamed(fields.collect()),
    )
  });
  of(Generics::default(), Body::Enum(variants.collect()))
}

#[track_caller]
fn refused(result: Result<String, String>, says: &str) {
  let error = result.expect_err("this should be refused");
  assert!(error.contains(says), "{error}");
}

#[test]
fn endless_and_empty_types_are_refused() {
  let none = Rules::default();
  refused(with(parse_quote!(Box<Node>), none.clone()), "without end");
  refused(
    with(parse_quote!((u8, [Arc<Node>; 2])), none.clone()),
    "without end",
  );
  assert!(with(parse_quote!(Vec<Box<Node>>), none.clone()).is_ok());
  assert!(with(parse_quote!((u8, Option<Box<Node>>)), none).is_ok());
  refused(variants(vec![]), "no variant to make");
}

#[test]
fn shrink_and_box_are_refused_on_proptest() {
  let make_item = || {
    Item::new(
      parse_quote!(Node),
      Generics::default(),
      Body::Struct(Fields::Unnamed(vec![field(
        parse_quote!(u8),
        &Generics::default(),
      )])),
      Paths::default(),
    )
  };

  let mut item = make_item();
  item.groups.proptest.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  refused(
    proptest::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`proptest` has no `shrink`",
  );

  let mut item = make_item();
  item.groups.proptest.boxed = Some(parse_quote!(alloc::boxed::Box));
  refused(
    proptest::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`proptest` has no `shrink`, so `box` has no meaning here",
  );

  let mut item = make_item();
  if let Body::Struct(Fields::Unnamed(fs)) = &mut item.body {
    fs[0].groups.proptest.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  }
  refused(
    proptest::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`proptest` has no `shrink`",
  );

  let mut v = Variant::new(parse_quote!(A), Fields::Unit);
  v.groups.proptest.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  let item = Item::new(
    parse_quote!(Node),
    Generics::default(),
    Body::Enum(vec![v]),
    Paths::default(),
  );
  refused(
    proptest::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`proptest` has no `shrink`",
  );
}

#[test]
fn words_and_lengths_are_checked() {
  let range = Rules {
    range: Some(Arg::Expr(parse_quote!(0..9))),
    ..Rules::default()
  };
  refused(
    with(parse_quote!(Vec<u8>), range),
    "`range` speaks of a number",
  );
  refused(
    with(
      parse_quote!(Vec<Node>),
      Rules {
        len: Some(Arg::Expr(parse_quote!(1..=3))),
        ..Rules::default()
      },
    ),
    "let `len` begin at 0",
  );
  refused(
    with(parse_quote!(ArrayVec<u8, 4>), Rules::default()),
    "say how many to make: `len = 0..=N`",
  );
  refused(
    with(parse_quote!(heapless::String<8>), Rules::default()),
    "say how many to make: `len = 0..=N`",
  );
  refused(
    with(parse_quote!(ArrayString<8>), Rules::default()),
    "say how many to make: `len = 0..=N`",
  );

  let generics: Generics = parse_quote!(<T>);
  let mut f = field(parse_quote!(Wrap<T>), &generics);
  f.rules.make = Make::Through(Box::new(Through {
    source: None,
    by: By::Map(Arg::Path(parse_quote!(wrap))),
  }));
  refused(
    of(generics, Body::Struct(Fields::Unnamed(vec![f]))),
    "write `from(type = .., map = ..)`, or `bound`",
  );
}

#[test]
fn parameters_are_budget_only_for_recursive_types_and_no_std_paths() {
  let flat = of(
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(u8), &Generics::default()),
      field(parse_quote!(String), &Generics::default()),
    ])),
  )
  .unwrap();
  assert!(flat.contains("type Parameters = () ;"), "{flat}");
  assert!(
    flat.contains("type Strategy = :: fuzzor :: proptest :: strategy :: BoxedStrategy < Self > ;"),
    "{flat}"
  );
  assert!(!flat.contains(":: std ::"), "{flat}");

  let rec = of(
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(String), &Generics::default()),
      field(parse_quote!(Vec<Node>), &Generics::default()),
    ])),
  )
  .unwrap();
  assert!(
    rec.contains("type Parameters = :: fuzzor :: __private :: proptest :: Budget ;"),
    "{rec}"
  );
  assert!(!rec.contains(":: std ::"), "{rec}");
}

#[test]
fn concrete_cycle_leaf_uses_must_and_generic_container_uses_hand() {
  let name: Ident = parse_quote!(Outer);
  let mut concrete = Field::new(Layer::read(
    &parse_quote!(Other),
    &Scope {
      name: Some(&name),
      generics: None,
      recursive: Recursive::Yes,
    },
  ));
  concrete.recursive = true;
  let item = Item::new(
    name,
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![concrete])),
    Paths::default(),
  );
  let code = proptest::expand(&item).unwrap().to_string();
  assert!(code.contains("must :: < Other >"), "{code}");

  let generics: Generics = parse_quote!(<T>);
  let page_name: Ident = parse_quote!(Page);
  let mut items = Field::new(Layer::read(
    &parse_quote!(Vec<T>),
    &Scope {
      name: Some(&page_name),
      generics: Some(&generics),
      recursive: Recursive::Yes,
    },
  ));
  items.recursive = true;
  let item = Item::new(
    page_name,
    generics,
    Body::Struct(Fields::Unnamed(vec![items])),
    Paths::default(),
  );
  let code = proptest::expand(&item).unwrap().to_string();
  assert!(code.contains("hand :: < T >"), "{code}");
  assert!(
    code.contains("Parameters : :: fuzzor :: __private :: proptest :: Params"),
    "{code}"
  );
}

#[test]
fn signature_avoids_self_associated_types_and_fresh_iter_lifetime() {
  let flat = of(
    parse_quote!(<'__fuzzor_it, T>),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(IndexSet<T>), &parse_quote!(<'__fuzzor_it, T>)),
      field(
        parse_quote!(PhantomData<&'__fuzzor_it ()>),
        &parse_quote!(<'__fuzzor_it, T>),
      ),
    ])),
  )
  .unwrap();
  assert!(!flat.contains("Self :: Parameters"), "{flat}");
  assert!(!flat.contains("Self :: Strategy"), "{flat}");
  assert!(!flat.contains("for < '__fuzzor_it >"), "{flat}");
}
