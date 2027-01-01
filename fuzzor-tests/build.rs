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

  let path = Path::new(&env::var("OUT_DIR").unwrap()).join("words.rs");
  fs::write(path, out).unwrap();
}
