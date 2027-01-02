#![cfg(all(feature = "std", feature = "rand_0_10"))]

//! Types that hold themselves, `Budget` vs `StandardUniform` sampling, seed determinism, and
//! 10,000-value measurements under `rand` 0.10.

use std::{
  borrow::Cow,
  collections::{BTreeMap, BTreeSet},
  marker::PhantomData,
  rc::Rc,
  sync::Arc,
};

use fuzzor::{
  Budget, RandDistribution,
  rand::{
    RngExt, SeedableRng,
    distr::{Distribution, StandardUniform},
    rngs::SmallRng,
  },
};

trait Nodes {
  fn nodes(&self) -> (usize, usize);
}

fn over<'a, T: Nodes + 'a>(children: impl IntoIterator<Item = &'a T>) -> (usize, usize) {
  join(children.into_iter().map(Nodes::nodes))
}

fn join(children: impl Iterator<Item = (usize, usize)>) -> (usize, usize) {
  let (depth, count) = children.fold((0, 0), |(d, n), (depth, count)| (d.max(depth), n + count));
  (depth + 1, count + 1)
}

macro_rules! nodes {
  ($($t:ty: |$s:ident| $children:expr;)*) => {
    $(impl Nodes for $t {
      fn nodes(&self) -> (usize, usize) {
        let $s = self;
        $children
      }
    })*
  };
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Flat {
  a: u8,
  b: String,
  c: Vec<u16>,
  d: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct User {
  name: String,
  friends: Vec<User>,
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Tree {
  left: Option<Box<Self>>,
  right: Option<Arc<Tree>>,
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Nullable(Option<Vec<Nullable>>);

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Lists(Vec<Vec<Lists>>);

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Pairs(Vec<(Pairs, u8, Pairs)>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, RandDistribution)]
struct Collections {
  map: BTreeMap<u8, Vec<Collections>>,
  set: BTreeSet<Collections>,
  array: [Option<Rc<Collections>>; 2],
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Node<T> {
  value: T,
  next: Vec<Node<T>>,
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
enum Expr {
  Neg(Box<Expr>),
  Lit(u32),
  Add { left: Box<Expr>, right: Box<Self> },
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
enum Rose {
  Node(Vec<Rose>),
  Pair(Box<Rose>, Box<Rose>),
}

#[derive(Clone, Debug, RandDistribution)]
#[allow(clippy::type_complexity)]
struct Wide(
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
  Option<Box<Wide>>,
);

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Trie<K>(BTreeMap<K, Trie<K>>);

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct IdBare<T>(u32, PhantomData<T>);

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct UserWithIds {
  bare: IdBare<UserWithIds>,
  self_id: IdBare<Self>,
}

#[derive(Clone, Debug)]
struct NotRand;

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct PhantomOnly<T>(u8, PhantomData<T>);

type Ptr<T> = Box<T>;

#[derive(Clone, Debug, PartialEq, RandDistribution)]
enum AliasedPtrExpr {
  Leaf,
  Add(Ptr<Self>, Ptr<Self>),
  Mul(Ptr<Self>, Ptr<Self>),
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct GenericR<R, FuzzorR>(R, FuzzorR);

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Borrowed<'a> {
  text: Cow<'a, str>,
  bytes: Cow<'a, [u8]>,
  boxed_str: Box<str>,
  boxed_slice: Box<[u8]>,
  marker: PhantomData<&'a u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, RandDistribution)]
enum CoreEnum {
  Unit,
  Tuple(u8, isize),
  Named { flag: bool, size: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, RandDistribution)]
struct CoreFlat {
  a: bool,
  b: u8,
  c: i128,
  d: usize,
  e: isize,
  f: f32,
  g: f64,
  h: char,
  i: Option<u16>,
  j: [u8; 4],
  k: (u8, i16, bool),
  l: CoreEnum,
  m: PhantomData<NotRand>,
}

nodes! {
  User: |s| over(&s.friends);
  Tree: |s| join(s.left.iter().map(|t| t.nodes()).chain(s.right.iter().map(|t| t.nodes())));
  Nullable: |s| over(s.0.iter().flatten());
  Lists: |s| over(s.0.iter().flatten());
  Pairs: |s| over(s.0.iter().flat_map(|(a, _, b)| [a, b]));
  Collections: |s| join(
    s.map.values().flatten().chain(&s.set).map(Nodes::nodes)
      .chain(s.array.iter().flatten().map(|c| c.nodes()))
  );
  Node<String>: |s| over(&s.next);
  Expr: |s| match s {
    Expr::Lit(_) => (1, 1),
    Expr::Neg(a) => over([&**a]),
    Expr::Add { left, right } => over([&**left, &**right]),
  };
  Rose: |s| match s {
    Rose::Node(all) => over(all),
    Rose::Pair(a, b) => over([&**a, &**b]),
  };
}

fn on_a_small_stack(f: impl FnOnce() + Send + 'static) {
  std::thread::Builder::new()
    .stack_size(512 * 1024)
    .spawn(f)
    .unwrap()
    .join()
    .unwrap();
}

#[test]
fn every_shape_ends_and_scales_with_budget() {
  fn check<T: Nodes>(name: &str)
  where
    Budget: Distribution<T>,
    StandardUniform: Distribution<T>,
  {
    let mut rng = SmallRng::seed_from_u64(0x5EED_CAFE);
    for size in [0u32, 1, 10, 64, 500] {
      let budget = Budget::new(size);
      let (mut max_d, mut max_n) = (0usize, 0usize);
      for _ in 0..100 {
        let (d, n) = rng.sample::<T, _>(budget).nodes();
        max_d = max_d.max(d);
        max_n = max_n.max(n);
      }
      assert!(max_d <= 40, "{name} at {size}: depth {max_d}");
      assert!(
        max_n <= (size as usize) * 3 + 5,
        "{name} at {size}: nodes {max_n}"
      );
    }
    let _ = rng.random::<T>().nodes();
  }
  on_a_small_stack(|| {
    check::<User>("User");
    check::<Tree>("Tree");
    check::<Nullable>("Nullable");
    check::<Lists>("Lists");
    check::<Pairs>("Pairs");
    check::<Collections>("Collections");
    check::<Node<String>>("Node<String>");
    check::<Expr>("Expr");
    check::<Rose>("Rose");
  });
}

#[test]
fn ten_thousand_recursive_values_report_deepest_and_largest() {
  fn measure<T: Nodes>(name: &str)
  where
    StandardUniform: Distribution<T>,
  {
    let mut rng = SmallRng::seed_from_u64(0x10_000);
    let (mut deepest, mut largest) = (0usize, 0usize);
    for _ in 0..10_000 {
      let (depth, nodes) = rng.random::<T>().nodes();
      deepest = deepest.max(depth);
      largest = largest.max(nodes);
    }
    println!("10000 {name}: deepest={deepest}, largest={largest}");
    assert!(deepest >= 4, "{name}: deepest too shallow ({deepest})");
    assert!(deepest <= 30, "{name}: deepest too deep ({deepest})");
    assert!(largest >= 15, "{name}: largest too small ({largest})");
  }
  on_a_small_stack(|| {
    measure::<User>("User");
    measure::<Tree>("Tree");
    measure::<Expr>("Expr");
    measure::<Rose>("Rose");
  });
}

#[test]
fn wide_fields_get_equal_shares() {
  let mut rng = SmallRng::seed_from_u64(12);
  let mut filled = [0u32; 12];
  for _ in 0..2000 {
    let Wide(a, b, c, d, e, f, g, h, i, j, k, l) = rng.sample(Budget::new(100));
    let all = [a, b, c, d, e, f, g, h, i, j, k, l];
    for (slot, place) in filled.iter_mut().zip(all) {
      *slot += u32::from(place.is_some());
    }
  }
  let (least, most) = (*filled.iter().min().unwrap(), *filled.iter().max().unwrap());
  assert!(least * 10 > most * 7, "{filled:?}");
}

#[test]
fn texts_in_small_values_are_not_all_empty() {
  fn count(user: &User, all: &mut usize, empty: &mut usize) {
    *all += 1;
    *empty += usize::from(user.name.is_empty());
    user.friends.iter().for_each(|u| count(u, all, empty));
  }
  let mut rng = SmallRng::seed_from_u64(7);
  let (mut all, mut empty) = (0, 0);
  for _ in 0..200 {
    let user: User = rng.random();
    count(&user, &mut all, &mut empty);
  }
  assert!(empty * 4 < all, "{empty} of {all}");
}

#[test]
fn same_seed_repeats_identically() {
  for seed in 0u64..500 {
    let mut a = SmallRng::seed_from_u64(seed);
    let mut b = SmallRng::seed_from_u64(seed);
    assert_eq!(a.random::<User>(), b.random::<User>());
    assert_eq!(
      a.sample::<Expr, _>(Budget::new(32)),
      b.sample::<Expr, _>(Budget::new(32))
    );
  }
}

#[test]
fn nested_lists_sample_iter_and_phantom_work() {
  let mut rng = SmallRng::seed_from_u64(55);
  for flat in Budget::default().sample_iter(&mut rng).take(100) {
    let flat: Flat = flat;
    assert!(flat.c.len() <= 48, "flat.c too big: {}", flat.c.len());
    assert!(flat.d.len() <= 48, "flat.d too big: {}", flat.d.len());
    assert!(
      flat.d.iter().all(|inner| inner.len() <= 48),
      "flat.d inner too big"
    );
  }
  let _: Trie<u8> = rng.sample(Budget::new(16));
  let _: UserWithIds = rng.random();
  let _: PhantomOnly<NotRand> = rng.random();
  let _: GenericR<u8, bool> = rng.random();
  let _: Borrowed<'_> = rng.random();
  let _: CoreFlat = rng.random();
}

#[test]
fn aliased_pointer_terminates_at_zero_budget() {
  on_a_small_stack(|| {
    let mut rng = SmallRng::seed_from_u64(0x0A11_A5ED);
    for _ in 0..200 {
      assert_eq!(
        rng.sample::<AliasedPtrExpr, _>(Budget::new(0)),
        AliasedPtrExpr::Leaf
      );
    }
    for _ in 0..200 {
      let _: AliasedPtrExpr = rng.random();
    }
  });
}

#[derive(Clone, Debug, PartialEq, RandDistribution)]
struct Batch([Vec<u8>; 64]);

#[test]
fn non_recursive_array_elements_keep_budget_floor() {
  let mut rng = SmallRng::seed_from_u64(0xA44A_7064);
  let mut non_empty = 0usize;
  for _ in 0..16 {
    let batch: Batch = rng.random();
    non_empty += batch.0.iter().filter(|v| !v.is_empty()).count();
  }
  assert!(
    non_empty > 0,
    "all 1024 inner vectors in [Vec<u8>; 64] were empty"
  );
}
