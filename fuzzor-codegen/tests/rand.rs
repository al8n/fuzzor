//! Code generation and refusal checks for `fuzzor_codegen::rand`.

use fuzzor_codegen::{
  layers::{Layer, Recursive, Scope},
  model::{Arg, Body, By, Field, Fields, Item, Make, Paths, Rules, Through, Variant},
  rand,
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
  rand::expand(&item)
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
fn shrink_and_box_are_refused_on_rand() {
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
  item.groups.rand.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  refused(
    rand::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`rand` has no `shrink`",
  );

  let mut item = make_item();
  item.groups.rand.boxed = Some(parse_quote!(alloc::boxed::Box));
  refused(
    rand::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`rand` has no `shrink`, so `box` has no meaning here",
  );

  let mut item = make_item();
  if let Body::Struct(Fields::Unnamed(fs)) = &mut item.body {
    fs[0].groups.rand.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  }
  refused(
    rand::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`rand` has no `shrink`",
  );

  let mut v = Variant::new(parse_quote!(A), Fields::Unit);
  v.groups.rand.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  let item = Item::new(
    parse_quote!(Node),
    Generics::default(),
    Body::Enum(vec![v]),
    Paths::default(),
  );
  refused(
    rand::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`rand` has no `shrink`",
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
  assert!(
    with(
      parse_quote!(heapless::String<8>),
      Rules {
        len: Some(Arg::Expr(parse_quote!(0..=8))),
        ..Rules::default()
      }
    )
    .is_ok()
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
fn emits_both_impls_with_full_paths_and_replaces_self() {
  let code = of(
    parse_quote!(<T>),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(T), &parse_quote!(<T>)),
      field(parse_quote!(Option<Box<Self>>), &parse_quote!(<T>)),
    ])),
  )
  .unwrap();

  assert!(
    code.contains(
      "impl < T > :: fuzzor :: rand :: distr :: Distribution < Node < T > > for :: fuzzor :: __private :: rand :: Budget"
    ),
    "{code}"
  );
  assert!(
    code.contains(
      "impl < T > :: fuzzor :: rand :: distr :: Distribution < Node < T > > for :: fuzzor :: rand :: distr :: StandardUniform"
    ),
    "{code}"
  );
  assert!(
    code.contains(
      "< :: fuzzor :: __private :: rand :: Budget as :: fuzzor :: rand :: distr :: Distribution < Node < T > >> :: sample"
    ),
    "{code}"
  );
  assert!(
    code.contains(
      "< :: fuzzor :: __private :: rand :: Budget as :: fuzzor :: rand :: distr :: Distribution < T >> :: sample"
    ),
    "{code}"
  );
  assert!(!code.contains(". sample ("), "{code}");
  assert!(!code.contains(":: std ::"), "{code}");
  assert!(!code.contains(":: alloc ::"), "{code}");

  // Outside the Cycle impl, `Self` must never appear in the Distribution impls.
  let (_, distr_part) = code
    .split_once("for :: fuzzor :: __private :: rand :: Budget")
    .unwrap();
  assert!(!distr_part.contains("Self"), "{distr_part}");
}

#[test]
fn cycle_leaf_requires_budget_never_falls_back_to_standard_uniform() {
  let name: Ident = parse_quote!(Loop);
  let mut mid = Field::new(Layer::read(
    &parse_quote!(Mid),
    &Scope {
      name: Some(&name),
      generics: None,
      recursive: Recursive::Yes,
    },
  ));
  mid.recursive = true;
  let item = Item::new(
    name,
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![mid])),
    Paths::default(),
  );
  let code = rand::expand(&item).unwrap().to_string();
  assert!(
    code.contains(
      "< :: fuzzor :: __private :: rand :: Budget as :: fuzzor :: rand :: distr :: Distribution < Mid >> :: sample"
    ),
    "{code}"
  );
  assert!(!code.contains("Leaf :: < Mid >"), "{code}");

  // By contrast, a non-recursive concrete leaf uses `Leaf` autoref dispatch.
  let plain = of(
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![field(
      parse_quote!(Foreign),
      &Generics::default(),
    )])),
  )
  .unwrap();
  assert!(plain.contains("Leaf :: < Foreign > :: new ()"), "{plain}");
}

#[test]
fn custom_rand_crate_path_is_used() {
  let mut paths = Paths::default();
  paths.libraries.rand = parse_quote!(my_rand);
  let item = Item::new(
    parse_quote!(Node),
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![field(
      parse_quote!(u8),
      &Generics::default(),
    )])),
    paths,
  );
  let code = rand::expand(&item).unwrap().to_string();
  assert!(code.contains("my_rand :: distr :: Distribution"), "{code}");
  assert!(
    code.contains("my_rand :: distr :: StandardUniform"),
    "{code}"
  );
  assert!(code.contains("my_rand :: Rng"), "{code}");
  assert!(!code.contains(":: fuzzor :: rand"), "{code}");
}
