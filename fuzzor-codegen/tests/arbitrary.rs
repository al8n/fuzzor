//! Code generation and refusal checks for `fuzzor_codegen::arbitrary`.

use fuzzor_codegen::{
  arbitrary,
  layers::{Layer, Recursive, Scope},
  model::{Arg, Body, By, Field, Fields, Item, Make, Paths, Rules, Through, Variant},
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
  arbitrary::expand(&item)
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
fn shrink_and_box_are_refused_on_arbitrary() {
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
  item.groups.arbitrary.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  refused(
    arbitrary::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`arbitrary` has no `shrink`",
  );

  let mut item = make_item();
  item.groups.arbitrary.boxed = Some(parse_quote!(alloc::boxed::Box));
  refused(
    arbitrary::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`arbitrary` has no `shrink`, so `box` has no meaning here",
  );

  let mut item = make_item();
  if let Body::Struct(Fields::Unnamed(fs)) = &mut item.body {
    fs[0].groups.arbitrary.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  }
  refused(
    arbitrary::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`arbitrary` has no `shrink`",
  );

  let mut v = Variant::new(parse_quote!(A), Fields::Unit);
  v.groups.arbitrary.shrink = Some(Arg::Path(parse_quote!(my_shrink)));
  let item = Item::new(
    parse_quote!(Node),
    Generics::default(),
    Body::Enum(vec![v]),
    Paths::default(),
  );
  refused(
    arbitrary::expand(&item)
      .map(|t| t.to_string())
      .map_err(|e| e.to_string()),
    "`arbitrary` has no `shrink`",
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
fn recursive_parts_use_descending_following_counts() {
  let code = of(
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(Option<Box<Node>>), &Generics::default()),
      field(parse_quote!(Option<Box<Node>>), &Generics::default()),
      field(parse_quote!(Option<Box<Node>>), &Generics::default()),
    ])),
  )
  .unwrap();
  assert!(code.contains("part (__fuzzor_u , 2usize)"), "{code}");
  assert!(code.contains("part (__fuzzor_u , 1usize)"), "{code}");
  assert!(code.contains("part (__fuzzor_u , 0usize)"), "{code}");
}

#[test]
fn size_hint_does_not_recurse_into_recursive_fields() {
  let code = of(
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(u8), &Generics::default()),
      field(parse_quote!(Vec<Node>), &Generics::default()),
    ])),
  )
  .unwrap();
  let hint_part = code
    .split("fn try_size_hint")
    .nth(1)
    .expect("missing try_size_hint");
  assert!(hint_part.contains("u8 as"), "{hint_part}");
  assert!(!hint_part.contains("Node as"), "{hint_part}");
  assert!(
    hint_part.contains("(0usize , :: core :: option :: Option :: None)"),
    "{hint_part}"
  );
}

#[test]
fn lifetimes_zero_one_and_many() {
  let zero = of(
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![field(
      parse_quote!(u8),
      &Generics::default(),
    )])),
  )
  .unwrap();
  assert!(
    zero.contains(
      "impl < '__fuzzor_a > :: fuzzor :: arbitrary :: Arbitrary < '__fuzzor_a > for Node"
    ),
    "{zero}"
  );

  let one_g: Generics = parse_quote!(<'a>);
  let one = of(
    one_g.clone(),
    Body::Struct(Fields::Unnamed(vec![field(parse_quote!(&'a str), &one_g)])),
  )
  .unwrap();
  assert!(
    one.contains("impl < 'a > :: fuzzor :: arbitrary :: Arbitrary < 'a > for Node < 'a >"),
    "{one}"
  );

  let two_g: Generics = parse_quote!(<'a, 'b, T>);
  let two = of(
    two_g.clone(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(&'a str), &two_g),
      field(parse_quote!(&'b [u8]), &two_g),
      field(parse_quote!(T), &two_g),
    ])),
  )
  .unwrap();
  assert!(
    two.contains("impl < '__fuzzor_a , T > :: fuzzor :: arbitrary :: Arbitrary < '__fuzzor_a > for Node < '__fuzzor_a , '__fuzzor_a , T >"),
    "{two}"
  );
  assert!(
    two.contains("T : :: fuzzor :: arbitrary :: Arbitrary < '__fuzzor_a >"),
    "{two}"
  );
}
