//! What an implementation of `rand::distr::Distribution` calls.
//!
//! `Budget` itself is the distribution; `StandardUniform` delegates to `Budget::default()`.

use core::{marker::PhantomData, ops::RangeBounds};

use ::rand::{
  Rng,
  distr::{Distribution, StandardUniform},
};

use super::{
  Tried,
  range::{Ranged, ends},
};
pub use crate::Budget;

pub type Height = fn(u32) -> Option<u32>;

/// The minimum budget for a text or for each element of a non-recursive collection: without a
/// floor, leaf texts and large fixed-length collections would yield only empty elements.
const FLOOR: u32 = 8;

fn below<R: Rng + ?Sized>(rng: &mut R, n: usize) -> usize {
  ((u128::from(rng.next_u64()) * n as u128) >> 64) as usize
}

fn bits128<R: Rng + ?Sized>(rng: &mut R) -> u128 {
  (u128::from(rng.next_u64()) << 64) | u128::from(rng.next_u64())
}

/// What a non-recursive field receives.
pub const fn rest(budget: Budget) -> Budget {
  Budget::new((budget.get() as u64 * 3 / 4) as u32)
}

/// Splits `budget` across `N` recursive places at random cut points.
pub fn shares<R: Rng + ?Sized, const N: usize>(budget: Budget, rng: &mut R) -> [Budget; N] {
  budget.shares(|n| ((u128::from(rng.next_u64()) * u128::from(n)) >> 64) as u32)
}

/// Calls a closure that makes a value without a share.
pub fn make<R: Rng + ?Sized, T>(rng: &mut R, make: impl FnOnce(&mut R) -> T) -> T {
  make(rng)
}

/// Calls a closure that makes a value with its share of the budget.
pub fn make_with<R: Rng + ?Sized, T>(
  rng: &mut R,
  budget: Budget,
  make: impl FnOnce(&mut R, Budget) -> T,
) -> T {
  make(rng, budget)
}

fn weighted<R: Rng + ?Sized>(
  rng: &mut R,
  total: u64,
  weights: impl IntoIterator<Item = u32>,
) -> usize {
  let mut at = ((u128::from(rng.next_u64()) * u128::from(total)) >> 64) as u64;
  for (i, weight) in weights.into_iter().enumerate() {
    let w = u64::from(weight);
    if at < w {
      return i;
    }
    at -= w;
  }
  unreachable!()
}

/// The index of a variant, by weight. When no budget is left, one of those with the smallest
/// height.
#[track_caller]
pub fn pick<R: Rng + ?Sized>(
  budget: Budget,
  rng: &mut R,
  name: &str,
  variants: &[(u32, Height)],
) -> usize {
  let all: u64 = variants.iter().map(|&(weight, _)| u64::from(weight)).sum();
  assert!(all > 0, "the weights of all variants are 0");
  if budget.get() > 1 {
    return weighted(rng, all, variants.iter().map(|&(weight, _)| weight));
  }
  for fuel in 1..=32 {
    let mut least: Option<u32> = None;
    for &(weight, height) in variants {
      if weight > 0 {
        if let Some(h) = height(fuel) {
          least = Some(least.map_or(h, |cur| cur.min(h)));
        }
      }
    }
    if let Some(least) = least {
      let total: u64 = variants
        .iter()
        .filter_map(|&(weight, height)| {
          (weight > 0 && height(fuel) == Some(least)).then_some(u64::from(weight))
        })
        .sum();
      return weighted(
        rng,
        total,
        variants.iter().map(|&(weight, height)| {
          if weight > 0 && height(fuel) == Some(least) {
            weight
          } else {
            0
          }
        }),
      );
    }
  }
  panic!("every `{name}` would hold another `{name}` without end");
}

pub fn optional<R: Rng + ?Sized, T>(
  budget: Budget,
  shared: bool,
  rng: &mut R,
  make: impl FnOnce(&mut R, Budget) -> T,
) -> Option<T> {
  if shared && budget.get() == 0 {
    return None;
  }
  if <StandardUniform as Distribution<bool>>::sample(&StandardUniform, rng) {
    Some(make(rng, budget))
  } else {
    None
  }
}

/// How many values to make, and the budget of each.
fn length<R: Rng + ?Sized>(
  budget: Budget,
  shared: bool,
  len: Option<(usize, usize)>,
  rng: &mut R,
) -> (usize, Budget) {
  let most = budget.get() as usize;
  let n = match (shared, len) {
    (true, _) if most == 0 => 0,
    (true, Some((lo, hi))) => usize::at(bits128(rng), lo, hi.min(lo.max(most))),
    (false, Some((lo, hi))) => {
      let cap = hi.min(lo.saturating_add(100).max(most));
      usize::at(bits128(rng), lo, cap)
    }
    (_, None) if most == 0 => 0,
    (_, None) => {
      // 0, 1, 2..4, 4..8, ..: each class as likely as the next, so chains and wide values both
      // come up.
      match below(rng, most.ilog2() as usize + 2) {
        0 => 0,
        class => {
          let lo = 1usize << (class - 1);
          let hi = lo.saturating_add(lo - 1).min(most);
          lo + below(rng, (hi - lo) + 1)
        }
      }
    }
  };
  let share = budget.divided(u32::try_from(n).unwrap_or(u32::MAX));
  let share = if shared {
    share
  } else {
    Budget::new(share.get().max(FLOOR))
  };
  (n, share)
}

pub fn list<R: Rng + ?Sized, C: FromIterator<T>, T>(
  budget: Budget,
  shared: bool,
  len: Option<(usize, usize)>,
  rng: &mut R,
  mut make: impl FnMut(&mut R, Budget) -> T,
) -> C {
  let (n, share) = length(budget, shared, len, rng);
  (0..n).map(|_| make(rng, share)).collect()
}

/// A set or a map: one that came out too short because a value repeated is filled up.
#[track_caller]
pub fn set<R: Rng + ?Sized, C, T>(
  budget: Budget,
  shared: bool,
  len: Option<(usize, usize)>,
  what: &str,
  rng: &mut R,
  mut make: impl FnMut(&mut R, Budget) -> T,
) -> C
where
  C: FromIterator<T> + Extend<T>,
  for<'a> &'a C: IntoIterator,
{
  let (n, share) = length(budget, shared, len, rng);
  let mut made: C = (0..n).map(|_| make(rng, share)).collect();
  let least = len.map_or(0, |(lo, _)| lo.min(n));
  for _ in 0..100 {
    let count = made.held();
    if count >= least {
      return made;
    }
    made.extend((count..least).map(|_| make(rng, share)));
  }
  assert!(
    made.held() >= least,
    "{what}: found no {least} values that differ"
  );
  made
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

pub fn array<R: Rng + ?Sized, T, const N: usize>(
  budget: Budget,
  shared: bool,
  rng: &mut R,
  mut make: impl FnMut(&mut R, Budget) -> T,
) -> [T; N] {
  let share = budget.divided(u32::try_from(N).unwrap_or(u32::MAX));
  let share = if shared {
    share
  } else {
    Budget::new(share.get().max(FLOOR))
  };
  core::array::from_fn(|_| make(rng, share))
}

pub fn text<R: Rng + ?Sized, C: FromIterator<char>>(
  budget: Budget,
  len: Option<(usize, usize)>,
  rng: &mut R,
  mut make: impl FnMut(&mut R) -> char,
) -> C {
  let floored = Budget::new(budget.get().max(FLOOR));
  let (n, _) = length(floored, false, len, rng);
  (0..n).map(|_| make(rng)).collect()
}

/// A character: ASCII in half of the cases, else any Unicode scalar value.
pub fn character<R: Rng + ?Sized>(rng: &mut R) -> char {
  let b = <StandardUniform as Distribution<u8>>::sample(&StandardUniform, rng);
  if b < 0x80 {
    char::from(b)
  } else {
    <StandardUniform as Distribution<char>>::sample(&StandardUniform, rng)
  }
}

/// An ASCII character, so every character fits in a single UTF-8 octet.
pub fn ascii<R: Rng + ?Sized>(rng: &mut R) -> char {
  char::from(<StandardUniform as Distribution<u8>>::sample(&StandardUniform, rng) & 0x7f)
}

#[track_caller]
pub fn range<R: Rng + ?Sized, T: Ranged>(rng: &mut R, range: impl RangeBounds<T>) -> T {
  let (lo, hi) = ends(&range);
  T::at(bits128(rng), lo, hi)
}

pub fn through<R: Rng + ?Sized, U, T>(
  rng: &mut R,
  make: impl FnOnce(&mut R) -> U,
  turn: impl FnOnce(U) -> T,
) -> T {
  turn(make(rng))
}

#[track_caller]
pub fn try_through<R: Rng + ?Sized, U, T, O: Tried<T>>(
  rng: &mut R,
  attempts: u32,
  what: &str,
  mut make: impl FnMut(&mut R) -> U,
  mut turn: impl FnMut(U) -> O,
) -> T {
  for _ in 0..attempts {
    if let Some(value) = turn(make(rng)).tried() {
      return value;
    }
  }
  panic!("{what}: {attempts} values one after another were refused")
}

/// Samples a concrete non-recursive leaf by [`Budget`] where it has an implementation, else by
/// [`StandardUniform`].
pub struct Leaf<T>(PhantomData<fn() -> T>);

impl<T> Leaf<T> {
  #[allow(clippy::new_without_default)]
  pub const fn new() -> Self {
    Self(PhantomData)
  }
}

pub trait ByBudget<T> {
  fn fill<R: Rng + ?Sized>(&self, rng: &mut R, budget: Budget) -> T;
}

impl<T> ByBudget<T> for &Leaf<T>
where
  Budget: Distribution<T>,
{
  fn fill<R: Rng + ?Sized>(&self, rng: &mut R, budget: Budget) -> T {
    <Budget as Distribution<T>>::sample(&budget, rng)
  }
}

pub trait ByRand<T> {
  fn fill<R: Rng + ?Sized>(&self, rng: &mut R, budget: Budget) -> T
  where
    StandardUniform: Distribution<T>;
}

impl<T> ByRand<T> for Leaf<T> {
  fn fill<R: Rng + ?Sized>(&self, rng: &mut R, _: Budget) -> T
  where
    StandardUniform: Distribution<T>,
  {
    <StandardUniform as Distribution<T>>::sample(&StandardUniform, rng)
  }
}

macro_rules! plain {
  ($($t:ty)*) => {
    $(impl Distribution<$t> for Budget {
      fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> $t {
        <StandardUniform as Distribution<$t>>::sample(&StandardUniform, rng)
      }
    })*
  };
}

plain!(bool char u8 u16 u32 u64 u128 i8 i16 i32 i64 i128 f32 f64);

impl Distribution<usize> for Budget {
  fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> usize {
    rng.next_u64() as usize
  }
}

impl Distribution<isize> for Budget {
  fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> isize {
    rng.next_u64() as isize
  }
}

impl Distribution<()> for Budget {
  fn sample<R: Rng + ?Sized>(&self, _: &mut R) {}
}

impl<T> Distribution<PhantomData<T>> for Budget {
  fn sample<R: Rng + ?Sized>(&self, _: &mut R) -> PhantomData<T> {
    PhantomData
  }
}

impl<T> Distribution<Option<T>> for Budget
where
  Budget: Distribution<T>,
{
  fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Option<T> {
    optional(*self, true, rng, |r, b| {
      <Budget as Distribution<T>>::sample(&b, r)
    })
  }
}

impl<T, const N: usize> Distribution<[T; N]> for Budget
where
  Budget: Distribution<T>,
{
  fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> [T; N] {
    array(*self, true, rng, |r, b| {
      <Budget as Distribution<T>>::sample(&b, r)
    })
  }
}

macro_rules! tuple {
  ($n:literal $($t:ident)+) => {
    impl<$($t),+> Distribution<($($t,)+)> for Budget
    where
      $(Budget: Distribution<$t>),+
    {
      fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> ($($t,)+) {
        let b = self.divided($n);
        ($(<Budget as Distribution<$t>>::sample(&b, rng),)+)
      }
    }
  };
}

tuple!(1 A);
tuple!(2 A B);
tuple!(3 A B C);
tuple!(4 A B C D);
tuple!(5 A B C D E);
tuple!(6 A B C D E F);
tuple!(7 A B C D E F G);
tuple!(8 A B C D E F G H);
tuple!(9 A B C D E F G H I);
tuple!(10 A B C D E F G H I J);
tuple!(11 A B C D E F G H I J K);
tuple!(12 A B C D E F G H I J K L);

#[cfg(any(feature = "std", feature = "alloc"))]
mod heap {
  #[cfg(target_has_atomic = "ptr")]
  use std::sync::Arc;
  use std::{
    borrow::Cow,
    boxed::Box,
    collections::{BTreeMap, BTreeSet, BinaryHeap, LinkedList, VecDeque},
    rc::Rc,
    string::String,
    vec::Vec,
  };

  use super::*;

  impl Distribution<String> for Budget {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> String {
      text(*self, None, rng, character)
    }
  }

  impl Distribution<Box<str>> for Budget {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Box<str> {
      <Budget as Distribution<String>>::sample(self, rng).into_boxed_str()
    }
  }

  impl<'a> Distribution<Cow<'a, str>> for Budget {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Cow<'a, str> {
      Cow::Owned(<Budget as Distribution<String>>::sample(self, rng))
    }
  }

  impl<T> Distribution<Box<[T]>> for Budget
  where
    Budget: Distribution<T>,
  {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Box<[T]> {
      <Budget as Distribution<Vec<T>>>::sample(self, rng).into_boxed_slice()
    }
  }

  impl<'a, T: Clone> Distribution<Cow<'a, [T]>> for Budget
  where
    Budget: Distribution<T>,
  {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Cow<'a, [T]> {
      Cow::Owned(<Budget as Distribution<Vec<T>>>::sample(self, rng))
    }
  }

  impl<T> Distribution<Box<T>> for Budget
  where
    Budget: Distribution<T>,
  {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Box<T> {
      Box::new(<Budget as Distribution<T>>::sample(self, rng))
    }
  }

  impl<T> Distribution<Rc<T>> for Budget
  where
    Budget: Distribution<T>,
  {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Rc<T> {
      Rc::new(<Budget as Distribution<T>>::sample(self, rng))
    }
  }

  #[cfg(target_has_atomic = "ptr")]
  impl<T> Distribution<Arc<T>> for Budget
  where
    Budget: Distribution<T>,
  {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Arc<T> {
      Arc::new(<Budget as Distribution<T>>::sample(self, rng))
    }
  }

  macro_rules! seq {
    ($($name:ident $(: $bound:path)?),* $(,)?) => {
      $(impl<T $(: $bound)?> Distribution<$name<T>> for Budget
      where
        Budget: Distribution<T>,
      {
        fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> $name<T> {
          list(*self, true, None, rng, |r, b| {
            <Budget as Distribution<T>>::sample(&b, r)
          })
        }
      })*
    };
  }

  seq!(Vec, VecDeque, LinkedList, BinaryHeap: Ord, BTreeSet: Ord);

  impl<K: Ord, V> Distribution<BTreeMap<K, V>> for Budget
  where
    Budget: Distribution<K> + Distribution<V>,
  {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> BTreeMap<K, V> {
      list(*self, true, None, rng, |r, b| {
        let b = b.divided(2);
        (
          <Budget as Distribution<K>>::sample(&b, r),
          <Budget as Distribution<V>>::sample(&b, r),
        )
      })
    }
  }
}

#[cfg(feature = "std")]
mod hash {
  use core::hash::{BuildHasher, Hash};
  use std::collections::{HashMap, HashSet};

  use super::*;

  impl<T: Eq + Hash, S: BuildHasher + Default> Distribution<HashSet<T, S>> for Budget
  where
    Budget: Distribution<T>,
  {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> HashSet<T, S> {
      list(*self, true, None, rng, |r, b| {
        <Budget as Distribution<T>>::sample(&b, r)
      })
    }
  }

  impl<K: Eq + Hash, V, S: BuildHasher + Default> Distribution<HashMap<K, V, S>> for Budget
  where
    Budget: Distribution<K> + Distribution<V>,
  {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> HashMap<K, V, S> {
      list(*self, true, None, rng, |r, b| {
        let b = b.divided(2);
        (
          <Budget as Distribution<K>>::sample(&b, r),
          <Budget as Distribution<V>>::sample(&b, r),
        )
      })
    }
  }
}
