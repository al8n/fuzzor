#![cfg(all(feature = "std", feature = "arbitrary"))]

//! Types that hold themselves, borrowed slices, and size hints under `ArbitraryArbitrary`.

use std::{
  borrow::Cow,
  collections::{BTreeMap, BTreeSet},
  marker::PhantomData,
  rc::Rc,
  sync::Arc,
};

use fuzzor::{
  ArbitraryArbitrary,
  arbitrary::{Arbitrary, Unstructured},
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

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct User {
  name: String,
  friends: Vec<User>,
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct Tree {
  left: Option<Box<Self>>,
  right: Option<Arc<Tree>>,
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct Nullable(Option<Vec<Nullable>>);

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct Lists(Vec<Vec<Lists>>);

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct Pairs(Vec<(Pairs, u8, Pairs)>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, ArbitraryArbitrary)]
struct Collections {
  map: BTreeMap<u8, Vec<Collections>>,
  set: BTreeSet<Collections>,
  array: [Option<Rc<Collections>>; 2],
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct Node<T> {
  value: T,
  next: Vec<Node<T>>,
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
enum Expr {
  Neg(Box<Expr>),
  Lit(u32),
  Add { left: Box<Expr>, right: Box<Self> },
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
enum Rose {
  Node(Vec<Rose>),
  Pair(Box<Rose>, Box<Rose>),
}

#[derive(Clone, Debug, ArbitraryArbitrary)]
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

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct Trie<K>(BTreeMap<K, Trie<K>>);

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct IdBare<T>(u32, PhantomData<T>);

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct UserWithIds {
  bare: IdBare<UserWithIds>,
  self_id: IdBare<Self>,
}

#[derive(Clone, Debug)]
struct NotArbitrary;

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct PhantomOnly<T>(u8, PhantomData<T>);

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct Borrowed<'a> {
  text: &'a str,
  bytes: &'a [u8],
  cow: Cow<'a, str>,
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct BorrowedNode<'a> {
  label: &'a str,
  children: Vec<BorrowedNode<'a>>,
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct TwoBorrowed<'a, 'b> {
  left: &'a str,
  right: &'b [u8],
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
struct Fixed {
  a: u8,
  b: u32,
}

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
enum EnumHint {
  Small(u8),
  Medium(u16),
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

fn fill(seed: u64, buf: &mut Vec<u8>, len: usize) {
  buf.clear();
  buf.reserve(len);
  let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1);
  for _ in 0..len {
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    buf.push((x >> 32) as u8);
  }
}

#[test]
fn every_shape_ends_including_200k_ff() {
  on_a_small_stack(|| {
    let ff = vec![0xFF; 200_000];
    let mut rnd = Vec::new();
    fill(7, &mut rnd, 4096);

    fn check<T: for<'a> Arbitrary<'a> + Nodes>(name: &str, ff: &[u8], rnd: &[u8]) {
      let _ = T::arbitrary(&mut Unstructured::new(&[])).unwrap();
      let (rd, rn) = T::arbitrary(&mut Unstructured::new(rnd)).unwrap().nodes();
      let (fd, fnodes) = T::arbitrary(&mut Unstructured::new(ff)).unwrap().nodes();
      println!("{name}: rnd=({rd},{rn}) ff200k=({fd},{fnodes})");
      assert!(fd <= 25, "{name}: 200k ff too deep ({fd})");
    }

    check::<User>("User", &ff, &rnd);
    check::<Tree>("Tree", &ff, &rnd);
    check::<Nullable>("Nullable", &ff, &rnd);
    check::<Lists>("Lists", &ff, &rnd);
    check::<Pairs>("Pairs", &ff, &rnd);
    check::<Collections>("Collections", &ff, &rnd);
    check::<Node<String>>("Node<String>", &ff, &rnd);
    check::<Expr>("Expr", &ff, &rnd);
    check::<Rose>("Rose", &ff, &rnd);
  });
}

#[test]
fn ten_thousand_recursive_values_report_deepest_and_largest() {
  on_a_small_stack(|| {
    fn measure<T: for<'a> Arbitrary<'a> + Nodes>(name: &str) {
      let mut buf = Vec::with_capacity(4096);
      let (mut deepest, mut largest) = (0usize, 0usize);
      for i in 0..10_000u64 {
        let len = match i % 5 {
          0 => 0,
          1 => 16,
          2 => 128,
          3 => 1024,
          _ => 4096,
        };
        fill(i, &mut buf, len);
        let (depth, nodes) = T::arbitrary(&mut Unstructured::new(&buf)).unwrap().nodes();
        deepest = deepest.max(depth);
        largest = largest.max(nodes);
      }
      println!("10000 {name}: deepest={deepest}, largest={largest}");
      assert!(deepest >= 4, "{name}: deepest too shallow ({deepest})");
      assert!(deepest <= 30, "{name}: deepest too deep ({deepest})");
      assert!(largest >= 15, "{name}: largest too small ({largest})");
    }

    measure::<User>("User");
    measure::<Tree>("Tree");
    measure::<Expr>("Expr");
    measure::<Rose>("Rose");
  });
}

#[test]
fn wide_fields_get_equal_shares() {
  let mut buf = Vec::with_capacity(512);
  let mut filled = [0u32; 12];
  for i in 0..2000u64 {
    fill(i, &mut buf, 512);
    let Wide(a, b, c, d, e, f, g, h, i, j, k, l) =
      Wide::arbitrary(&mut Unstructured::new(&buf)).unwrap();
    let all = [a, b, c, d, e, f, g, h, i, j, k, l];
    for (slot, place) in filled.iter_mut().zip(all) {
      *slot += u32::from(place.is_some());
    }
  }
  let (least, most) = (*filled.iter().min().unwrap(), *filled.iter().max().unwrap());
  assert!(least * 10 > most * 7, "{filled:?}");
}

#[test]
fn deterministic_same_bytes_same_value() {
  let mut buf = Vec::new();
  for seed in 0..100u64 {
    fill(seed, &mut buf, 256);
    let a = User::arbitrary(&mut Unstructured::new(&buf)).unwrap();
    let b = User::arbitrary(&mut Unstructured::new(&buf)).unwrap();
    assert_eq!(a, b);
  }
}

#[test]
fn borrowed_types_and_lifetimes() {
  let data: Vec<u8> = (0..512).map(|i| b'a' + (i % 26) as u8).collect();
  let start = data.as_ptr() as usize;
  let end = start + data.len();

  let b = Borrowed::arbitrary(&mut Unstructured::new(&data)).unwrap();
  if !b.text.is_empty() {
    assert!((start..end).contains(&(b.text.as_ptr() as usize)));
  }
  if !b.bytes.is_empty() {
    assert!((start..end).contains(&(b.bytes.as_ptr() as usize)));
  }
  let _ = b.cow;

  let node = BorrowedNode::arbitrary(&mut Unstructured::new(&data)).unwrap();
  if !node.label.is_empty() {
    assert!((start..end).contains(&(node.label.as_ptr() as usize)));
  }

  let two = TwoBorrowed::arbitrary(&mut Unstructured::new(&data)).unwrap();
  if !two.left.is_empty() {
    assert!((start..end).contains(&(two.left.as_ptr() as usize)));
  }
  if !two.right.is_empty() {
    assert!((start..end).contains(&(two.right.as_ptr() as usize)));
  }
}

#[test]
fn size_hint_does_not_recurse_and_never_lies() {
  assert_eq!(Fixed::try_size_hint(0).unwrap(), (5, Some(5)));
  assert_eq!(EnumHint::try_size_hint(0).unwrap(), (2, Some(3)));
  assert_eq!(
    PhantomOnly::<NotArbitrary>::try_size_hint(0).unwrap(),
    (1, Some(1))
  );
  assert_eq!(User::try_size_hint(0).unwrap(), (0, None));
  assert_eq!(Tree::try_size_hint(0).unwrap(), (0, None));
  assert_eq!(Expr::try_size_hint(0).unwrap(), (1, None));
  assert_eq!(Rose::try_size_hint(0).unwrap(), (1, None));

  fn check_bounds<T: for<'a> Arbitrary<'a>>(name: &str) {
    let (lo, hi) = T::size_hint(0);
    let mut buf = Vec::new();
    for seed in 0..200u64 {
      fill(seed, &mut buf, 64);
      let mut u = Unstructured::new(&buf);
      let before = u.len();
      let _ = T::arbitrary(&mut u).unwrap();
      let consumed = before - u.len();
      assert!(consumed >= lo, "{name}: consumed {consumed} < lo {lo}");
      if let Some(hi) = hi {
        assert!(consumed <= hi, "{name}: consumed {consumed} > hi {hi}");
      }
    }
  }

  check_bounds::<Fixed>("Fixed");
  check_bounds::<EnumHint>("EnumHint");
  check_bounds::<PhantomOnly<NotArbitrary>>("PhantomOnly");
  check_bounds::<User>("User");
  check_bounds::<Tree>("Tree");
  check_bounds::<Expr>("Expr");
}

#[test]
fn generic_and_phantom_bounds() {
  let mut buf = Vec::new();
  fill(3, &mut buf, 128);
  let _ = Trie::<u8>::arbitrary(&mut Unstructured::new(&buf)).unwrap();
  let _ = UserWithIds::arbitrary(&mut Unstructured::new(&buf)).unwrap();
  let _ = PhantomOnly::<NotArbitrary>::arbitrary(&mut Unstructured::new(&buf)).unwrap();
}

type Ptr<T> = Box<T>;

#[derive(Clone, Debug, PartialEq, ArbitraryArbitrary)]
enum AliasedPtrExpr {
  Leaf,
  Add(Ptr<Self>, Ptr<Self>),
  Mul(Ptr<Self>, Ptr<Self>),
}

#[test]
fn aliased_pointer_terminates_on_empty_input() {
  on_a_small_stack(|| {
    assert_eq!(
      AliasedPtrExpr::arbitrary(&mut Unstructured::new(&[])).unwrap(),
      AliasedPtrExpr::Leaf
    );
  });
}
