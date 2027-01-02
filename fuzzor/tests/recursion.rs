#![cfg(all(feature = "std", feature = "quickcheck"))]

//! Types that hold themselves: they end, whatever their shape, and grow with the size of the `Gen`
//! without running away from it.

use std::{
  collections::{BTreeMap, BTreeSet},
  marker::PhantomData,
  rc::Rc,
  sync::Arc,
};

use fuzzor::{
  QuickcheckArbitrary,
  quickcheck::{Arbitrary, Gen},
};

/// The depth of a value and the number of its nodes.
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

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct User {
  name: String,
  friends: Vec<User>,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Tree {
  left: Option<Box<Self>>,
  right: Option<Arc<Tree>>,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Nullable(Option<Vec<Nullable>>);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Lists(Vec<Vec<Lists>>);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Pairs(Vec<(Pairs, u8, Pairs)>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, QuickcheckArbitrary)]
struct Collections {
  map: BTreeMap<u8, Vec<Collections>>,
  set: BTreeSet<Collections>,
  array: [Option<Rc<Collections>>; 2],
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct A {
  #[quickcheck(recursive)]
  bs: Vec<B>,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct B {
  #[quickcheck(recursive)]
  a: Option<Box<A>>,
  #[quickcheck(recursive = true)]
  c: Vec<A>,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Node<T> {
  value: T,
  next: Vec<Node<T>>,
}

/// A value has to be in `callee`, and it ends there by itself.
#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Call {
  #[quickcheck(recursive)]
  callee: Expr,
  #[quickcheck(recursive)]
  args: Vec<Expr>,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
enum Expr {
  Call(#[quickcheck(recursive)] Box<Call>),
  Neg(Box<Expr>),
  Lit(u32),
  Add { left: Box<Expr>, right: Box<Self> },
}

/// Every variant holds the type, but in a list.
#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
enum Rose {
  Node(Vec<Rose>),
  Pair(Box<Rose>, Box<Rose>),
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Page<T> {
  #[quickcheck(recursive)]
  items: Vec<T>,
  total: u32,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Paged {
  next: Page<Paged>,
}

/// A list whose name does not say so.
type Several<T> = Vec<T>;

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Aliased {
  #[quickcheck(recursive = list)]
  inner: Several<Option<Aliased>>,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct ByFunction {
  #[quickcheck(recursive, arbitrary = "halves")]
  inner: Vec<ByFunction>,
}

fn halves(g: &mut Gen) -> Vec<ByFunction> {
  if g.size() < 2 {
    return Vec::new();
  }
  let mut half = Gen::from_size_and_seed(g.size() / 2, u64::arbitrary(g));
  vec![
    ByFunction::arbitrary(&mut half),
    ByFunction::arbitrary(&mut half),
  ]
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
  A: |s| over(&s.bs);
  B: |s| join(s.a.iter().map(|a| a.nodes()).chain(s.c.iter().map(Nodes::nodes)));
  Node<String>: |s| over(&s.next);
  Call: |s| over(s.args.iter().chain([&s.callee]));
  Expr: |s| match s {
    Expr::Lit(_) => (1, 1),
    Expr::Neg(a) => over([&**a]),
    Expr::Add { left, right } => over([&**left, &**right]),
    Expr::Call(call) => join([call.nodes()].into_iter()),
  };
  Rose: |s| match s {
    Rose::Node(all) => over(all),
    Rose::Pair(a, b) => over([&**a, &**b]),
  };
  Paged: |s| over(&s.next.items);
  Aliased: |s| over(s.inner.iter().flatten());
  ByFunction: |s| over(&s.inner);
}

/// On a stack that a walk without end, or one as deep as the size, would overflow.
fn on_a_small_stack(f: impl FnOnce() + Send + 'static) {
  std::thread::Builder::new()
    .stack_size(512 * 1024)
    .spawn(f)
    .unwrap()
    .join()
    .unwrap();
}

/// What comes out at most, and that size makes a difference.
fn measured<T: Arbitrary + Nodes>(name: &str) {
  for size in [1, 5, 100, 1000] {
    let mut g = Gen::from_size_and_seed(size, 7);
    let all: Vec<_> = (0..1000).map(|_| T::arbitrary(&mut g).nodes()).collect();
    let depth = all.iter().map(|(depth, _)| *depth).max().unwrap();
    let count = all.iter().map(|(_, count)| *count).max().unwrap();
    println!("{name} at {size}: depth {depth}, nodes {count}");
    assert!(count <= 2 * size + 3, "{name}: {count} nodes at {size}");
    assert!(depth <= 40, "{name}: {depth} deep at {size}");
    if size == 100 {
      assert!(count > 10, "{name}: {count} nodes at most at {size}");
    }
  }
}

#[test]
fn every_shape_ends_with_about_as_many_nodes_as_the_size() {
  on_a_small_stack(|| {
    measured::<User>("User");
    measured::<Tree>("Tree");
    measured::<Nullable>("Nullable");
    measured::<Lists>("Lists");
    measured::<Pairs>("Pairs");
    measured::<Collections>("Collections");
    measured::<A>("A");
    measured::<Node<String>>("Node<String>");
    measured::<Call>("Call");
    measured::<Expr>("Expr");
    measured::<Rose>("Rose");
    measured::<Paged>("Paged");
    measured::<Aliased>("Aliased");
    measured::<ByFunction>("ByFunction");
  });
}

#[test]
fn one_seed_gives_one_value() {
  let make = |seed| User::arbitrary(&mut Gen::from_size_and_seed(50, seed));
  assert!((0..200).all(|seed| make(seed) == make(seed)));
  assert!((0..200).any(|seed| make(seed) != make(seed + 1)));
}

#[test]
fn texts_in_small_values_are_not_all_empty() {
  fn count(user: &User, all: &mut usize, empty: &mut usize) {
    *all += 1;
    *empty += usize::from(user.name.is_empty());
    user.friends.iter().for_each(|u| count(u, all, empty));
  }
  let mut g = Gen::from_size_and_seed(100, 1);
  let (mut all, mut empty) = (0, 0);
  for _ in 0..500 {
    count(&User::arbitrary(&mut g), &mut all, &mut empty);
  }
  assert!(empty * 4 < all, "{empty} of {all}");
}

#[derive(Clone, Debug, QuickcheckArbitrary)]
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

#[test]
fn a_share_does_not_depend_on_the_place() {
  let mut g = Gen::from_size_and_seed(100, 3);
  let mut filled = [0u32; 12];
  for _ in 0..2000 {
    let Wide(a, b, c, d, e, f, g, h, i, j, k, l) = Wide::arbitrary(&mut g);
    let all = [a, b, c, d, e, f, g, h, i, j, k, l];
    for (filled, place) in filled.iter_mut().zip(all) {
      *filled += u32::from(place.is_some());
    }
  }
  let (least, most) = (filled.iter().min().unwrap(), filled.iter().max().unwrap());
  assert!(least * 10 > most * 7, "{filled:?}");
}

/// Follows the first smaller value that still fails.
fn smallest<T: Arbitrary>(mut value: T, fails: impl Fn(&T) -> bool) -> T {
  while let Some(next) = value.shrink().find(&fails) {
    value = next;
  }
  value
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
enum Sum {
  Add(Box<Sum>, Box<Sum>),
  Neg { of: Box<Sum> },
  All(Vec<(u8, Sum)>),
  Lit(u32),
}

nodes! {
  Sum: |s| match s {
    Sum::Add(a, b) => over([&**a, &**b]),
    Sum::Neg { of } => over([&**of]),
    Sum::All(all) => over(all.iter().map(|(_, s)| s)),
    Sum::Lit(_) => (1, 1),
  };
}

#[test]
fn a_deep_fault_comes_out_small() {
  fn has_large(sum: &Sum) -> bool {
    match sum {
      Sum::Lit(n) => *n > 1000,
      Sum::Neg { of } => has_large(of),
      Sum::Add(a, b) => has_large(a) || has_large(b),
      Sum::All(all) => all.iter().any(|(_, s)| has_large(s)),
    }
  }
  let mut g = Gen::from_size_and_seed(200, 11);
  let mut deep = 0;
  for _ in 0..300 {
    let value = Sum::arbitrary(&mut g);
    if !has_large(&value) {
      continue;
    }
    deep += usize::from(value.nodes().0 > 3);
    assert_eq!(smallest(value, has_large), Sum::Lit(1001));
  }
  assert!(deep > 20);
}

#[test]
fn a_child_takes_the_place_of_its_parent() {
  let leaf = |name: &str| User {
    name: name.into(),
    friends: Vec::new(),
  };
  let whole = User {
    name: "x".into(),
    friends: vec![leaf("a"), leaf("b")],
  };
  let first: Vec<_> = whole.shrink().take(2).collect();
  assert_eq!(first, [leaf("a"), leaf("b")]);

  let map = Collections {
    map: BTreeMap::new(),
    set: BTreeSet::new(),
    array: [None, None],
  };
  let whole = Collections {
    map: BTreeMap::from([(1, vec![map.clone()])]),
    array: [None, Some(Rc::new(map.clone()))],
    ..map.clone()
  };
  assert!(whole.shrink().take(2).all(|child| child == map));
}

#[test]
fn shrinking_ends() {
  on_a_small_stack(|| {
    let mut g = Gen::from_size_and_seed(60, 5);
    for _ in 0..50 {
      let least = smallest(User::arbitrary(&mut g), |_| true);
      assert!(least.friends.is_empty() && least.name.is_empty());
      let least = smallest(Collections::arbitrary(&mut g), |_| true);
      assert_eq!(least.nodes(), (1, 1));
      let least = smallest(Expr::arbitrary(&mut g), |_| true);
      assert!(least.shrink().next().is_none());
    }
  });
}

/// Another type of the same name is not the type itself.
mod other {
  #[derive(Clone, Debug, PartialEq, fuzzor::QuickcheckArbitrary)]
  pub struct Same {
    pub n: u8,
  }
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Same {
  #[quickcheck(recursive = false)]
  other: other::Same,
  all: Vec<other::Same>,
}

/// The parameter is in no field that is made, and not every argument of a type is a type.
#[derive(Clone, Debug, QuickcheckArbitrary)]
struct Marked<T: 'static, const N: usize> {
  #[quickcheck(default)]
  of: PhantomData<fn() -> T>,
  bytes: [u8; N],
  next: Option<Box<Marked<T, N>>>,
}

#[derive(Clone, Debug)]
struct NotArbitrary;

#[test]
fn names_and_parameters() {
  let mut g = Gen::from_size_and_seed(20, 1);
  let _ = Same::arbitrary(&mut g).shrink().count();
  let _ = Marked::<NotArbitrary, 3>::arbitrary(&mut g).shrink().next();
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
enum IfBlock {
  If(#[quickcheck(recursive)] Box<Conditional>),
  Block(#[quickcheck(recursive)] Box<Block>),
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Conditional(
  #[quickcheck(recursive)] IfBlock,
  #[quickcheck(recursive)] IfBlock,
  #[quickcheck(recursive)] IfBlock,
);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Block(#[quickcheck(recursive)] Vec<IfBlock>);

#[test]
fn indirect_cycle_picks_a_terminating_variant() {
  on_a_small_stack(|| {
    let mut g = Gen::from_size_and_seed(100, 7);
    for _ in 0..1000 {
      let _ = IfBlock::arbitrary(&mut g);
    }
  });
}

#[derive(Clone, Debug, QuickcheckArbitrary)]
enum Endless {
  Step(#[quickcheck(recursive)] Box<EndlessStep>),
}

#[derive(Clone, Debug, QuickcheckArbitrary)]
struct EndlessStep(#[quickcheck(recursive)] Box<Endless>);

#[test]
#[should_panic(expected = "every `Endless` would hold another `Endless` without end")]
fn mutual_cycle_without_end_panics_cleanly() {
  let handle = std::thread::Builder::new()
    .stack_size(512 * 1024)
    .spawn(|| {
      let mut g = Gen::from_size_and_seed(1, 1);
      let _ = Endless::arbitrary(&mut g);
    })
    .unwrap();
  if let Err(payload) = handle.join() {
    std::panic::resume_unwind(payload);
  }
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Trie<K>(BTreeMap<K, Trie<K>>);

/// A foreign set whose `FromIterator` and `Extend` require `T: Eq + Hash`.
#[derive(Clone, Debug)]
struct IndexSet<T>(std::collections::HashSet<T>);

impl<T: Eq + std::hash::Hash> FromIterator<T> for IndexSet<T> {
  fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
    Self(iter.into_iter().collect())
  }
}

impl<T: Eq + std::hash::Hash> Extend<T> for IndexSet<T> {
  fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
    self.0.extend(iter);
  }
}

impl<T> IntoIterator for IndexSet<T> {
  type Item = T;
  type IntoIter = std::collections::hash_set::IntoIter<T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.into_iter()
  }
}

impl<'a, T> IntoIterator for &'a IndexSet<T> {
  type Item = &'a T;
  type IntoIter = std::collections::hash_set::Iter<'a, T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.iter()
  }
}

#[derive(Clone, Debug, QuickcheckArbitrary)]
struct Values<T>(IndexSet<T>);

#[test]
fn generic_sets_and_maps_infer_collection_bounds() {
  let mut g = Gen::from_size_and_seed(20, 1);
  let trie = Trie::<u8>::arbitrary(&mut g);
  let _ = trie.shrink().take(10).count();
  let values = Values::<u8>::arbitrary(&mut g);
  let _ = values.shrink().take(10).count();
}

/// `!Sync`, so `quickcheck::Arbitrary` is not implemented for `Arc<NotSync>`.
#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct NotSync(u8, #[quickcheck(default)] PhantomData<Rc<()>>);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct ArcNode<T> {
  value: T,
  next: Option<Arc<Self>>,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct ArcWrap<T>(Arc<T>);

#[test]
fn generic_arc_shrinks_without_sync() {
  let mut g = Gen::from_size_and_seed(20, 1);
  let node = ArcNode::<NotSync>::arbitrary(&mut g);
  let _ = node.shrink().take(10).count();
  let wrap = ArcWrap::<NotSync>::arbitrary(&mut g);
  let _ = wrap.shrink().take(10).count();
}

const N: usize = 4;

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct FixedBlock<const SIZE: usize>([u8; SIZE]);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Packet(FixedBlock<N>);

#[test]
fn single_letter_const_generic_argument_compiles() {
  let mut g = Gen::from_size_and_seed(10, 1);
  let packet = Packet::arbitrary(&mut g);
  assert_eq!(packet.0.0.len(), N);
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct FolderSelf(Page<Self>);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct FolderSelfMarked(#[quickcheck(recursive)] Page<Self>);

#[test]
fn self_inside_container_compiles_outside_impl() {
  on_a_small_stack(|| {
    let mut g = Gen::from_size_and_seed(40, 1);
    for _ in 0..100 {
      let a = FolderSelf::arbitrary(&mut g);
      let _ = a.shrink().take(5).count();
      let b = FolderSelfMarked::arbitrary(&mut g);
      let _ = b.shrink().take(5).count();
    }
  });
}

/// A foreign list whose `FromIterator` requires `T: Ord`.
#[derive(Clone, Debug)]
struct SortedList<T>(std::collections::BinaryHeap<T>);

impl<T: Ord> FromIterator<T> for SortedList<T> {
  fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
    Self(iter.into_iter().collect())
  }
}

impl<T> IntoIterator for SortedList<T> {
  type Item = T;
  type IntoIter = std::collections::binary_heap::IntoIter<T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.into_iter()
  }
}

impl<'a, T> IntoIterator for &'a SortedList<T> {
  type Item = &'a T;
  type IntoIter = std::collections::binary_heap::Iter<'a, T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.iter()
  }
}

#[derive(Clone, Debug, QuickcheckArbitrary)]
struct Sorted<T>(#[quickcheck(recursive = list)] SortedList<T>);

#[test]
fn generic_foreign_list_infers_from_iterator_bound() {
  let mut g = Gen::from_size_and_seed(20, 1);
  let sorted = Sorted::<u8>::arbitrary(&mut g);
  let _ = sorted.shrink().take(10).count();
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct IdBare<T>(u32, PhantomData<T>);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct IdDefault<T>(u32, #[quickcheck(default)] PhantomData<T>);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct UserWithIds {
  bare: IdBare<UserWithIds>,
  defaulted: IdDefault<UserWithIds>,
  self_id: IdBare<Self>,
}

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct Tagged<K, V>(K, PhantomData<V>);

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
struct TaggedUser {
  #[quickcheck(recursive = false)]
  tag: Tagged<u32, TaggedUser>,
  #[quickcheck(recursive = false)]
  self_tag: Tagged<u32, Self>,
}

#[test]
fn typed_id_and_recursive_false_compile_and_shrink() {
  let mut g = Gen::from_size_and_seed(20, 1);
  let user = UserWithIds::arbitrary(&mut g);
  let _ = user.shrink().take(10).count();
  let tagged = TaggedUser::arbitrary(&mut g);
  let _ = tagged.shrink().take(10).count();
}

type Ptr<T> = Box<T>;

#[derive(Clone, Debug, PartialEq, QuickcheckArbitrary)]
enum AliasedPtrExpr {
  Leaf,
  Add(Ptr<Self>, Ptr<Self>),
  Mul(Ptr<Self>, Ptr<Self>),
}

#[test]
fn aliased_pointer_terminates_at_size_one() {
  on_a_small_stack(|| {
    let mut g = Gen::from_size_and_seed(1, 0x0A11_A5ED);
    for _ in 0..100 {
      assert_eq!(AliasedPtrExpr::arbitrary(&mut g), AliasedPtrExpr::Leaf);
    }
  });
}
