//! What an implementation of `proptest::arbitrary::Arbitrary` calls.
//!
//! Recursive types take [`Budget`] as `Parameters` and build their strategies lazily inside
//! `new_tree`; non-recursive types take `()`.

use core::{fmt, iter, marker::PhantomData, ops::RangeBounds};
use std::{boxed::Box, vec::Vec};

use ::proptest::{
  arbitrary::Arbitrary,
  array::UniformArrayStrategy,
  collection::{self, SizeRange},
  option::{self, Probability},
  strategy::{BoxedStrategy, LazyJust, NewTree, Strategy, ValueTree},
  test_runner::TestRunner,
};

use super::{
  Tried,
  range::{Ranged, ends},
};
pub use crate::Budget;

pub type Height = fn(u32) -> Option<u32>;
pub type Tr<T> = Box<dyn ValueTree<Value = T>>;
pub type Arm<T> = (u32, Height, fn(Budget) -> BoxedStrategy<T>);

fn below(runner: &mut TestRunner, n: u32) -> u32 {
  if n <= 1 {
    0
  } else {
    (0..n).new_tree(runner).unwrap().current()
  }
}

fn shares<const N: usize>(budget: Budget, runner: &mut TestRunner) -> [Budget; N] {
  budget.shares(|n| below(runner, n))
}

/// The `Parameters` of a type, filled from a share of the budget.
///
/// `TAKES` counts the [`Budget`]s among the parameters at compile time.
#[diagnostic::on_unimplemented(
  message = "`{Self}` has no place for a budget",
  note = "mark the cycle field in that type `recursive`, or provide a `proptest` strategy on this field"
)]
pub trait Params: Default {
  const TAKES: u32;
  fn draw(left: &mut u32, runner: &mut TestRunner) -> Self;
}

impl Params for Budget {
  const TAKES: u32 = 1;

  fn draw(left: &mut u32, _: &mut TestRunner) -> Self {
    Budget::new(*left)
  }
}

impl Params for SizeRange {
  const TAKES: u32 = 0;

  fn draw(left: &mut u32, runner: &mut TestRunner) -> Self {
    if *left == 0 {
      return (0..=0).into();
    }
    let k = below(runner, left.ilog2() + 1);
    let lo = 1u32 << k;
    let n = (lo + below(runner, lo)).min(*left);
    *left /= n;
    (0..=n as usize).into()
  }
}

impl Params for () {
  const TAKES: u32 = 0;

  fn draw(_: &mut u32, _: &mut TestRunner) {}
}

/// At zero share, as good as never `Some`: the smallest positive probability proptest accepts.
impl Params for Probability {
  const TAKES: u32 = 0;

  fn draw(left: &mut u32, _: &mut TestRunner) -> Self {
    if *left == 0 {
      Probability::new(f64::MIN_POSITIVE)
    } else {
      Self::default()
    }
  }
}

#[cfg(feature = "std")]
impl Params for ::proptest::string::StringParam {
  const TAKES: u32 = 0;

  fn draw(_: &mut u32, _: &mut TestRunner) -> Self {
    Self::default()
  }
}

macro_rules! tuple_params {
  ($($t:ident)+) => {
    impl<$($t: Params),+> Params for ($($t,)+) {
      const TAKES: u32 = 0 $(+ $t::TAKES)+;

      fn draw(left: &mut u32, runner: &mut TestRunner) -> Self {
        ($(
          if $t::TAKES > 0 {
            $t::draw(&mut (*left / Self::TAKES * $t::TAKES), runner)
          } else {
            $t::draw(left, runner)
          },
        )+)
      }
    }
  };
}

tuple_params!(A);
tuple_params!(A B);
tuple_params!(A B C);
tuple_params!(A B C D);
tuple_params!(A B C D E);
tuple_params!(A B C D E F);
tuple_params!(A B C D E F G);
tuple_params!(A B C D E F G H);
tuple_params!(A B C D E F G H I);
tuple_params!(A B C D E F G H I J);

pub const fn takes<P: Params>() {
  assert!(
    P::TAKES > 0,
    "a `recursive` field whose type takes no budget: mark the field of that type that leads back here `recursive`, or give this one a `proptest` strategy"
  );
}

struct Lazy<T, F>(F, PhantomData<fn() -> T>);

impl<T, F> fmt::Debug for Lazy<T, F> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("Lazy")
  }
}

impl<T, F> Strategy for Lazy<T, F>
where
  T: fmt::Debug + 'static,
  F: Fn(&mut TestRunner) -> NewTree<BoxedStrategy<T>>,
{
  type Tree = Tr<T>;
  type Value = T;

  fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
    (self.0)(runner)
  }
}

fn lazy<T: fmt::Debug + 'static>(
  f: impl Fn(&mut TestRunner) -> NewTree<BoxedStrategy<T>> + 'static,
) -> BoxedStrategy<T> {
  Lazy(f, PhantomData).boxed()
}

/// Any value of `T` using its default `Arbitrary` implementation.
pub fn any<T: Arbitrary + 'static>() -> BoxedStrategy<T>
where
  T::Strategy: 'static,
{
  <T as Arbitrary>::arbitrary().boxed()
}

/// Boxes a strategy expression produced by user code.
pub fn strategy<T: fmt::Debug + 'static, S: Strategy<Value = T> + 'static>(
  s: S,
) -> BoxedStrategy<T> {
  s.boxed()
}

/// Calls a user strategy function with a budget share.
pub fn make_with<T: fmt::Debug + 'static, S: Strategy<Value = T> + 'static>(
  budget: Budget,
  make: impl FnOnce(Budget) -> S,
) -> BoxedStrategy<T> {
  make(budget).boxed()
}

/// A recursive place whose type is checked at compile time to take a budget.
pub fn must<T: Arbitrary + 'static>(budget: Budget) -> BoxedStrategy<T>
where
  T::Strategy: 'static,
  T::Parameters: Params,
{
  const { takes::<T::Parameters>() }
  hand::<T>(budget)
}

/// A recursive place in a generic container whose parameter may or may not take a budget.
pub fn hand<T: Arbitrary + 'static>(budget: Budget) -> BoxedStrategy<T>
where
  T::Strategy: 'static,
  T::Parameters: Params,
{
  lazy(move |runner| {
    let params = T::Parameters::draw(&mut { budget.get() }, runner);
    T::arbitrary_with(params).boxed().new_tree(runner)
  })
}

/// Divides `budget` lazily among `N` recursive places inside `new_tree`.
pub fn made<T: fmt::Debug + 'static, const N: usize>(
  budget: Budget,
  make: impl Fn([Budget; N]) -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<T> {
  lazy(move |runner| {
    let parts = shares::<N>(budget, runner);
    make(parts).new_tree(runner)
  })
}

fn below_u64(runner: &mut TestRunner, n: u64) -> u64 {
  if n <= 1 {
    0
  } else {
    (0..n).new_tree(runner).unwrap().current()
  }
}

fn pick_weighted(
  runner: &mut TestRunner,
  total: u64,
  weights: impl IntoIterator<Item = u32>,
) -> usize {
  let mut at = below_u64(runner, total);
  for (i, weight) in weights.into_iter().enumerate() {
    let w = u64::from(weight);
    if at < w {
      return i;
    }
    at -= w;
  }
  unreachable!()
}

/// Enum strategy with our own `Flip` value tree offering terminating variants once and first.
pub fn arms<T: fmt::Debug + 'static, const N: usize>(
  budget: Budget,
  name: &'static str,
  variants: [Arm<T>; N],
) -> BoxedStrategy<T> {
  let variants: Vec<Arm<T>> = variants.into();
  lazy(move |runner| {
    let total: u64 = variants.iter().map(|&(w, _, _)| u64::from(w)).sum();
    assert!(total > 0, "the weights of all variants are 0");

    let mut heights = Vec::with_capacity(variants.len());
    let mut ends: Vec<usize> = Vec::new();
    for fuel in 1..=32 {
      heights.clear();
      let mut least: Option<u32> = None;
      for &(weight, height, _) in &variants {
        let h = if weight > 0 { height(fuel) } else { None };
        if let Some(h) = h {
          least = Some(least.map_or(h, |cur| cur.min(h)));
        }
        heights.push(h);
      }
      if let Some(least) = least {
        for (i, (&(weight, _, _), &h)) in variants.iter().zip(&heights).enumerate() {
          if weight > 0 && h == Some(least) {
            ends.push(i);
          }
        }
        break;
      }
    }
    assert!(
      !ends.is_empty(),
      "every `{name}` would hold another `{name}` without end"
    );

    let chosen = if budget.get() <= 1 {
      let end_total: u64 = ends.iter().map(|&i| u64::from(variants[i].0)).sum();
      let pos = pick_weighted(runner, end_total, ends.iter().map(|&i| variants[i].0));
      ends[pos]
    } else {
      pick_weighted(runner, total, variants.iter().map(|&(w, _, _)| w))
    };

    let now = (variants[chosen].2)(budget).new_tree(runner)?;
    let chosen_ends = ends.contains(&chosen);
    let others: Vec<fn(Budget) -> BoxedStrategy<T>> = ends
      .iter()
      .copied()
      .filter(|&i| if chosen_ends { i < chosen } else { true })
      .map(|i| variants[i].2)
      .collect();
    if others.is_empty() {
      return Ok(now);
    }
    let rng = runner.new_rng();
    let run = TestRunner::new_with_rng(runner.config().clone(), rng);
    Ok(Box::new(Flip {
      now,
      old: None,
      next: 0,
      others,
      run,
    }))
  })
}

/// Before shrinking within its variant, offers each terminating variant once, built lazily.
struct Flip<T: 'static> {
  now: Tr<T>,
  old: Option<Tr<T>>,
  next: usize,
  others: Vec<fn(Budget) -> BoxedStrategy<T>>,
  run: TestRunner,
}

impl<T: fmt::Debug> ValueTree for Flip<T> {
  type Value = T;

  fn current(&self) -> T {
    self.now.current()
  }

  fn simplify(&mut self) -> bool {
    if self.old.take().is_some() {
      self.next = self.others.len();
    }
    while let Some(&make) = self.others.get(self.next) {
      self.next += 1;
      if let Ok(tree) = make(Budget::new(0)).new_tree(&mut self.run) {
        self.old = Some(core::mem::replace(&mut self.now, tree));
        return true;
      }
    }
    self.now.simplify()
  }

  fn complicate(&mut self) -> bool {
    match self.old.take() {
      Some(tree) => {
        self.now = tree;
        true
      }
      None => self.now.complicate(),
    }
  }
}

pub fn optional<T: fmt::Debug + 'static>(
  budget: Option<Budget>,
  make: impl Fn(Budget) -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<Option<T>> {
  lazy(move |runner| {
    if budget.is_some_and(|b| b.get() == 0) {
      return Ok(Box::new(LazyJust::new(|| None)));
    }
    let inner = make(budget.unwrap_or_default());
    option::of(inner).boxed().new_tree(runner)
  })
}

fn size_for(
  budget: Option<Budget>,
  len: Option<(usize, usize)>,
  runner: &mut TestRunner,
) -> (SizeRange, usize, Budget) {
  match (budget, len) {
    (Some(b), None) => {
      let mut left = b.get();
      let range = SizeRange::draw(&mut left, runner);
      (range, 0, Budget::new(left))
    }
    (Some(b), Some((lo, hi))) => {
      let most = b.get() as usize;
      let cap = hi.min(lo.max(most));
      let n = if cap == lo {
        lo
      } else if lo == 0 && cap > 0 {
        let cap_u32 = u32::try_from(cap).unwrap_or(u32::MAX);
        match below(runner, cap_u32.ilog2() + 2) {
          0 => 0,
          class => {
            let start = 1u32 << (class - 1);
            let end = start.saturating_add(start - 1).min(cap_u32);
            (start + below(runner, (end - start) + 1)) as usize
          }
        }
      } else {
        (lo..=cap).new_tree(runner).unwrap().current()
      };
      let elem_b = b.divided(u32::try_from(n.max(1)).unwrap_or(u32::MAX));
      ((lo..=n).into(), lo, elem_b)
    }
    (None, Some((lo, hi))) => {
      let cap = hi.min(lo.saturating_add(100));
      ((lo..=cap).into(), lo, Budget::default())
    }
    (None, None) => (SizeRange::default(), 0, Budget::default()),
  }
}

pub fn list<C, T>(
  budget: Option<Budget>,
  len: Option<(usize, usize)>,
  make: impl Fn(Budget) -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<C>
where
  C: FromIterator<T> + fmt::Debug + 'static,
  T: fmt::Debug + 'static,
{
  lazy(move |runner| {
    if budget.is_some_and(|b| b.get() == 0) {
      return Ok(Box::new(LazyJust::new(|| {
        iter::empty::<T>().collect::<C>()
      })));
    }
    let (range, _, elem_b) = size_for(budget, len, runner);
    collection::vec(make(elem_b), range)
      .prop_map(|items| items.into_iter().collect::<C>())
      .boxed()
      .new_tree(runner)
  })
}

/// A set or a map: rejects when duplicates leave fewer than the lower bound.
pub fn set<C, T>(
  budget: Option<Budget>,
  len: Option<(usize, usize)>,
  what: &'static str,
  make: impl Fn(Budget) -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<C>
where
  C: FromIterator<T> + fmt::Debug + 'static,
  for<'a> &'a C: IntoIterator,
  T: fmt::Debug + 'static,
{
  lazy(move |runner| {
    if budget.is_some_and(|b| b.get() == 0) {
      return Ok(Box::new(LazyJust::new(|| {
        iter::empty::<T>().collect::<C>()
      })));
    }
    let (range, least, elem_b) = size_for(budget, len, runner);
    let base = collection::vec(make(elem_b), range);
    if least == 0 {
      base
        .prop_map(|items| items.into_iter().collect::<C>())
        .boxed()
        .new_tree(runner)
    } else {
      base
        .prop_filter_map(what, move |items| {
          let built: C = items.into_iter().collect();
          (built.held() >= least).then_some(built)
        })
        .boxed()
        .new_tree(runner)
    }
  })
}

trait Count {
  fn held(&self) -> usize;
}

impl<C> Count for C
where
  for<'a> &'a C: IntoIterator,
{
  fn held(&self) -> usize {
    self.into_iter().count()
  }
}

pub fn array<T: fmt::Debug + 'static, const N: usize>(
  budget: Option<Budget>,
  make: impl Fn(Budget) -> BoxedStrategy<T> + 'static,
) -> BoxedStrategy<[T; N]> {
  lazy(move |runner| {
    let elem_b = budget.unwrap_or_default().divided(N as u32);
    UniformArrayStrategy::new(make(elem_b))
      .boxed()
      .new_tree(runner)
  })
}

/// Text length takes a floor of 8 when bounded by a share so names at leaves are not mostly empty.
const TEXT: usize = 8;

pub fn text<C: FromIterator<char> + fmt::Debug + 'static>(
  budget: Option<Budget>,
  len: Option<(usize, usize)>,
  ch: BoxedStrategy<char>,
) -> BoxedStrategy<C> {
  let range: SizeRange = match (budget, len) {
    (_, Some((lo, hi))) => (lo..=hi.min(lo.saturating_add(100))).into(),
    (Some(b), None) => (0..=(b.get() as usize).clamp(TEXT, 100)).into(),
    (None, None) => SizeRange::default(),
  };
  collection::vec(ch, range)
    .prop_map(|chars| chars.into_iter().collect::<C>())
    .boxed()
}

/// Strategy for an ASCII character, so every character fits in a single UTF-8 octet.
pub fn ascii() -> BoxedStrategy<char> {
  range('\0'..='\x7f')
}

/// Numbers and `char`s with a `proptest` range strategy.
pub trait ProptestRanged: Ranged {
  fn strategy(lo: Self, hi: Self) -> BoxedStrategy<Self>;
}

macro_rules! ranged_strategy {
  ($($t:ty)*) => {
    $(impl ProptestRanged for $t {
      fn strategy(lo: Self, hi: Self) -> BoxedStrategy<Self> {
        (lo..=hi).boxed()
      }
    })*
  };
}

ranged_strategy!(u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64);

impl ProptestRanged for char {
  fn strategy(lo: Self, hi: Self) -> BoxedStrategy<Self> {
    ::proptest::char::range(lo, hi).boxed()
  }
}

#[track_caller]
pub fn range<T: ProptestRanged>(range: impl RangeBounds<T>) -> BoxedStrategy<T> {
  let (lo, hi) = ends(&range);
  if lo == hi {
    return ::proptest::strategy::Just(lo).boxed();
  }
  T::strategy(lo, hi)
}

pub fn through<U: fmt::Debug + 'static, T: fmt::Debug + 'static>(
  source: BoxedStrategy<U>,
  turn: impl Fn(U) -> T + 'static,
) -> BoxedStrategy<T> {
  source.prop_map(turn).boxed()
}

/// Rejects via `prop_filter_map` when `turn` refuses a candidate value.
pub fn try_through<U, T, R>(
  source: BoxedStrategy<U>,
  what: &'static str,
  turn: impl Fn(U) -> R + 'static,
) -> BoxedStrategy<T>
where
  U: fmt::Debug + 'static,
  T: fmt::Debug + 'static,
  R: Tried<T>,
{
  source
    .prop_filter_map(what, move |value| turn(value).tried())
    .boxed()
}
