//! What is read off a type.

use fuzzor_codegen::layers::{Collection, Kind, Layer, Recursive, Role, Scope};
use syn::{Generics, Ident, Type, parse_quote};

/// A short form of the layers, as `opt(list(itself))`.
fn short(layer: &Layer) -> String {
  let collection = |c: &Collection| match (c.native, c.fixed) {
    (true, _) => "",
    (false, false) => "foreign ",
    (false, true) => "fixed ",
  };
  match &layer.kind {
    Kind::Optional(inner) => format!("opt({})", short(inner)),
    Kind::Boxed(_, inner) => format!("box({})", short(inner)),
    Kind::List(c, inner) => format!("{}list({})", collection(c), short(inner)),
    Kind::Set(c, inner) => format!("{}set({})", collection(c), short(inner)),
    Kind::Map(c, key, value) => {
      format!("{}map({}, {})", collection(c), short(key), short(value))
    }
    Kind::Tuple(parts) => {
      let parts: Vec<_> = parts.iter().map(short).collect();
      format!("({})", parts.join(", "))
    }
    Kind::Array(inner) => format!("[{}]", short(inner)),
    Kind::Text { fixed: true, .. } => "fixed text".into(),
    Kind::Text { .. } => "text".into(),
    Kind::Leaf(leaf) => match leaf.role {
      Role::Plain => "leaf".into(),
      Role::Itself => "itself".into(),
      Role::Cycle => "cycle".into(),
    },
  }
}

fn read(ty: Type, recursive: Recursive) -> Layer {
  let name: Ident = parse_quote!(User);
  let generics: Generics = parse_quote!(<T, const N: usize>);
  Layer::read(
    &ty,
    &Scope {
      name: Some(&name),
      generics: Some(&generics),
      recursive,
    },
  )
}

#[test]
fn layers_are_read_down_to_the_leaves() {
  let cases: Vec<(Type, &str)> = vec![
    (parse_quote!(u8), "leaf"),
    (parse_quote!(Option<Vec<u8>>), "opt(list(leaf))"),
    (
      parse_quote!(std::vec::Vec<(u8, String)>),
      "list((leaf, text))",
    ),
    (
      parse_quote!(BTreeMap<String, [Arc<u8>; N]>),
      "map(text, [box(leaf)])",
    ),
    (
      parse_quote!(HashMap<String, [Arc<u8>; N]>),
      "foreign map(text, [box(leaf)])",
    ),
    (parse_quote!(BTreeSet<u8>), "set(leaf)"),
    (parse_quote!(HashSet<u8>), "foreign set(leaf)"),
    (parse_quote!(heapless::Vec<u8, 8>), "fixed list(leaf)"),
    (parse_quote!(ArrayVec<[u8; 8]>), "fixed list(leaf)"),
    (parse_quote!(SmallVec<[String; 4]>), "foreign list(text)"),
    (parse_quote!(IndexMap<u8, u8, S>), "foreign map(leaf, leaf)"),
    (parse_quote!(Box<str>), "leaf"),
    (parse_quote!(Box<[u8]>), "leaf"),
    (parse_quote!(Result<u8, ()>), "leaf"),
    (parse_quote!(Vec<User<T, N>>), "list(itself)"),
    (parse_quote!(Option<Box<Self>>), "opt(box(itself))"),
    (parse_quote!(Vec<User<u8, N>>), "list(cycle)"),
    (parse_quote!(Page<User<T, N>>), "cycle"),
    (parse_quote!(other::User<T, N>), "leaf"),
  ];
  for (ty, expected) in cases {
    assert_eq!(short(&read(ty, Recursive::Inferred)), expected);
  }
}

#[test]
fn a_field_may_say_what_its_type_does_not() {
  let read = |ty, recursive| short(&read(ty, recursive));
  assert_eq!(
    read(parse_quote!(Vec<(u8, T)>), Recursive::Yes),
    "list((leaf, cycle))"
  );
  assert_eq!(
    read(parse_quote!(Several<Option<A>>), Recursive::Yes),
    "cycle"
  );
  assert_eq!(
    read(parse_quote!(Several<Option<A>>), Recursive::List),
    "foreign list(opt(cycle))"
  );
  assert_eq!(
    read(parse_quote!(Vec<User<T, N>>), Recursive::No),
    "list(leaf)"
  );
}

#[test]
fn parameters_and_constants() {
  let layer = read(parse_quote!(Vec<Wrap<T, N, SIZE>>), Recursive::Inferred);
  assert!(layer.generic);
  let leaves = layer.leaves();
  let [(_, leaf)] = &*leaves else { panic!() };
  assert_eq!(leaf.arguments, [parse_quote!(T)]);
  assert_eq!(leaf.parameters, ["T"]);
  assert!(!read(parse_quote!(Vec<u8>), Recursive::Inferred).generic);
}

/// A name in capitals is taken for a constant, unless it is the type's own.
#[test]
fn a_type_named_in_capitals() {
  let name: Ident = parse_quote!(AST);
  let scope = Scope {
    name: Some(&name),
    ..Scope::default()
  };
  let layer = Layer::read(&parse_quote!(Vec<Page<AST>>), &scope);
  assert_eq!(short(&layer), "list(cycle)");
}

#[test]
fn two_arg_vecs_keep_array_elements() {
  let cases: Vec<(Type, &str)> = vec![
    (parse_quote!(ArrayVec<[u8; 8]>), "fixed list(leaf)"),
    (parse_quote!(ArrayVec<[u8; 4], 8>), "fixed list([leaf])"),
    (parse_quote!(ArrayVec<[u8; 4], N>), "fixed list([leaf])"),
    (parse_quote!(SmallVec<[String; 4]>), "foreign list(text)"),
    (parse_quote!(SmallVec<[u8; 4], 8>), "foreign list([leaf])"),
    (parse_quote!(TinyVec<[u8; 4]>), "foreign list(leaf)"),
    (parse_quote!(TinyVec<[u8; 4], 8>), "foreign list([leaf])"),
    (parse_quote!(ThinVec<[u8; 4]>), "foreign list([leaf])"),
    (
      parse_quote!(thin_vec::ThinVec<[u8; 4]>),
      "foreign list([leaf])",
    ),
    (parse_quote!(ThinVec<[u8; 4], A>), "foreign list([leaf])"),
  ];
  for (ty, expected) in cases {
    assert_eq!(
      short(&read(ty.clone(), Recursive::Inferred)),
      expected,
      "{}",
      quote::ToTokens::to_token_stream(&ty)
    );
  }
}

#[test]
fn single_capital_letter_constant_is_dropped() {
  let name: Ident = parse_quote!(Packet);
  let scope = Scope {
    name: Some(&name),
    ..Scope::default()
  };
  let layer = Layer::read(&parse_quote!(Block<N>), &scope);
  let leaves = layer.leaves();
  let [(_, leaf)] = &*leaves else { panic!() };
  assert!(leaf.arguments.is_empty(), "{:?}", leaf.arguments);

  // A type parameter with an all-capitals name is still kept.
  let generics: Generics = parse_quote!(<T, KEY>);
  let generic_scope = Scope {
    name: Some(&name),
    generics: Some(&generics),
    ..Scope::default()
  };
  let layer = Layer::read(&parse_quote!(Block<T, KEY, M>), &generic_scope);
  let leaves = layer.leaves();
  let [(_, leaf)] = &*leaves else { panic!() };
  assert_eq!(leaf.arguments, [parse_quote!(T), parse_quote!(KEY)]);
}

#[test]
fn imported_heapless_vec_is_fixed_when_second_arg_is_constant() {
  let name: Ident = parse_quote!(Packet);
  let generics: Generics = parse_quote!(<A, const N: usize>);
  let scope = Scope {
    name: Some(&name),
    generics: Some(&generics),
    recursive: Recursive::Inferred,
  };
  let cases: Vec<(Type, &str)> = vec![
    (parse_quote!(Vec<u8, N>), "fixed list(leaf)"),
    (parse_quote!(Vec<u8, 8>), "fixed list(leaf)"),
    (parse_quote!(Vec<u8, { 2 + 2 }>), "fixed list(leaf)"),
    (parse_quote!(Vec<u8, CAP>), "fixed list(leaf)"),
    (parse_quote!(foo::Vec<u8, 4>), "fixed list(leaf)"),
    (parse_quote!(Vec<u8, A>), "foreign list(leaf)"),
    (parse_quote!(Vec<u8, Global>), "foreign list(leaf)"),
    (parse_quote!(Vec<u8>), "list(leaf)"),
  ];
  for (ty, expected) in cases {
    assert_eq!(
      short(&Layer::read(&ty, &scope)),
      expected,
      "{}",
      quote::ToTokens::to_token_stream(&ty)
    );
  }
}

#[test]
fn recursive_false_drops_self_naming_arguments_only() {
  let layer = read(parse_quote!(Id<User<T, N>>), Recursive::No);
  let [(_, leaf)] = &*layer.leaves() else {
    panic!()
  };
  assert_eq!(leaf.arguments, [parse_quote!(T)]);

  let plain_name: Ident = parse_quote!(PlainUser);
  let plain_scope = Scope {
    name: Some(&plain_name),
    generics: None,
    recursive: Recursive::No,
  };
  let layer = Layer::read(&parse_quote!(Id<PlainUser>), &plain_scope);
  let [(_, leaf)] = &*layer.leaves() else {
    panic!()
  };
  assert!(leaf.arguments.is_empty(), "{:?}", leaf.arguments);

  let layer = read(parse_quote!(Id<Self>), Recursive::No);
  let [(_, leaf)] = &*layer.leaves() else {
    panic!()
  };
  assert!(leaf.arguments.is_empty(), "{:?}", leaf.arguments);

  let layer = read(parse_quote!(Tagged<Other, User<u8, N>>), Recursive::No);
  let [(_, leaf)] = &*layer.leaves() else {
    panic!()
  };
  assert_eq!(leaf.arguments, [parse_quote!(Other), parse_quote!(u8)]);
}

#[test]
fn fixed_capacity_text_is_recognized() {
  let cases: Vec<(Type, &str)> = vec![
    (parse_quote!(String), "text"),
    (parse_quote!(heapless::String<8>), "fixed text"),
    (parse_quote!(String<8>), "fixed text"),
    (parse_quote!(String<N>), "fixed text"),
    (parse_quote!(String<CAP>), "fixed text"),
    (parse_quote!(ArrayString<8>), "fixed text"),
    (parse_quote!(arrayvec::ArrayString<8>), "fixed text"),
    (parse_quote!(tinyvec::ArrayString<[u8; 8]>), "fixed text"),
  ];
  for (ty, expected) in cases {
    assert_eq!(
      short(&read(ty.clone(), Recursive::Inferred)),
      expected,
      "{}",
      quote::ToTokens::to_token_stream(&ty)
    );
  }
}
