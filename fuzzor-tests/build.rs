use std::{env, fmt::Write as _, fs, path::Path};

use fuzzor_codegen::{
  layers::{Layer, Recursive, Scope},
  model::{Arg, Body, By, Field, Fields, Group, Item, Make, Paths, Rules, Through, Variant},
};
use quote::ToTokens;
use syn::{Data, DeriveInput, parse_quote};

/// The model of a type about which nothing is said.
fn model(input: &DeriveInput) -> Item {
  let scope = Scope {
    name: Some(&input.ident),
    generics: Some(&input.generics),
    recursive: Recursive::Inferred,
  };
  let fields = |declared: &syn::Fields| {
    let read = declared
      .iter()
      .map(|declared| {
        let mut field = Field::new(Layer::read(&declared.ty, &scope));
        field.name = declared.ident.clone();
        field
      })
      .collect();
    match declared {
      syn::Fields::Named(_) => Fields::Named(read),
      syn::Fields::Unnamed(_) => Fields::Unnamed(read),
      syn::Fields::Unit => Fields::Unit,
    }
  };
  let body = match &input.data {
    Data::Struct(data) => Body::Struct(fields(&data.fields)),
    Data::Enum(data) => Body::Enum(
      data
        .variants
        .iter()
        .map(|variant| Variant::new(variant.ident.clone(), fields(&variant.fields)))
        .collect(),
    ),
    Data::Union(_) => unreachable!(),
  };
  Item::new(
    input.ident.clone(),
    input.generics.clone(),
    body,
    Paths::default(),
  )
}

fn field<'a>(fields: &'a mut Fields, name: &str) -> &'a mut Field {
  let (Fields::Named(fields) | Fields::Unnamed(fields)) = fields else {
    panic!("no fields")
  };
  fields
    .iter_mut()
    .find(|field| field.name.as_ref().is_some_and(|ident| ident == name))
    .unwrap()
}

fn rules<'a>(item: &'a mut Item, name: &str) -> &'a mut Rules {
  let Body::Struct(fields) = &mut item.body else {
    panic!("no struct")
  };
  &mut field(fields, name).rules
}

fn expr(expr: syn::Expr) -> Option<Arg> {
  Some(Arg::Expr(expr))
}

fn through(source: Option<(syn::Type, Rules)>, by: By) -> Make {
  let source = source.map(|(ty, rules)| (Layer::read(&ty, &Scope::default()), rules));
  Make::Through(Box::new(Through { source, by }))
}

fn range(range: syn::Expr) -> Rules {
  Rules {
    range: expr(range),
    ..Rules::default()
  }
}

fn main() {
  println!("cargo::rerun-if-changed=build.rs");
  let mut out = String::new();
  let mut write = |input: DeriveInput, say: fn(&mut Item)| {
    let mut item = model(&input);
    say(&mut item);
    let written = fuzzor_codegen::quickcheck::expand(&item).unwrap();
    writeln!(out, "{}\n{written}", input.to_token_stream()).unwrap();
  };

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Numbers {
        pub closed: u8,
        pub open: u64,
        pub negative: i64,
        pub float: f64,
        pub letter: char,
        pub inside: Option<Box<u8>>,
        pub all: i128,
      }
    },
    |item| {
      rules(item, "closed").range = expr(parse_quote!(1..=100));
      rules(item, "open").range = expr(parse_quote!(5..));
      rules(item, "negative").range = Some(Arg::Path(parse_quote!(crate::limits)));
      rules(item, "float").range = expr(parse_quote!(0.25..0.75));
      rules(item, "letter").range = expr(parse_quote!('a'..='z'));
      rules(item, "inside").range = expr(parse_quote!(10..20));
      rules(item, "all").range = expr(parse_quote!(..));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Lengths {
        pub list: Vec<u8>,
        pub queue: Option<VecDeque<Vec<bool>>>,
        pub text: String,
        pub set: BTreeSet<u8>,
        pub map: BTreeMap<u8, String>,
        pub fixed: ArrayVec<u16, 4>,
        pub array: [u8; 3],
      }
    },
    |item| {
      let list = rules(item, "list");
      list.len = expr(parse_quote!(2..=6));
      list.each = Some(Box::new(range(parse_quote!(1..10))));
      rules(item, "queue").len = expr(parse_quote!(..3));
      let text = rules(item, "text");
      text.len = expr(parse_quote!(1..=8));
      text.each = Some(Box::new(range(parse_quote!('ä'..='ö'))));
      let set = rules(item, "set");
      set.len = expr(parse_quote!(3..=5));
      set.each = Some(Box::new(range(parse_quote!(0..6))));
      let map = rules(item, "map");
      map.len = expr(parse_quote!(0..=4));
      map.key = Some(Box::new(range(parse_quote!(100..))));
      map.value = Some(Box::new(Rules {
        len: expr(parse_quote!(2..=2)),
        ..Rules::default()
      }));
      rules(item, "fixed").len = expr(parse_quote!(0..=4));
      rules(item, "array").each = Some(Box::new(range(parse_quote!(7..9))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Made {
        pub always: u8,
        pub called: u8,
        pub default: u8,
        pub from: Even,
        pub try_from: Even,
        pub map: Even,
        pub try_map: Even,
        pub pair: (u32, u32),
        pub each: Vec<Even>,
      }
    },
    |item| {
      rules(item, "always").make = Make::Always(Arg::Expr(parse_quote!(40 + 2)));
      rules(item, "called").make = Make::Always(Arg::Path(parse_quote!(crate::seven)));
      rules(item, "default").make = Make::Default;
      rules(item, "from").make = through(
        Some((parse_quote!(u8), range(parse_quote!(1..=3)))),
        By::From,
      );
      rules(item, "try_from").make = through(
        Some((parse_quote!(u32), Rules::default())),
        By::TryFrom { attempts: None },
      );
      rules(item, "map").make = through(
        None,
        By::Map(Arg::Expr(parse_quote!(|n: u16| Even(u32::from(n) * 2)))),
      );
      rules(item, "try_map").make = through(
        None,
        By::TryMap {
          function: Arg::Path(parse_quote!(Even::new)),
          attempts: expr(parse_quote!(200)),
        },
      );
      rules(item, "pair").make = through(None, By::Map(Arg::Path(parse_quote!(crate::ordered))));
      rules(item, "each").each = Some(Box::new(Rules {
        make: through(Some((parse_quote!(u8), Rules::default())), By::From),
        ..Rules::default()
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Impossible {
        pub never: u8,
      }
    },
    |item| {
      rules(item, "never").make = through(
        None,
        By::TryMap {
          function: Arg::Expr(parse_quote!(|_: u8| Option::<u8>::None)),
          attempts: expr(parse_quote!(5)),
        },
      );
    },
  );

  write(
    parse_quote! {
      /// `start <= end`
      #[derive(Clone, Debug, PartialEq)]
      pub struct Span {
        pub start: u32,
        pub end: u32,
      }
    },
    |item| {
      item.make = through(
        Some((parse_quote!((u32, u32)), Rules::default())),
        By::Map(Arg::Expr(parse_quote!(|(a, b): (u32, u32)| {
          Span {
            start: a.min(b),
            end: a.max(b),
          }
        }))),
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum Weighted { Never, Seldom(u8), Often { n: u8 }, Skipped }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(0));
      variants[2].weight = expr(parse_quote!(9));
      field(&mut variants[2].fields, "n").rules.range = expr(parse_quote!(3..=5));
      variants[3].skip = true;
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Grouped {
        pub n: u8,
        pub list: Vec<u8>,
      }
    },
    |item| {
      rules(item, "n").range = expr(parse_quote!(0..10));
      let Body::Struct(fields) = &mut item.body else {
        unreachable!()
      };
      field(fields, "n").groups.quickcheck = Group {
        rules: range(parse_quote!(50..60)),
        ..Group::default()
      };
      let list = field(fields, "list");
      list.rules.len = expr(parse_quote!(3..=3));
      list.groups.quickcheck.rules.each = Some(Box::new(range(parse_quote!(0..2))));
      // What another library is told does not count here.
      list.groups.arbitrary.rules.len = expr(parse_quote!(9..=9));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Limited {
        pub weight: u8,
        pub inner: Vec<(u8, Limited)>,
        pub named: BTreeMap<String, Option<Box<Limited>>>,
      }
    },
    |item| {
      rules(item, "weight").range = expr(parse_quote!(1..=9));
      rules(item, "inner").len = expr(parse_quote!(0..=3));
      let named = rules(item, "named");
      named.len = expr(parse_quote!(..=2));
      named.key = Some(Box::new(Rules {
        len: expr(parse_quote!(3..=3)),
        ..Rules::default()
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Generic<T: Ord, const N: usize> {
        pub list: Vec<T>,
        pub other: ArrayVec<T, N>,
        pub next: Option<Box<Generic<T, N>>>,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(1..=2));
      rules(item, "other").len = expr(parse_quote!(0..=N));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Own {
        pub path: String,
        pub closure: u8,
        pub inner: Vec<Own>,
      }
    },
    |item| {
      let Body::Struct(fields) = &mut item.body else {
        unreachable!()
      };
      field(fields, "path").groups.quickcheck = Group {
        generate: Some(Arg::Path(parse_quote!(crate::hello))),
        shrink: Some(Arg::Path(parse_quote!(crate::to_empty))),
        ..Group::default()
      };
      field(fields, "closure").groups.quickcheck = Group {
        generate: expr(parse_quote!(|g| g.size().min(9) as u8)),
        shrink: expr(parse_quote!(|n| Box::new(n.checked_sub(1).into_iter()))),
        ..Group::default()
      };
      let inner = field(fields, "inner");
      inner.recursive = true;
      inner.groups.quickcheck.generate = expr(parse_quote!(|g| {
        if g.size() < 2 {
          vec![]
        } else {
          vec![fuzzor::quickcheck::Arbitrary::arbitrary(g)]
        }
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum WeightedTree {
        Empty,
        Forest(Vec<WeightedTree>),
        Pair(Box<WeightedTree>, Box<WeightedTree>),
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(0));
      variants[1].weight = expr(parse_quote!(1));
      variants[2].weight = expr(parse_quote!(9));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ThroughTree(pub Vec<ThroughTree>);
    },
    |item| {
      let scope = Scope {
        name: Some(&item.name),
        generics: Some(&item.generics),
        recursive: Recursive::Inferred,
      };
      let source = Layer::read(&parse_quote!(Vec<ThroughTree>), &scope);
      let rules = Rules {
        len: expr(parse_quote!(0..=4)),
        ..Rules::default()
      };
      item.make = Make::Through(Box::new(Through {
        source: Some((source, rules)),
        by: By::Map(Arg::Path(parse_quote!(ThroughTree))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Blocks {
        pub items: ArrayVec<[u8; 4], 8>,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct LibraryBounded<T> {
        pub value: T,
      }
    },
    |item| {
      item.groups.quickcheck.bounds = vec![parse_quote!(T: ::fuzzor::quickcheck::Arbitrary)];
      rules(item, "value").make = Make::Through(Box::new(Through {
        source: None,
        by: By::Map(Arg::Path(parse_quote!(core::convert::identity::<T>))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub struct Queue<T> {
        pub items: BinaryHeap<T>,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ThinBlocks {
        pub items: ThinVec<[u8; 4]>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct RangedKeyTree {
        pub children: BTreeMap<Id, RangedKeyTree>,
      }
    },
    |item| {
      mark_recursive(item, "children", Recursive::Yes);
      rules(item, "children").key = Some(Box::new(range(parse_quote!(1..=9))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct CustomHashCollections {
        pub map: HashMap<u8, u16, BuildHasherDefault<DefaultHasher>>,
        pub set: HashSet<u8, BuildHasherDefault<DefaultHasher>>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Seen<T, S>(pub IndexSet<T, S>);
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct LongRanges {
        pub list: Vec<u8>,
        pub text: String,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(128..=256));
      rules(item, "text").len = expr(parse_quote!(128..=256));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtA {
        Expr(Box<StmtExprA>),
        Shared(SharedPtr<StmtA>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Expr"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtExprA {
        Lit(u8),
        Block(Vec<StmtA>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtB {
        Shared(SharedPtr<StmtB>),
        Expr(Box<StmtExprB>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Expr"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtExprB {
        Lit(u8),
        Block(Vec<StmtB>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct FixedLabel {
        pub text: heapless::String<8>,
      }
    },
    |item| {
      rules(item, "text").len = expr(parse_quote!(0..=8));
    },
  );

  let path = Path::new(&env::var("OUT_DIR").unwrap()).join("words.rs");
  fs::write(path, out).unwrap();

  let mut arb_out = String::new();
  write_arbitrary(&mut arb_out);
  let arb_path = Path::new(&env::var("OUT_DIR").unwrap()).join("arbitrary_words.rs");
  fs::write(arb_path, arb_out).unwrap();

  let mut prop_out = String::new();
  write_proptest(&mut prop_out);
  let prop_path = Path::new(&env::var("OUT_DIR").unwrap()).join("proptest_words.rs");
  fs::write(prop_path, prop_out).unwrap();

  let mut rand_out = String::new();
  write_rand(&mut rand_out);
  let rand_path = Path::new(&env::var("OUT_DIR").unwrap()).join("rand_words.rs");
  fs::write(rand_path, rand_out).unwrap();
}

fn mark_recursive(item: &mut Item, name: &str, mode: Recursive) {
  let scope = Scope {
    name: Some(&item.name),
    generics: Some(&item.generics),
    recursive: mode,
  };
  let update = |fields: &mut Fields| {
    let f = field(fields, name);
    f.layer = Layer::read(&f.layer.ty, &scope);
    f.recursive = matches!(mode, Recursive::Yes | Recursive::List);
  };
  match &mut item.body {
    Body::Struct(fields) => update(fields),
    Body::Enum(variants) => {
      for v in variants {
        if let Fields::Named(fs) = &mut v.fields {
          if let Some(f) = fs
            .iter_mut()
            .find(|f| f.name.as_ref().is_some_and(|ident| ident == name))
          {
            f.layer = Layer::read(&f.layer.ty, &scope);
            f.recursive = matches!(mode, Recursive::Yes | Recursive::List);
          }
        }
      }
    }
  }
}

fn mark_unnamed_recursive(item: &mut Item, variant: Option<&str>, index: usize, mode: Recursive) {
  let scope = Scope {
    name: Some(&item.name),
    generics: Some(&item.generics),
    recursive: mode,
  };
  let update = |fields: &mut Fields| {
    let Fields::Unnamed(fs) = fields else {
      panic!("expected unnamed fields");
    };
    let f = &mut fs[index];
    f.layer = Layer::read(&f.layer.ty, &scope);
    f.recursive = matches!(mode, Recursive::Yes | Recursive::List);
  };
  match (&mut item.body, variant) {
    (Body::Struct(fields), None) => update(fields),
    (Body::Enum(variants), Some(vname)) => {
      let v = variants.iter_mut().find(|v| v.name == vname).unwrap();
      update(&mut v.fields);
    }
    _ => panic!("mismatched variant/body"),
  }
}

fn write_arbitrary(out: &mut String) {
  let mut write = |input: DeriveInput, say: fn(&mut Item)| {
    let mut item = model(&input);
    say(&mut item);
    let written = fuzzor_codegen::arbitrary::expand(&item).unwrap();
    writeln!(out, "{}\n{written}", input.to_token_stream()).unwrap();
  };

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Numbers {
        pub closed: u8,
        pub open: u64,
        pub negative: i64,
        pub float: f64,
        pub letter: char,
        pub inside: Option<Box<u8>>,
        pub all: i128,
      }
    },
    |item| {
      rules(item, "closed").range = expr(parse_quote!(1..=100));
      rules(item, "open").range = expr(parse_quote!(5..));
      rules(item, "negative").range = Some(Arg::Path(parse_quote!(limits)));
      rules(item, "float").range = expr(parse_quote!(0.25..0.75));
      rules(item, "letter").range = expr(parse_quote!('a'..='z'));
      rules(item, "inside").range = expr(parse_quote!(10..20));
      rules(item, "all").range = expr(parse_quote!(..));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Lengths {
        pub list: Vec<u8>,
        pub queue: Option<VecDeque<Vec<bool>>>,
        pub text: String,
        pub set: BTreeSet<u8>,
        pub map: BTreeMap<u8, String>,
        pub fixed: ArrayVec<u16, 4>,
        pub array: [u8; 3],
      }
    },
    |item| {
      let list = rules(item, "list");
      list.len = expr(parse_quote!(2..=6));
      list.each = Some(Box::new(range(parse_quote!(1..10))));
      rules(item, "queue").len = expr(parse_quote!(..3));
      let text = rules(item, "text");
      text.len = expr(parse_quote!(1..=8));
      text.each = Some(Box::new(range(parse_quote!('ä'..='ö'))));
      let set = rules(item, "set");
      set.len = expr(parse_quote!(3..=5));
      set.each = Some(Box::new(range(parse_quote!(0..6))));
      let map = rules(item, "map");
      map.len = expr(parse_quote!(0..=4));
      map.key = Some(Box::new(range(parse_quote!(100..))));
      map.value = Some(Box::new(Rules {
        len: expr(parse_quote!(2..=2)),
        ..Rules::default()
      }));
      rules(item, "fixed").len = expr(parse_quote!(0..=4));
      rules(item, "array").each = Some(Box::new(range(parse_quote!(7..9))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Made {
        pub always: u8,
        pub called: u8,
        pub default: u8,
        pub from: Even,
        pub try_from: Even,
        pub map: Even,
        pub try_map: Even,
        pub pair: (u32, u32),
        pub each: Vec<Even>,
      }
    },
    |item| {
      rules(item, "always").make = Make::Always(Arg::Expr(parse_quote!(40 + 2)));
      rules(item, "called").make = Make::Always(Arg::Path(parse_quote!(seven)));
      rules(item, "default").make = Make::Default;
      rules(item, "from").make = through(
        Some((parse_quote!(u8), range(parse_quote!(1..=3)))),
        By::From,
      );
      rules(item, "try_from").make = through(
        Some((parse_quote!(u32), Rules::default())),
        By::TryFrom { attempts: None },
      );
      rules(item, "map").make = through(
        None,
        By::Map(Arg::Expr(parse_quote!(|n: u16| Even(u32::from(n) * 2)))),
      );
      rules(item, "try_map").make = through(
        None,
        By::TryMap {
          function: Arg::Path(parse_quote!(Even::new)),
          attempts: expr(parse_quote!(200)),
        },
      );
      rules(item, "pair").make = through(None, By::Map(Arg::Path(parse_quote!(ordered))));
      rules(item, "each").each = Some(Box::new(Rules {
        make: through(Some((parse_quote!(u8), Rules::default())), By::From),
        ..Rules::default()
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Impossible {
        pub never: u8,
      }
    },
    |item| {
      rules(item, "never").make = through(
        None,
        By::TryMap {
          function: Arg::Expr(parse_quote!(|_: u8| Option::<u8>::None)),
          attempts: expr(parse_quote!(5)),
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ImpossibleTryFrom {
        pub never: NeverFrom,
      }
    },
    |item| {
      rules(item, "never").make = through(
        Some((parse_quote!(u8), Rules::default())),
        By::TryFrom {
          attempts: expr(parse_quote!(4)),
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Span {
        pub start: u32,
        pub end: u32,
      }
    },
    |item| {
      item.make = through(
        Some((parse_quote!((u32, u32)), Rules::default())),
        By::Map(Arg::Expr(parse_quote!(|(a, b): (u32, u32)| {
          Span {
            start: a.min(b),
            end: a.max(b),
          }
        }))),
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum Weighted { Never, Seldom(u8), Often { n: u8 }, Skipped }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(0));
      variants[2].weight = expr(parse_quote!(9));
      field(&mut variants[2].fields, "n").rules.range = expr(parse_quote!(3..=5));
      variants[3].skip = true;
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Grouped {
        pub n: u8,
        pub list: Vec<u8>,
      }
    },
    |item| {
      rules(item, "n").range = expr(parse_quote!(0..10));
      let Body::Struct(fields) = &mut item.body else {
        unreachable!()
      };
      field(fields, "n").groups.arbitrary = Group {
        rules: range(parse_quote!(50..60)),
        ..Group::default()
      };
      let list = field(fields, "list");
      list.rules.len = expr(parse_quote!(3..=3));
      list.groups.arbitrary.rules.each = Some(Box::new(range(parse_quote!(0..2))));
      list.groups.quickcheck.rules.len = expr(parse_quote!(9..=9));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Limited {
        pub weight: u8,
        pub inner: Vec<(u8, Limited)>,
        pub named: BTreeMap<String, Option<Box<Limited>>>,
      }
    },
    |item| {
      rules(item, "weight").range = expr(parse_quote!(1..=9));
      rules(item, "inner").len = expr(parse_quote!(0..=3));
      let named = rules(item, "named");
      named.len = expr(parse_quote!(..=2));
      named.key = Some(Box::new(Rules {
        len: expr(parse_quote!(3..=3)),
        ..Rules::default()
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Generic<T: Ord, const N: usize> {
        pub list: Vec<T>,
        pub other: ArrayVec<T, N>,
        pub next: Option<Box<Generic<T, N>>>,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(1..=2));
      rules(item, "other").len = expr(parse_quote!(0..=N));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Own {
        pub path: String,
        pub closure: u8,
        pub inner: Vec<Own>,
      }
    },
    |item| {
      let Body::Struct(fields) = &mut item.body else {
        unreachable!()
      };
      field(fields, "path").groups.arbitrary = Group {
        generate: Some(Arg::Path(parse_quote!(hello))),
        ..Group::default()
      };
      field(fields, "closure").groups.arbitrary = Group {
        generate: expr(parse_quote!(|u| u.int_in_range(0..=9))),
        ..Group::default()
      };
      let inner = field(fields, "inner");
      inner.recursive = true;
      inner.groups.arbitrary.generate = expr(parse_quote!(|u| {
        if u.is_empty() {
          Ok(vec![])
        } else {
          Ok(vec![fuzzor::arbitrary::Arbitrary::arbitrary(u)?])
        }
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum WeightedTree {
        Empty,
        Forest(Vec<WeightedTree>),
        Pair(Box<WeightedTree>, Box<WeightedTree>),
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(0));
      variants[1].weight = expr(parse_quote!(1));
      variants[2].weight = expr(parse_quote!(9));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ThroughTree(pub Vec<ThroughTree>);
    },
    |item| {
      let scope = Scope {
        name: Some(&item.name),
        generics: Some(&item.generics),
        recursive: Recursive::Inferred,
      };
      let source = Layer::read(&parse_quote!(Vec<ThroughTree>), &scope);
      let rules = Rules {
        len: expr(parse_quote!(0..=4)),
        ..Rules::default()
      };
      item.make = Make::Through(Box::new(Through {
        source: Some((source, rules)),
        by: By::Map(Arg::Path(parse_quote!(ThroughTree))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Blocks {
        pub items: ArrayVec<[u8; 4], 8>,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct LibraryBounded<T> {
        pub value: T,
      }
    },
    |item| {
      item.groups.arbitrary.bounds =
        vec![parse_quote!(T: ::fuzzor::arbitrary::Arbitrary<'__fuzzor_a>)];
      rules(item, "value").make = Make::Through(Box::new(Through {
        source: None,
        by: By::Map(Arg::Path(parse_quote!(core::convert::identity::<T>))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub struct Queue<T> {
        pub items: BinaryHeap<T>,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ThinBlocks {
        pub items: ThinVec<[u8; 4]>,
      }
    },
    |_| {},
  );

  // Mutual & indirect recursion (marked via model).
  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct A {
        pub bs: Vec<B>,
      }
    },
    |item| mark_recursive(item, "bs", Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct B {
        pub a: Option<Box<A>>,
        pub c: Vec<A>,
      }
    },
    |item| {
      mark_recursive(item, "a", Recursive::Yes);
      mark_recursive(item, "c", Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Call {
        pub callee: Expr,
        pub args: Vec<Expr>,
      }
    },
    |item| {
      mark_recursive(item, "callee", Recursive::Yes);
      mark_recursive(item, "args", Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum Expr {
        Call(Box<Call>),
        Neg(Box<Expr>),
        Lit(u32),
        Add { left: Box<Expr>, right: Box<Self> },
      }
    },
    |item| mark_unnamed_recursive(item, Some("Call"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum IfBlock {
        If(Box<Conditional>),
        Block(Box<Block>),
      }
    },
    |item| {
      mark_unnamed_recursive(item, Some("If"), 0, Recursive::Yes);
      mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Conditional(pub IfBlock, pub IfBlock, pub IfBlock);
    },
    |item| {
      mark_unnamed_recursive(item, None, 0, Recursive::Yes);
      mark_unnamed_recursive(item, None, 1, Recursive::Yes);
      mark_unnamed_recursive(item, None, 2, Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Block(pub Vec<IfBlock>);
    },
    |item| mark_unnamed_recursive(item, None, 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Page<T> {
        pub items: Vec<T>,
        pub total: u32,
      }
    },
    |item| mark_recursive(item, "items", Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Paged {
        pub next: Page<Paged>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Aliased {
        pub inner: Several<Option<Aliased>>,
      }
    },
    |item| mark_recursive(item, "inner", Recursive::List),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Same {
        pub other: other::Same,
        pub all: Vec<other::Same>,
      }
    },
    |item| mark_recursive(item, "other", Recursive::No),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub enum Endless {
        Step(Box<EndlessStep>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Step"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub struct EndlessStep(pub Box<Endless>);
    },
    |item| mark_unnamed_recursive(item, None, 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct BorrowedWords<'a> {
        pub text: &'a str,
        pub bytes: &'a [u8],
        pub cow: Cow<'a, str>,
        pub num: u8,
        pub next: Option<Box<BorrowedWords<'a>>>,
      }
    },
    |item| {
      rules(item, "num").range = expr(parse_quote!(10..=20));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct BorrowedGeneric<'a, T> {
        pub label: &'a str,
        pub value: T,
        pub children: Vec<BorrowedGeneric<'a, T>>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct TwoLifetimes<'a, 'b, T> {
        pub left: &'a str,
        pub right: &'b [u8],
        pub tag: T,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct CommonBounded<T> {
        pub value: T,
      }
    },
    |item| {
      item.bounds = vec![parse_quote!(T: ::core::default::Default)];
      rules(item, "value").make = Make::Default;
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct WholeGen {
        pub tag: u8,
      }
    },
    |item| {
      item.groups.arbitrary.generate = expr(parse_quote!(|_| Ok(WholeGen { tag: 77 })));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum VariantGroupDemo {
        Off,
        Custom(u8),
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].groups.arbitrary.weight = expr(parse_quote!(0));
      variants[1].groups.arbitrary.weight = expr(parse_quote!(1));
      variants[1].groups.arbitrary.generate =
        expr(parse_quote!(|_| Ok(VariantGroupDemo::Custom(99))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct RangedKeyTree {
        pub children: BTreeMap<Id, RangedKeyTree>,
      }
    },
    |item| {
      mark_recursive(item, "children", Recursive::Yes);
      rules(item, "children").key = Some(Box::new(range(parse_quote!(1..=9))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct CustomHashCollections {
        pub map: HashMap<u8, u16, BuildHasherDefault<DefaultHasher>>,
        pub set: HashSet<u8, BuildHasherDefault<DefaultHasher>>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Seen<T, S>(pub IndexSet<T, S>);
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ManyVecKeys {
        pub map: BTreeMap<Vec<u8>, u8>,
      }
    },
    |item| {
      rules(item, "map").len = expr(parse_quote!(64..=64));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct LongRanges {
        pub list: Vec<u8>,
        pub text: String,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(128..=256));
      rules(item, "text").len = expr(parse_quote!(128..=256));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Copy, Debug, PartialEq, Eq)]
      pub enum Mode {
        First,
        Second,
        Third,
        Fourth,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct VecBeforeMode {
        pub items: Vec<u32>,
        pub mode: Mode,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(1..));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct NamedFrom {
        pub name: NonEmptyName,
        pub age: u8,
      }
    },
    |item| {
      rules(item, "name").make = through(
        Some((parse_quote!(String), Rules::default())),
        By::TryFrom { attempts: None },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct NamedMap {
        pub name: NonEmptyName,
        pub age: u8,
      }
    },
    |item| {
      rules(item, "name").make = through(
        Some((parse_quote!(String), Rules::default())),
        By::TryMap {
          function: Arg::Path(parse_quote!(NonEmptyName::parse)),
          attempts: None,
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct AsciiText {
        pub limited: String,
        pub ranged: String,
      }
    },
    |item| {
      rules(item, "limited").len = expr(parse_quote!(1..=20));
      let ranged = rules(item, "ranged");
      ranged.len = expr(parse_quote!(1..=8));
      ranged.each = Some(Box::new(range(parse_quote!('ä'..='ö'))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Pair {
        pub id: Uuid,
        pub left: Option<Box<Pair>>,
        pub right: Option<Box<Pair>>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct PlainUuid {
        pub id: Uuid,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Folder {
        pub name: NonEmptyName,
        pub children: Vec<Folder>,
      }
    },
    |item| {
      rules(item, "name").make = through(
        Some((parse_quote!(String), Rules::default())),
        By::TryFrom { attempts: None },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct MappedFolder {
        pub name: NonEmptyName,
        pub children: Vec<MappedFolder>,
      }
    },
    |item| {
      rules(item, "name").make = through(
        Some((parse_quote!(String), Rules::default())),
        By::TryMap {
          function: Arg::Path(parse_quote!(NonEmptyName::parse)),
          attempts: None,
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Debug)]
      pub enum StmtA {
        Expr(Box<StmtExprA>),
        Shared(Arc<Mutex<StmtA>>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Expr"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Debug)]
      pub enum StmtExprA {
        Lit(u8),
        Block(Vec<StmtA>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Debug)]
      pub enum StmtB {
        Shared(Arc<Mutex<StmtB>>),
        Expr(Box<StmtExprB>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Expr"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Debug)]
      pub enum StmtExprB {
        Lit(u8),
        Block(Vec<StmtB>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct FixedLabel {
        pub text: heapless::String<8>,
      }
    },
    |item| {
      rules(item, "text").len = expr(parse_quote!(0..=8));
    },
  );
}

fn write_proptest(out: &mut String) {
  let mut write = |input: DeriveInput, say: fn(&mut Item)| {
    let mut item = model(&input);
    say(&mut item);
    let written = fuzzor_codegen::proptest::expand(&item).unwrap();
    writeln!(out, "{}\n{written}", input.to_token_stream()).unwrap();
  };

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Numbers {
        pub closed: u8,
        pub open: u64,
        pub negative: i64,
        pub float: f64,
        pub letter: char,
        pub inside: Option<Box<u8>>,
        pub all: i128,
      }
    },
    |item| {
      rules(item, "closed").range = expr(parse_quote!(1..=100));
      rules(item, "open").range = expr(parse_quote!(5..));
      rules(item, "negative").range = Some(Arg::Path(parse_quote!(limits)));
      rules(item, "float").range = expr(parse_quote!(0.25..0.75));
      rules(item, "letter").range = expr(parse_quote!('a'..='z'));
      rules(item, "inside").range = expr(parse_quote!(10..20));
      rules(item, "all").range = expr(parse_quote!(..));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Lengths {
        pub list: Vec<u8>,
        pub queue: Option<VecDeque<Vec<bool>>>,
        pub text: String,
        pub set: BTreeSet<u8>,
        pub map: BTreeMap<u8, String>,
        pub fixed: ArrayVec<u16, 4>,
        pub array: [u8; 3],
      }
    },
    |item| {
      let list = rules(item, "list");
      list.len = expr(parse_quote!(2..=6));
      list.each = Some(Box::new(range(parse_quote!(1..10))));
      rules(item, "queue").len = expr(parse_quote!(..3));
      let text = rules(item, "text");
      text.len = expr(parse_quote!(1..=8));
      text.each = Some(Box::new(range(parse_quote!('ä'..='ö'))));
      let set = rules(item, "set");
      set.len = expr(parse_quote!(3..=5));
      set.each = Some(Box::new(range(parse_quote!(0..6))));
      let map = rules(item, "map");
      map.len = expr(parse_quote!(0..=4));
      map.key = Some(Box::new(range(parse_quote!(100..))));
      map.value = Some(Box::new(Rules {
        len: expr(parse_quote!(2..=2)),
        ..Rules::default()
      }));
      rules(item, "fixed").len = expr(parse_quote!(0..=4));
      rules(item, "array").each = Some(Box::new(range(parse_quote!(7..9))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Made {
        pub always: u8,
        pub called: u8,
        pub default: u8,
        pub from: Even,
        pub try_from: Even,
        pub map: Even,
        pub try_map: Even,
        pub pair: (u32, u32),
        pub each: Vec<Even>,
      }
    },
    |item| {
      rules(item, "always").make = Make::Always(Arg::Expr(parse_quote!(40 + 2)));
      rules(item, "called").make = Make::Always(Arg::Path(parse_quote!(seven)));
      rules(item, "default").make = Make::Default;
      rules(item, "from").make = through(
        Some((parse_quote!(u8), range(parse_quote!(1..=3)))),
        By::From,
      );
      rules(item, "try_from").make = through(
        Some((parse_quote!(u32), Rules::default())),
        By::TryFrom { attempts: None },
      );
      rules(item, "map").make = through(
        None,
        By::Map(Arg::Expr(parse_quote!(|n: u16| Even(u32::from(n) * 2)))),
      );
      rules(item, "try_map").make = through(
        None,
        By::TryMap {
          function: Arg::Path(parse_quote!(Even::new)),
          attempts: expr(parse_quote!(200)),
        },
      );
      rules(item, "pair").make = through(None, By::Map(Arg::Path(parse_quote!(ordered))));
      rules(item, "each").each = Some(Box::new(Rules {
        make: through(Some((parse_quote!(u8), Rules::default())), By::From),
        ..Rules::default()
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Impossible {
        pub never: u8,
      }
    },
    |item| {
      rules(item, "never").make = through(
        None,
        By::TryMap {
          function: Arg::Expr(parse_quote!(|_: u8| Option::<u8>::None)),
          attempts: expr(parse_quote!(5)),
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ImpossibleTryFrom {
        pub never: NeverFrom,
      }
    },
    |item| {
      rules(item, "never").make = through(
        Some((parse_quote!(u8), Rules::default())),
        By::TryFrom {
          attempts: expr(parse_quote!(4)),
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ImpossibleSet {
        pub set: BTreeSet<bool>,
      }
    },
    |item| {
      rules(item, "set").len = expr(parse_quote!(5..=5));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Span {
        pub start: u32,
        pub end: u32,
      }
    },
    |item| {
      item.make = through(
        Some((parse_quote!((u32, u32)), Rules::default())),
        By::Map(Arg::Expr(parse_quote!(|(a, b): (u32, u32)| {
          Span {
            start: a.min(b),
            end: a.max(b),
          }
        }))),
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum Weighted { Never, Seldom(u8), Often { n: u8 }, Skipped }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(0));
      variants[2].weight = expr(parse_quote!(9));
      field(&mut variants[2].fields, "n").rules.range = expr(parse_quote!(3..=5));
      variants[3].skip = true;
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Grouped {
        pub n: u8,
        pub list: Vec<u8>,
      }
    },
    |item| {
      rules(item, "n").range = expr(parse_quote!(0..10));
      let Body::Struct(fields) = &mut item.body else {
        unreachable!()
      };
      field(fields, "n").groups.proptest = Group {
        rules: range(parse_quote!(50..60)),
        ..Group::default()
      };
      let list = field(fields, "list");
      list.rules.len = expr(parse_quote!(3..=3));
      list.groups.proptest.rules.each = Some(Box::new(range(parse_quote!(0..2))));
      list.groups.quickcheck.rules.len = expr(parse_quote!(9..=9));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Limited {
        pub weight: u8,
        pub inner: Vec<(u8, Limited)>,
        pub named: BTreeMap<String, Option<Box<Limited>>>,
      }
    },
    |item| {
      rules(item, "weight").range = expr(parse_quote!(1..=9));
      rules(item, "inner").len = expr(parse_quote!(0..=3));
      let named = rules(item, "named");
      named.len = expr(parse_quote!(..=2));
      named.key = Some(Box::new(Rules {
        len: expr(parse_quote!(3..=3)),
        ..Rules::default()
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Generic<T: Ord, const N: usize> {
        pub list: Vec<T>,
        pub other: ArrayVec<T, N>,
        pub next: Option<Box<Generic<T, N>>>,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(1..=2));
      rules(item, "other").len = expr(parse_quote!(0..=N));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Own {
        pub path: String,
        pub expr_field: u8,
        pub inner: Vec<Own>,
      }
    },
    |item| {
      let Body::Struct(fields) = &mut item.body else {
        unreachable!()
      };
      field(fields, "path").groups.proptest = Group {
        generate: Some(Arg::Path(parse_quote!(hello))),
        ..Group::default()
      };
      field(fields, "expr_field").groups.proptest = Group {
        generate: expr(parse_quote!(0..=9u8)),
        ..Group::default()
      };
      let inner = field(fields, "inner");
      inner.recursive = true;
      inner.groups.proptest.generate = expr(parse_quote!(|b: fuzzor::Budget| {
        use fuzzor::proptest::{arbitrary::any_with, strategy::Strategy};
        if b.get() < 2 {
          fuzzor::proptest::strategy::Just(vec![]).boxed()
        } else {
          any_with::<Own>(fuzzor::Budget::new(b.get() / 2))
            .prop_map(|v| vec![v])
            .boxed()
        }
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum WeightedTree {
        Empty,
        Forest(Vec<WeightedTree>),
        Pair(Box<WeightedTree>, Box<WeightedTree>),
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(0));
      variants[1].weight = expr(parse_quote!(1));
      variants[2].weight = expr(parse_quote!(9));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ThroughTree(pub Vec<ThroughTree>);
    },
    |item| {
      let scope = Scope {
        name: Some(&item.name),
        generics: Some(&item.generics),
        recursive: Recursive::Inferred,
      };
      let source = Layer::read(&parse_quote!(Vec<ThroughTree>), &scope);
      let rules = Rules {
        len: expr(parse_quote!(0..=4)),
        ..Rules::default()
      };
      item.make = Make::Through(Box::new(Through {
        source: Some((source, rules)),
        by: By::Map(Arg::Path(parse_quote!(ThroughTree))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Blocks {
        pub items: ArrayVec<[u8; 4], 8>,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct LibraryBounded<T> {
        pub value: T,
      }
    },
    |item| {
      item.groups.proptest.bounds = vec![
        parse_quote!(T: ::fuzzor::proptest::arbitrary::Arbitrary + 'static),
        parse_quote!(<T as ::fuzzor::proptest::arbitrary::Arbitrary>::Strategy: 'static),
      ];
      rules(item, "value").make = Make::Through(Box::new(Through {
        source: None,
        by: By::Map(Arg::Path(parse_quote!(core::convert::identity::<T>))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub struct Queue<T> {
        pub items: BinaryHeap<T>,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ThinBlocks {
        pub items: ThinVec<[u8; 4]>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct CommonBounded<T> {
        pub value: T,
      }
    },
    |item| {
      item.bounds = vec![parse_quote!(T: ::core::default::Default + ::core::fmt::Debug + 'static)];
      rules(item, "value").make = Make::Default;
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct WholeGen {
        pub tag: u8,
      }
    },
    |item| {
      item.groups.proptest.generate =
        expr(parse_quote!(fuzzor::proptest::strategy::Just(WholeGen {
          tag: 77
        })));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum VariantGroupDemo {
        Off,
        Custom(u8),
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].groups.proptest.weight = expr(parse_quote!(0));
      variants[1].groups.proptest.weight = expr(parse_quote!(1));
      variants[1].groups.proptest.generate = expr(parse_quote!(fuzzor::proptest::strategy::Just(
        VariantGroupDemo::Custom(99)
      )));
    },
  );

  // Mutual & indirect recursion.
  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct A {
        pub bs: Vec<B>,
      }
    },
    |item| mark_recursive(item, "bs", Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct B {
        pub a: Option<Box<A>>,
        pub c: Vec<A>,
      }
    },
    |item| {
      mark_recursive(item, "a", Recursive::Yes);
      mark_recursive(item, "c", Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Call {
        pub callee: Expr,
        pub args: Vec<Expr>,
      }
    },
    |item| {
      mark_recursive(item, "callee", Recursive::Yes);
      mark_recursive(item, "args", Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum Expr {
        Call(Box<Call>),
        Neg(Box<Expr>),
        Lit(u32),
        Add { left: Box<Expr>, right: Box<Self> },
      }
    },
    |item| mark_unnamed_recursive(item, Some("Call"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum IfBlock {
        If(Box<Conditional>),
        Block(Box<Block>),
      }
    },
    |item| {
      mark_unnamed_recursive(item, Some("If"), 0, Recursive::Yes);
      mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Conditional(pub IfBlock, pub IfBlock, pub IfBlock);
    },
    |item| {
      mark_unnamed_recursive(item, None, 0, Recursive::Yes);
      mark_unnamed_recursive(item, None, 1, Recursive::Yes);
      mark_unnamed_recursive(item, None, 2, Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Block(pub Vec<IfBlock>);
    },
    |item| mark_unnamed_recursive(item, None, 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Page<T> {
        pub items: Vec<T>,
        pub total: u32,
      }
    },
    |item| mark_recursive(item, "items", Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Paged {
        pub next: Page<Paged>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Aliased {
        pub inner: Several<Option<Aliased>>,
      }
    },
    |item| mark_recursive(item, "inner", Recursive::List),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Same {
        pub other: other::Same,
        pub all: Vec<other::Same>,
      }
    },
    |item| mark_recursive(item, "other", Recursive::No),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub enum Endless {
        Step(Box<EndlessStep>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Step"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub struct EndlessStep(pub Box<Endless>);
    },
    |item| mark_unnamed_recursive(item, None, 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct NonRecLenInRec {
        pub list: Vec<u8>,
        pub set: BTreeSet<u8>,
        pub map: BTreeMap<u8, u8>,
        pub next: Option<Box<NonRecLenInRec>>,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(1..=2));
      rules(item, "set").len = expr(parse_quote!(1..=2));
      rules(item, "map").len = expr(parse_quote!(1..=2));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct RangedKeyTree {
        pub children: BTreeMap<Id, RangedKeyTree>,
      }
    },
    |item| {
      mark_recursive(item, "children", Recursive::Yes);
      rules(item, "children").key = Some(Box::new(range(parse_quote!(1..=9))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct CustomHashCollections {
        pub map: HashMap<u8, u16, BuildHasherDefault<DefaultHasher>>,
        pub set: HashSet<u8, BuildHasherDefault<DefaultHasher>>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Seen<T, S>(pub IndexSet<T, S>);
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ManyVecKeys {
        pub map: BTreeMap<Vec<u8>, u8>,
      }
    },
    |item| {
      rules(item, "map").len = expr(parse_quote!(64..=64));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct LongRanges {
        pub list: Vec<u8>,
        pub text: String,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(128..=256));
      rules(item, "text").len = expr(parse_quote!(128..=256));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct TypedSource {
        pub text_len: usize,
        pub byte_size: usize,
        pub non_empty_len: usize,
      }
    },
    |item| {
      rules(item, "text_len").make = through(
        Some((parse_quote!(String), Rules::default())),
        By::Map(Arg::Expr(parse_quote!(|s| s.len()))),
      );
      rules(item, "byte_size").make = through(
        Some((parse_quote!(u8), range(parse_quote!(0..=5)))),
        By::Map(Arg::Expr(parse_quote!(|n| core::mem::size_of_val(&n)))),
      );
      rules(item, "non_empty_len").make = through(
        Some((
          parse_quote!(String),
          Rules {
            len: expr(parse_quote!(1..=5)),
            ..Rules::default()
          },
        )),
        By::TryMap {
          function: Arg::Expr(parse_quote!(|s| Some(s.len()))),
          attempts: None,
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct OpenLenTree(pub Vec<OpenLenTree>);
    },
    |item| {
      let Body::Struct(Fields::Unnamed(fields)) = &mut item.body else {
        unreachable!()
      };
      fields[0].rules.len = expr(parse_quote!(0..));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct SingletonFloat {
        pub f64_val: f64,
        pub f32_val: f32,
      }
    },
    |item| {
      rules(item, "f64_val").range = expr(parse_quote!(1.0f64..=1.0));
      rules(item, "f32_val").range = expr(parse_quote!(-2.5f32..=-2.5));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum HugeWeights {
        First,
        Second,
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(2_200_000_000u32));
      variants[1].weight = expr(parse_quote!(2_200_000_000u32));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtA {
        Expr(Box<StmtExprA>),
        Shared(SharedPtr<StmtA>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Expr"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtExprA {
        Lit(u8),
        Block(Vec<StmtA>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtB {
        Shared(SharedPtr<StmtB>),
        Expr(Box<StmtExprB>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Expr"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtExprB {
        Lit(u8),
        Block(Vec<StmtB>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct FixedLabel {
        pub text: heapless::String<8>,
      }
    },
    |item| {
      rules(item, "text").len = expr(parse_quote!(0..=8));
    },
  );
}

fn write_rand(out: &mut String) {
  let mut write = |input: DeriveInput, say: fn(&mut Item)| {
    let mut item = model(&input);
    say(&mut item);
    let written = fuzzor_codegen::rand::expand(&item).unwrap();
    writeln!(out, "{}\n{written}", input.to_token_stream()).unwrap();
  };

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Numbers {
        pub closed: u8,
        pub open: u64,
        pub negative: i64,
        pub float: f64,
        pub letter: char,
        pub inside: Option<Box<u8>>,
        pub all: i128,
        pub signed_size: isize,
        pub unsigned_size: usize,
      }
    },
    |item| {
      rules(item, "closed").range = expr(parse_quote!(1..=100));
      rules(item, "open").range = expr(parse_quote!(5..));
      rules(item, "negative").range = Some(Arg::Path(parse_quote!(limits)));
      rules(item, "float").range = expr(parse_quote!(0.25..0.75));
      rules(item, "letter").range = expr(parse_quote!('a'..='z'));
      rules(item, "inside").range = expr(parse_quote!(10..20));
      rules(item, "all").range = expr(parse_quote!(..));
      rules(item, "signed_size").range = expr(parse_quote!(-50..=50));
      rules(item, "unsigned_size").range = expr(parse_quote!(10..=20));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Lengths {
        pub list: Vec<u8>,
        pub queue: Option<VecDeque<Vec<bool>>>,
        pub text: String,
        pub set: BTreeSet<u8>,
        pub map: BTreeMap<u8, String>,
        pub fixed: ArrayVec<u16, 4>,
        pub array: [u8; 3],
      }
    },
    |item| {
      let list = rules(item, "list");
      list.len = expr(parse_quote!(2..=6));
      list.each = Some(Box::new(range(parse_quote!(1..10))));
      rules(item, "queue").len = expr(parse_quote!(..3));
      let text = rules(item, "text");
      text.len = expr(parse_quote!(1..=8));
      text.each = Some(Box::new(range(parse_quote!('ä'..='ö'))));
      let set = rules(item, "set");
      set.len = expr(parse_quote!(3..=5));
      set.each = Some(Box::new(range(parse_quote!(0..6))));
      let map = rules(item, "map");
      map.len = expr(parse_quote!(0..=4));
      map.key = Some(Box::new(range(parse_quote!(100..))));
      map.value = Some(Box::new(Rules {
        len: expr(parse_quote!(2..=2)),
        ..Rules::default()
      }));
      rules(item, "fixed").len = expr(parse_quote!(0..=4));
      rules(item, "array").each = Some(Box::new(range(parse_quote!(7..9))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Made {
        pub always: u8,
        pub called: u8,
        pub default: u8,
        pub from: Even,
        pub try_from: Even,
        pub map: Even,
        pub try_map: Even,
        pub pair: (u32, u32),
        pub each: Vec<Even>,
      }
    },
    |item| {
      rules(item, "always").make = Make::Always(Arg::Expr(parse_quote!(40 + 2)));
      rules(item, "called").make = Make::Always(Arg::Path(parse_quote!(seven)));
      rules(item, "default").make = Make::Default;
      rules(item, "from").make = through(
        Some((parse_quote!(u8), range(parse_quote!(1..=3)))),
        By::From,
      );
      rules(item, "try_from").make = through(
        Some((parse_quote!(u32), Rules::default())),
        By::TryFrom { attempts: None },
      );
      rules(item, "map").make = through(
        None,
        By::Map(Arg::Expr(parse_quote!(|n: u16| Even(u32::from(n) * 2)))),
      );
      rules(item, "try_map").make = through(
        None,
        By::TryMap {
          function: Arg::Path(parse_quote!(Even::new)),
          attempts: expr(parse_quote!(200)),
        },
      );
      rules(item, "pair").make = through(None, By::Map(Arg::Path(parse_quote!(ordered))));
      rules(item, "each").each = Some(Box::new(Rules {
        make: through(Some((parse_quote!(u8), Rules::default())), By::From),
        ..Rules::default()
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Impossible {
        pub never: u8,
      }
    },
    |item| {
      rules(item, "never").make = through(
        None,
        By::TryMap {
          function: Arg::Expr(parse_quote!(|_: u8| Option::<u8>::None)),
          attempts: expr(parse_quote!(5)),
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ImpossibleTryFrom {
        pub never: NeverFrom,
      }
    },
    |item| {
      rules(item, "never").make = through(
        Some((parse_quote!(u8), Rules::default())),
        By::TryFrom {
          attempts: expr(parse_quote!(4)),
        },
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ImpossibleSet {
        pub set: BTreeSet<bool>,
      }
    },
    |item| {
      rules(item, "set").len = expr(parse_quote!(5..=5));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Span {
        pub start: u32,
        pub end: u32,
      }
    },
    |item| {
      item.make = through(
        Some((parse_quote!((u32, u32)), Rules::default())),
        By::Map(Arg::Expr(parse_quote!(|(a, b): (u32, u32)| {
          Span {
            start: a.min(b),
            end: a.max(b),
          }
        }))),
      );
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum Weighted { Never, Seldom(u8), Often { n: u8 }, Skipped }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(0));
      variants[2].weight = expr(parse_quote!(9));
      field(&mut variants[2].fields, "n").rules.range = expr(parse_quote!(3..=5));
      variants[3].skip = true;
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Grouped {
        pub n: u8,
        pub list: Vec<u8>,
      }
    },
    |item| {
      rules(item, "n").range = expr(parse_quote!(0..10));
      let Body::Struct(fields) = &mut item.body else {
        unreachable!()
      };
      field(fields, "n").groups.rand = Group {
        rules: range(parse_quote!(50..60)),
        ..Group::default()
      };
      let list = field(fields, "list");
      list.rules.len = expr(parse_quote!(3..=3));
      list.groups.rand.rules.each = Some(Box::new(range(parse_quote!(0..2))));
      list.groups.quickcheck.rules.len = expr(parse_quote!(9..=9));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Limited {
        pub weight: u8,
        pub inner: Vec<(u8, Limited)>,
        pub named: BTreeMap<String, Option<Box<Limited>>>,
      }
    },
    |item| {
      rules(item, "weight").range = expr(parse_quote!(1..=9));
      rules(item, "inner").len = expr(parse_quote!(0..=3));
      let named = rules(item, "named");
      named.len = expr(parse_quote!(..=2));
      named.key = Some(Box::new(Rules {
        len: expr(parse_quote!(3..=3)),
        ..Rules::default()
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Generic<T: Ord, const N: usize> {
        pub list: Vec<T>,
        pub other: ArrayVec<T, N>,
        pub next: Option<Box<Generic<T, N>>>,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(1..=2));
      rules(item, "other").len = expr(parse_quote!(0..=N));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Own {
        pub path: String,
        pub closure: u8,
        pub inner: Vec<Own>,
      }
    },
    |item| {
      let Body::Struct(fields) = &mut item.body else {
        unreachable!()
      };
      field(fields, "path").groups.rand = Group {
        generate: Some(Arg::Path(parse_quote!(hello))),
        ..Group::default()
      };
      field(fields, "closure").groups.rand = Group {
        generate: expr(parse_quote!(|r| fuzzor::rand::RngExt::random_range(
          r,
          0u8..=9
        ))),
        ..Group::default()
      };
      let inner = field(fields, "inner");
      inner.recursive = true;
      inner.groups.rand.generate = expr(parse_quote!(|r, b| {
        if b.get() < 2 {
          vec![]
        } else {
          vec![<fuzzor::Budget as fuzzor::rand::distr::Distribution<Own>>::sample(&b, r)]
        }
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum WeightedTree {
        Empty,
        Forest(Vec<WeightedTree>),
        Pair(Box<WeightedTree>, Box<WeightedTree>),
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(0));
      variants[1].weight = expr(parse_quote!(1));
      variants[2].weight = expr(parse_quote!(9));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ThroughTree(pub Vec<ThroughTree>);
    },
    |item| {
      let scope = Scope {
        name: Some(&item.name),
        generics: Some(&item.generics),
        recursive: Recursive::Inferred,
      };
      let source = Layer::read(&parse_quote!(Vec<ThroughTree>), &scope);
      let rules = Rules {
        len: expr(parse_quote!(0..=4)),
        ..Rules::default()
      };
      item.make = Make::Through(Box::new(Through {
        source: Some((source, rules)),
        by: By::Map(Arg::Path(parse_quote!(ThroughTree))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Blocks {
        pub items: ArrayVec<[u8; 4], 8>,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct LibraryBounded<T> {
        pub value: T,
      }
    },
    |item| {
      item.groups.rand.bounds =
        vec![parse_quote!(::fuzzor::Budget: ::fuzzor::rand::distr::Distribution<T>)];
      rules(item, "value").make = Make::Through(Box::new(Through {
        source: None,
        by: By::Map(Arg::Path(parse_quote!(core::convert::identity::<T>))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub struct Queue<T> {
        pub items: BinaryHeap<T>,
      }
    },
    |item| {
      rules(item, "items").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ThinBlocks {
        pub items: ThinVec<[u8; 4]>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct CommonBounded<T> {
        pub value: T,
      }
    },
    |item| {
      item.bounds = vec![parse_quote!(T: ::core::default::Default)];
      rules(item, "value").make = Make::Default;
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct WholeGen {
        pub tag: u8,
      }
    },
    |item| {
      item.groups.rand.generate = expr(parse_quote!(|_| WholeGen { tag: 77 }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum VariantGroupDemo {
        Off,
        Custom(u8),
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].groups.rand.weight = expr(parse_quote!(0));
      variants[1].groups.rand.weight = expr(parse_quote!(1));
      variants[1].groups.rand.generate = expr(parse_quote!(|_| VariantGroupDemo::Custom(99)));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct UsesForeign {
        pub direct: Foreign,
        pub many: Vec<Foreign>,
        pub maybe: Option<Foreign>,
        pub alias_text: AliasText,
        pub alias_index: AliasIndex,
      }
    },
    |_| {},
  );

  // Mutual & indirect recursion.
  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct A {
        pub bs: Vec<B>,
      }
    },
    |item| mark_recursive(item, "bs", Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct B {
        pub a: Option<Box<A>>,
        pub c: Vec<A>,
      }
    },
    |item| {
      mark_recursive(item, "a", Recursive::Yes);
      mark_recursive(item, "c", Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Call {
        pub callee: Expr,
        pub args: Vec<Expr>,
      }
    },
    |item| {
      mark_recursive(item, "callee", Recursive::Yes);
      mark_recursive(item, "args", Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum Expr {
        Call(Box<Call>),
        Neg(Box<Expr>),
        Lit(u32),
        Add { left: Box<Expr>, right: Box<Self> },
      }
    },
    |item| mark_unnamed_recursive(item, Some("Call"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum IfBlock {
        If(Box<Conditional>),
        Block(Box<Block>),
      }
    },
    |item| {
      mark_unnamed_recursive(item, Some("If"), 0, Recursive::Yes);
      mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Conditional(pub IfBlock, pub IfBlock, pub IfBlock);
    },
    |item| {
      mark_unnamed_recursive(item, None, 0, Recursive::Yes);
      mark_unnamed_recursive(item, None, 1, Recursive::Yes);
      mark_unnamed_recursive(item, None, 2, Recursive::Yes);
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Block(pub Vec<IfBlock>);
    },
    |item| mark_unnamed_recursive(item, None, 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Page<T> {
        pub items: Vec<T>,
        pub total: u32,
      }
    },
    |item| mark_recursive(item, "items", Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Paged {
        pub next: Page<Paged>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Aliased {
        pub inner: Several<Option<Aliased>>,
      }
    },
    |item| mark_recursive(item, "inner", Recursive::List),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Same {
        pub other: other::Same,
        pub all: Vec<other::Same>,
      }
    },
    |item| mark_recursive(item, "other", Recursive::No),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub enum Endless {
        Step(Box<EndlessStep>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Step"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug)]
      pub struct EndlessStep(pub Box<Endless>);
    },
    |item| mark_unnamed_recursive(item, None, 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct NonRecLenInRec {
        pub list: Vec<u8>,
        pub set: BTreeSet<u8>,
        pub map: BTreeMap<u8, u8>,
        pub next: Option<Box<NonRecLenInRec>>,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(1..=2));
      rules(item, "set").len = expr(parse_quote!(1..=2));
      rules(item, "map").len = expr(parse_quote!(1..=2));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct RangedKeyTree {
        pub children: BTreeMap<Id, RangedKeyTree>,
      }
    },
    |item| {
      mark_recursive(item, "children", Recursive::Yes);
      rules(item, "children").key = Some(Box::new(range(parse_quote!(1..=9))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct CustomHashCollections {
        pub map: HashMap<u8, u16, BuildHasherDefault<DefaultHasher>>,
        pub set: HashSet<u8, BuildHasherDefault<DefaultHasher>>,
      }
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct Seen<T, S>(pub IndexSet<T, S>);
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct ManyVecKeys {
        pub map: BTreeMap<Vec<u8>, u8>,
      }
    },
    |item| {
      rules(item, "map").len = expr(parse_quote!(64..=64));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct LongRanges {
        pub list: Vec<u8>,
        pub text: String,
      }
    },
    |item| {
      rules(item, "list").len = expr(parse_quote!(128..=256));
      rules(item, "text").len = expr(parse_quote!(128..=256));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum Choice<T> {
        Empty,
        Value(T),
      }
    },
    |item| {
      let Body::Enum(variants) = &mut item.body else {
        unreachable!()
      };
      variants[0].weight = expr(parse_quote!(Self::EMPTY_WEIGHT));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct InlineSelfBound<T: Tag<Self>>(pub T);
    },
    |_| {},
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct AsciiText {
        pub plain: String,
        pub limited: String,
        pub ranged: String,
        pub boxed: Box<str>,
      }
    },
    |item| {
      rules(item, "limited").len = expr(parse_quote!(1..=20));
      let ranged = rules(item, "ranged");
      ranged.len = expr(parse_quote!(1..=8));
      ranged.each = Some(Box::new(range(parse_quote!('ä'..='ö'))));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtA {
        Expr(Box<StmtExprA>),
        Shared(SharedPtr<StmtA>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Expr"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtExprA {
        Lit(u8),
        Block(Vec<StmtA>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtB {
        Shared(SharedPtr<StmtB>),
        Expr(Box<StmtExprB>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Expr"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub enum StmtExprB {
        Lit(u8),
        Block(Vec<StmtB>),
      }
    },
    |item| mark_unnamed_recursive(item, Some("Block"), 0, Recursive::Yes),
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct FixedLabel {
        pub text: heapless::String<8>,
      }
    },
    |item| {
      rules(item, "text").len = expr(parse_quote!(0..=8));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct GenericId<T>(pub T);
    },
    |item| {
      let ty: syn::Type = parse_quote!(T);
      let source = Layer::read(
        &ty,
        &Scope {
          name: Some(&item.name),
          generics: Some(&item.generics),
          recursive: Recursive::Inferred,
        },
      );
      item.make = Make::Through(Box::new(Through {
        source: Some((source, Rules::default())),
        by: By::Map(Arg::Expr(parse_quote!(|x| Self(x)))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct NamedGenericId<T> {
        pub value: T,
      }
    },
    |item| {
      let ty: syn::Type = parse_quote!(T);
      let source = Layer::read(
        &ty,
        &Scope {
          name: Some(&item.name),
          generics: Some(&item.generics),
          recursive: Recursive::Inferred,
        },
      );
      item.make = Make::Through(Box::new(Through {
        source: Some((source, Rules::default())),
        by: By::Map(Arg::Expr(parse_quote!(|x| Self { value: x }))),
      }));
    },
  );

  write(
    parse_quote! {
      #[derive(Clone, Debug, PartialEq)]
      pub struct TypedGenericId<T>(pub T);
    },
    |item| {
      let ty: syn::Type = parse_quote!(T);
      let source = Layer::read(
        &ty,
        &Scope {
          name: Some(&item.name),
          generics: Some(&item.generics),
          recursive: Recursive::Inferred,
        },
      );
      item.make = Make::Through(Box::new(Through {
        source: Some((source, Rules::default())),
        by: By::Map(Arg::Expr(parse_quote!(|x: T| -> Self { Self(x) }))),
      }));
    },
  );
}
