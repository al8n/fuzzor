#![cfg(all(feature = "std", feature = "proptest"))]

//! Types that hold themselves, compile-time budget counting, and `Flip` shrinking under `proptest`.

use std::{
  collections::{BTreeMap, BTreeSet},
  marker::PhantomData,
  rc::Rc,
  sync::Arc,
};

use fuzzor::{
  __private::proptest::Params,
  Budget, ProptestArbitrary,
  proptest::{
    arbitrary::{Arbitrary, any, any_with},
    collection::SizeRange,
    option::Probability,
    strategy::{Strategy, ValueTree},
    test_runner::TestRunner,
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

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct Flat {
  a: u8,
  b: String,
  c: Vec<u16>,
}

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct User {
  name: String,
  friends: Vec<User>,
}

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct Tree {
  left: Option<Box<Self>>,
  right: Option<Arc<Tree>>,
}

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct Nullable(Option<Vec<Nullable>>);

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct Lists(Vec<Vec<Lists>>);

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct Pairs(Vec<(Pairs, u8, Pairs)>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, ProptestArbitrary)]
struct Collections {
  map: BTreeMap<u8, Vec<Collections>>,
  set: BTreeSet<Collections>,
  array: [Option<Rc<Collections>>; 2],
}

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct Node<T> {
  value: T,
  next: Vec<Node<T>>,
}

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
enum Expr {
  Neg(Box<Expr>),
  Lit(u32),
  Add { left: Box<Expr>, right: Box<Self> },
}

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
enum Rose {
  Node(Vec<Rose>),
  Pair(Box<Rose>, Box<Rose>),
}

#[derive(Clone, Debug, ProptestArbitrary)]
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

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct Trie<K>(BTreeMap<K, Trie<K>>);

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct IdBare<T>(u32, PhantomData<T>);

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct UserWithIds {
  bare: IdBare<UserWithIds>,
  self_id: IdBare<Self>,
}

#[derive(Clone, Debug)]
struct NotArbitrary;

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
struct PhantomOnly<T>(u8, PhantomData<T>);

type Ptr<T> = Box<T>;

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
enum AliasedPtrExpr {
  Leaf,
  Add(Ptr<Self>, Ptr<Self>),
  Mul(Ptr<Self>, Ptr<Self>),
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
fn parameters_and_compile_time_budget_counts() {
  let _: () = <Flat as Arbitrary>::Parameters::default();
  let _: () = <IdBare<u8> as Arbitrary>::Parameters::default();
  let _: () = <PhantomOnly<NotArbitrary> as Arbitrary>::Parameters::default();
  let _: Budget = <User as Arbitrary>::Parameters::default();
  let _: Budget = <Tree as Arbitrary>::Parameters::default();
  let _: Budget = <Expr as Arbitrary>::Parameters::default();
  let _: Budget = <Rose as Arbitrary>::Parameters::default();

  assert_eq!(<() as Params>::TAKES, 0);
  assert_eq!(<Budget as Params>::TAKES, 1);
  assert_eq!(<(SizeRange, Budget) as Params>::TAKES, 1);
  assert_eq!(<(SizeRange, Budget, Budget) as Params>::TAKES, 2);
  assert_eq!(<(Probability, (SizeRange, Budget)) as Params>::TAKES, 1);
}

#[test]
fn every_shape_ends_and_scales_with_budget() {
  fn check<T: Arbitrary<Parameters = Budget> + Nodes>(name: &str) {
    let mut runner = TestRunner::deterministic();
    for size in [0u32, 1, 10, 64] {
      let strat = any_with::<T>(Budget::new(size));
      let (mut max_d, mut max_n) = (0usize, 0usize);
      for _ in 0..100 {
        let (d, n) = strat.new_tree(&mut runner).unwrap().current().nodes();
        max_d = max_d.max(d);
        max_n = max_n.max(n);
      }
      assert!(max_d <= 40, "{name} at {size}: depth {max_d}");
      assert!(
        max_n <= (size as usize) * 3 + 5,
        "{name} at {size}: nodes {max_n}"
      );
    }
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
  fn measure<T: Arbitrary<Parameters = Budget> + Nodes>(name: &str) {
    let mut runner = TestRunner::deterministic();
    let strat = any_with::<T>(Budget::default());
    let (mut deepest, mut largest) = (0usize, 0usize);
    for _ in 0..10_000 {
      let (depth, nodes) = strat.new_tree(&mut runner).unwrap().current().nodes();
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
  let mut runner = TestRunner::deterministic();
  let strat = any_with::<Wide>(Budget::new(100));
  let mut filled = [0u32; 12];
  for _ in 0..2000 {
    let Wide(a, b, c, d, e, f, g, h, i, j, k, l) = strat.new_tree(&mut runner).unwrap().current();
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
  let mut runner = TestRunner::deterministic();
  let strat = any_with::<User>(Budget::new(64));
  let (mut all, mut empty) = (0, 0);
  for _ in 0..200 {
    count(
      &strat.new_tree(&mut runner).unwrap().current(),
      &mut all,
      &mut empty,
    );
  }
  assert!(empty * 4 < all, "{empty} of {all}");
}

#[test]
fn enum_shrinks_via_flip_offering_terminating_variants_first() {
  let mut runner = TestRunner::deterministic();
  let strat = any_with::<Expr>(Budget::new(64));
  let mut checked = 0usize;
  for _ in 0..200 {
    let mut tree = strat.new_tree(&mut runner).unwrap();
    if matches!(tree.current(), Expr::Lit(_)) {
      continue;
    }
    // First simplify step must offer the terminating variant `Expr::Lit`.
    assert!(tree.simplify());
    assert!(
      matches!(tree.current(), Expr::Lit(_)),
      "expected Flip to offer Lit first, got {:?}",
      tree.current()
    );
    // Keeping the failing predicate `true` shrinks `Lit` all the way to `Lit(0)` rapidly.
    let mut steps = 0usize;
    while tree.simplify() {
      steps += 1;
      assert!(steps < 200, "shrinking took too many steps");
    }
    assert_eq!(tree.current(), Expr::Lit(0));
    checked += 1;
  }
  assert!(checked >= 50, "too few recursive Expr values: {checked}");
}

#[test]
fn shrinking_ends_and_generic_phantom_work() {
  let mut runner = TestRunner::deterministic();
  for _ in 0..20 {
    let mut tree = any_with::<User>(Budget::new(32))
      .new_tree(&mut runner)
      .unwrap();
    let mut steps = 0;
    while tree.simplify() {
      steps += 1;
      assert!(steps < 10_000);
    }
    assert!(tree.current().friends.is_empty() && tree.current().name.is_empty());
  }
  let _ = any::<Flat>().new_tree(&mut runner).unwrap().current();
  let _ = any_with::<Trie<u8>>(Budget::new(16))
    .new_tree(&mut runner)
    .unwrap()
    .current();
  let _ = any::<UserWithIds>()
    .new_tree(&mut runner)
    .unwrap()
    .current();
  let _ = any::<PhantomOnly<NotArbitrary>>()
    .new_tree(&mut runner)
    .unwrap()
    .current();
}

#[test]
fn aliased_pointer_terminates_at_zero_budget() {
  on_a_small_stack(|| {
    let mut runner = TestRunner::deterministic();
    let strat = any_with::<AliasedPtrExpr>(Budget::new(0));
    for _ in 0..50 {
      assert_eq!(
        strat.new_tree(&mut runner).unwrap().current(),
        AliasedPtrExpr::Leaf
      );
    }
  });
}

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
enum Clash {
  Parameters(u8),
  Strategy(u8),
}

#[derive(Clone, Debug, PartialEq, ProptestArbitrary)]
enum RecClash {
  Parameters(u8),
  Strategy(Box<Self>),
}

#[test]
fn variants_named_strategy_or_parameters_compile_and_generate() {
  let mut runner = TestRunner::deterministic();
  let (mut saw_p, mut saw_s) = (false, false);
  let strat = any::<Clash>();
  for _ in 0..40 {
    match strat.new_tree(&mut runner).unwrap().current() {
      Clash::Parameters(_) => saw_p = true,
      Clash::Strategy(_) => saw_s = true,
    }
  }
  assert!(saw_p && saw_s);
  let _ = any_with::<RecClash>(Budget::new(8))
    .new_tree(&mut runner)
    .unwrap()
    .current();
}
