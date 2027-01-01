//! What is refused, and how it is said.

use fuzzor_codegen::{
  layers::{Layer, Recursive, Scope},
  model::{Arg, Body, By, Field, Fields, Item, Make, Paths, Rules, Through, Variant},
  quickcheck,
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
  quickcheck::expand(&item)
    .map(|code| code.to_string())
    .map_err(|error| error.to_string())
}

fn with(ty: Type, rules: Rules) -> Result<String, String> {
  let mut field = field(ty, &Generics::default());
  field.rules = rules;
  of(
    Generics::default(),
    Body::Struct(Fields::Unnamed(vec![field])),
  )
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

fn range() -> Rules {
  Rules {
    range: Some(Arg::Expr(parse_quote!(0..9))),
    ..Rules::default()
  }
}

fn len(len: syn::Expr) -> Rules {
  Rules {
    len: Some(Arg::Expr(len)),
    ..Rules::default()
  }
}

#[test]
fn a_type_without_an_end() {
  let none = Rules::default();
  refused(with(parse_quote!(Box<Node>), none.clone()), "without end");
  refused(
    with(parse_quote!((u8, [Arc<Node>; 2])), none.clone()),
    "without end",
  );
  assert!(with(parse_quote!(Vec<Box<Node>>), none.clone()).is_ok());
  assert!(with(parse_quote!((u8, Option<Box<Node>>)), none).is_ok());

  let (itself, list): (Type, Type) = (parse_quote!(Box<Node>), parse_quote!(Vec<Node>));
  refused(
    variants(vec![
      vec![itself.clone()],
      vec![list.clone(), itself.clone()],
    ]),
    "every variant of `Node`",
  );
  assert!(variants(vec![vec![itself.clone()], vec![list]]).is_ok());
  assert!(variants(vec![vec![itself], vec![]]).is_ok());
  refused(variants(vec![]), "no variant to make");
}

#[test]
fn words_on_what_they_do_not_speak_of() {
  refused(
    with(parse_quote!(Vec<u8>), range()),
    "`range` speaks of a number",
  );
  refused(
    with(parse_quote!(Option<u8>), len(parse_quote!(0..3))),
    "`len` speaks of a list",
  );
  let each = || Rules {
    each: Some(Box::new(range())),
    ..Rules::default()
  };
  refused(with(parse_quote!(u8), each()), "`each` speaks of");
  refused(
    with(parse_quote!(BTreeMap<u8, u8>), each()),
    "`each` speaks of",
  );
  refused(
    with(parse_quote!(Vec<String>), each()),
    "`range` speaks of a number",
  );
  let key = Rules {
    key: Some(Box::new(range())),
    ..Rules::default()
  };
  refused(
    with(parse_quote!(Vec<u8>), key),
    "`key` and `value` speak of a map",
  );
  let made = Rules {
    make: Make::Default,
    ..range()
  };
  refused(with(parse_quote!(u8), made), "inside `from(type = .., ..)`");
}

#[test]
fn lengths_that_cannot_hold() {
  refused(
    with(parse_quote!(Vec<Node>), len(parse_quote!(1..=3))),
    "let `len` begin at 0",
  );
  assert!(with(parse_quote!(Vec<Node>), len(parse_quote!(0..=3))).is_ok());
  assert!(with(parse_quote!(Vec<u8>), len(parse_quote!(1..=3))).is_ok());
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
  assert!(with(parse_quote!(heapless::String<8>), len(parse_quote!(0..=8))).is_ok());
  assert!(with(parse_quote!(ArrayString<8>), len(parse_quote!(0..=8))).is_ok());
}

#[test]
fn a_function_whose_source_is_not_known() {
  let map = |source| Rules {
    make: Make::Through(Box::new(Through {
      source,
      by: By::Map(Arg::Path(parse_quote!(wrap))),
    })),
    ..Rules::default()
  };
  let generics: Generics = parse_quote!(<T>);
  let built = |rules| {
    let mut field = field(parse_quote!(Wrap<T>), &generics);
    field.rules = rules;
    of(generics.clone(), Body::Struct(Fields::Unnamed(vec![field])))
  };
  refused(
    built(map(None)),
    "write `from(type = .., map = ..)`, or `bound`",
  );
  let scope = Scope {
    generics: Some(&generics),
    ..Scope::default()
  };
  let source = Layer::read(&parse_quote!(T), &scope);
  let code = built(map(Some((source, Rules::default())))).unwrap();
  assert!(
    code.contains("T : :: fuzzor :: quickcheck :: Arbitrary"),
    "{code}"
  );
}

#[test]
fn bounds_come_from_the_leaves() {
  let generics: Generics = parse_quote!(<T>);
  let code = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(Vec<(T, Node<T>)>), &generics),
      field(parse_quote!(Option<Box<Node<T>>>), &generics),
    ])),
  )
  .unwrap();
  assert!(
    code.contains(
      "where Self : :: core :: clone :: Clone + 'static , T : :: fuzzor :: quickcheck :: Arbitrary {"
    ),
    "{code}"
  );
}

#[test]
fn generic_type_evaluates_cycle_const_inside_arbitrary() {
  let generics: Generics = parse_quote!(<T>);
  let code = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(T), &generics),
      field(parse_quote!(Vec<Other<T>>), &generics),
    ])),
  )
  .unwrap();
  let after_fn = code
    .split("fn arbitrary")
    .nth(1)
    .expect("missing fn arbitrary");
  assert!(
    after_fn.contains("MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE"),
    "{after_fn}"
  );
}

#[test]
fn generic_sets_and_maps_bound_the_collection_itself() {
  let generics: Generics = parse_quote!(<K>);
  let trie = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![field(
      parse_quote!(BTreeMap<K, Node<K>>),
      &generics,
    )])),
  )
  .unwrap();
  assert!(
    trie.contains("BTreeMap < K , Node < K > > : :: core :: iter :: FromIterator < (K , Node < K >) > + :: core :: iter :: Extend < (K , Node < K >) >"),
    "{trie}"
  );
  assert!(!trie.contains("Ord"), "{trie}");

  let values = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![field(
      parse_quote!(IndexSet<K>),
      &generics,
    )])),
  )
  .unwrap();
  assert!(
    values.contains(
      "IndexSet < K > : :: core :: iter :: FromIterator < K > + :: core :: iter :: Extend < K >"
    ),
    "{values}"
  );
  assert!(
    values.contains(
      "for < '__fuzzor_it > & '__fuzzor_it IndexSet < K > : :: core :: iter :: IntoIterator"
    ),
    "{values}"
  );
  assert!(!values.contains("Hash"), "{values}");
}

#[test]
fn generic_arc_is_shrunk_structurally_like_rc() {
  let generics: Generics = parse_quote!(<T>);
  let node = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(T), &generics),
      field(parse_quote!(Option<Arc<Self>>), &generics),
    ])),
  )
  .unwrap();
  assert!(node.contains("shrink_boxed"), "{node}");

  let wrap = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![field(
      parse_quote!(Arc<T>),
      &generics,
    )])),
  )
  .unwrap();
  assert!(wrap.contains("shrink_boxed"), "{wrap}");
  assert!(!wrap.contains("Arc < T > :"), "{wrap}");
}

#[test]
fn library_group_bounds_count_when_checking_fields() {
  let generics: Generics = parse_quote!(<T>);
  let mut f = field(parse_quote!(T), &generics);
  f.rules = Rules {
    make: Make::Through(Box::new(Through {
      source: None,
      by: By::Map(Arg::Path(parse_quote!(core::convert::identity::<T>))),
    })),
    ..Rules::default()
  };
  let mut item = Item::new(
    parse_quote!(Node),
    generics,
    Body::Struct(Fields::Unnamed(vec![f])),
    Paths::default(),
  );
  item.groups.quickcheck.bounds = vec![parse_quote!(T: ::fuzzor::quickcheck::Arbitrary)];
  let code = quickcheck::expand(&item).unwrap().to_string();
  assert!(
    code.contains("T : :: fuzzor :: quickcheck :: Arbitrary"),
    "{code}"
  );
}

#[test]
fn self_is_replaced_in_const_checks_outside_impl() {
  let mut f = field(parse_quote!(Page<Self>), &Generics::default());
  f.recursive = true;
  let code = of(Generics::default(), Body::Struct(Fields::Unnamed(vec![f]))).unwrap();
  let check_pos = code.find("check_share").expect("missing check_share");
  let check_slice = &code[check_pos..];
  let end = check_slice.find(';').expect("missing semicolon");
  let check_stmt = &check_slice[..end];
  assert!(check_stmt.contains("Page < Node >"), "{check_stmt}");
  assert!(!check_stmt.contains("Self"), "{check_stmt}");
}

#[test]
fn imported_heapless_vec_requires_len_while_allocator_vec_does_not() {
  let generics: Generics = parse_quote!(<A, const N: usize>);
  for ty in [
    parse_quote!(Vec<u8, N>),
    parse_quote!(Vec<u8, 4>),
    parse_quote!(Vec<u8, { 2 + 2 }>),
  ] {
    let f = field(ty, &generics);
    refused(
      of(generics.clone(), Body::Struct(Fields::Unnamed(vec![f]))),
      "say how many to make: `len = 0..=N`",
    );
  }

  let mut with_len = field(parse_quote!(Vec<u8, N>), &generics);
  with_len.rules = len(parse_quote!(0..=N));
  assert!(
    of(
      generics.clone(),
      Body::Struct(Fields::Unnamed(vec![with_len]))
    )
    .is_ok()
  );

  let alloc_vec = field(parse_quote!(Vec<u8, A>), &generics);
  assert!(of(generics, Body::Struct(Fields::Unnamed(vec![alloc_vec]))).is_ok());
}

#[test]
fn generic_lists_bound_the_collection_when_needed() {
  let generics: Generics = parse_quote!(<T>);

  let mut heap = field(parse_quote!(BinaryHeap<T>), &generics);
  heap.rules = len(parse_quote!(0..=8));
  let code = of(generics.clone(), Body::Struct(Fields::Unnamed(vec![heap]))).unwrap();
  assert!(
    code.contains("BinaryHeap < T > : :: core :: iter :: FromIterator < T >"),
    "{code}"
  );
  assert!(!code.contains("Ord"), "{code}");

  let small = field(parse_quote!(SmallVec<[T; 4]>), &generics);
  let code = of(generics.clone(), Body::Struct(Fields::Unnamed(vec![small]))).unwrap();
  assert!(
    code.contains("SmallVec < [T ; 4] > : :: core :: iter :: FromIterator < T >"),
    "{code}"
  );

  let mut plain_vec = field(parse_quote!(Vec<T>), &generics);
  plain_vec.rules = len(parse_quote!(0..=8));
  let code = of(generics, Body::Struct(Fields::Unnamed(vec![plain_vec]))).unwrap();
  assert!(!code.contains("FromIterator"), "{code}");
}

#[test]
fn uses_param_ignores_phantom_default_always_and_generate() {
  let generics: Generics = parse_quote!(<T>);

  let phantom = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![
      field(parse_quote!(u32), &generics),
      field(parse_quote!(PhantomData<T>), &generics),
    ])),
  )
  .unwrap();
  assert!(
    phantom.contains("const USES_PARAM : bool = false"),
    "{phantom}"
  );

  let mut defaulted = field(parse_quote!(T), &generics);
  defaulted.rules.make = Make::Default;
  let code = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![defaulted])),
  )
  .unwrap();
  assert!(code.contains("const USES_PARAM : bool = false"), "{code}");

  let mut always = field(parse_quote!(T), &generics);
  always.rules.make = Make::Always(Arg::Expr(parse_quote!(todo!())));
  let code = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![always])),
  )
  .unwrap();
  assert!(code.contains("const USES_PARAM : bool = false"), "{code}");

  let mut generated = field(parse_quote!(T), &generics);
  generated.groups.quickcheck.generate = Some(Arg::Path(parse_quote!(make_t)));
  let code = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![generated])),
  )
  .unwrap();
  assert!(code.contains("const USES_PARAM : bool = false"), "{code}");

  let container = of(
    generics.clone(),
    Body::Struct(Fields::Unnamed(vec![field(
      parse_quote!(Vec<T>),
      &generics,
    )])),
  )
  .unwrap();
  assert!(
    container.contains("const USES_PARAM : bool = true"),
    "{container}"
  );
}
