//! What an implementation of `quickcheck::Arbitrary` calls.
//!
//! The size of a `Gen` is the budget of the value that it makes.

// quickcheck links the standard library in every build.
#[cfg(not(feature = "std"))]
extern crate std;

pub use std::boxed::Box;

use core::{
  iter,
  ops::{Deref, RangeBounds},
};
use std::{rc::Rc, vec::Vec};

use ::quickcheck::{Arbitrary, Gen};

use super::{
  Tried,
  range::{Ranged, ends, nearer},
};
use crate::Budget;

pub type Smaller<T> = Box<dyn Iterator<Item = T>>;
pub type Height = fn(u32) -> Option<u32>;

/// One number of quickcheck is 0, 1 or the greatest one time in ten, which is a bad seed: several
/// are mixed.
fn bits(g: &mut Gen) -> u64 {
  (0..4).fold(0, |bits: u64, _| bits.rotate_left(17) ^ u64::arbitrary(g))
}

fn below(g: &mut Gen, n: usize) -> usize {
  ((u128::from(bits(g)) * n as u128) >> 64) as usize
}

fn size(g: &Gen) -> Budget {
  Budget::new(u32::try_from(g.size()).unwrap_or(u32::MAX))
}

/// A source of its own for a value of a cycle. Never of size 0, at which quickcheck's own lists
/// panic.
pub fn child(g: &mut Gen, budget: Budget) -> Gen {
  let seed = bits(g);
  Gen::from_size_and_seed(budget.get().max(1) as usize, seed)
}

/// Calls a closure that makes a value.
pub fn make<T>(g: &mut Gen, make: impl FnOnce(&mut Gen) -> T) -> T {
  make(g)
}

/// Calls a closure that looks at a value.
pub fn look<T, U>(value: &T, look: impl FnOnce(&T) -> U) -> U {
  look(value)
}

pub fn shares<const N: usize>(g: &mut Gen) -> [Budget; N] {
  size(g).shares(|n| below(g, n as usize) as u32)
}

fn weighted(g: &mut Gen, all: usize, weights: impl IntoIterator<Item = usize>) -> usize {
  let mut at = below(g, all);
  for (i, weight) in weights.into_iter().enumerate() {
    if at < weight {
      return i;
    }
    at -= weight;
  }
  unreachable!()
}

/// The number of a variant, by weight. When nothing is left, one of those with the smallest
/// height.
#[track_caller]
pub fn pick(g: &mut Gen, name: &str, variants: &[(u32, Height)]) -> usize {
  let all: usize = variants.iter().map(|(weight, _)| *weight as usize).sum();
  assert!(all > 0, "the weights of all variants are 0");
  if g.size() > 1 {
    return weighted(g, all, variants.iter().map(|(weight, _)| *weight as usize));
  }
  let mut heights = Vec::with_capacity(variants.len());
  for fuel in 1..=32 {
    heights.clear();
    let mut least: Option<u32> = None;
    for &(weight, height) in variants {
      let h = if weight > 0 { height(fuel) } else { None };
      if let Some(h) = h {
        least = Some(least.map_or(h, |cur| cur.min(h)));
      }
      heights.push(h);
    }
    if let Some(least) = least {
      let chosen = variants
        .iter()
        .zip(&heights)
        .map(|(&(weight, _), &h)| if h == Some(least) { weight as usize } else { 0 });
      let total: usize = chosen.clone().sum();
      return weighted(g, total, chosen);
    }
  }
  panic!("every `{name}` would hold another `{name}` without end");
}

pub fn optional<T>(
  g: &mut Gen,
  budget: Option<Budget>,
  make: impl FnOnce(&mut Gen, Budget) -> T,
) -> Option<T> {
  let empty = budget.is_some_and(|budget| budget.get() == 0);
  (!empty && bool::arbitrary(g)).then(|| {
    let budget = budget.unwrap_or_default();
    make(g, budget)
  })
}

/// How many values to make, and the budget of each.
fn length(g: &mut Gen, budget: Option<Budget>, len: Option<(usize, usize)>) -> (usize, Budget) {
  let most = budget.map_or(g.size(), |budget| budget.get() as usize);
  let n = match (budget, len) {
    (Some(budget), _) if budget.get() == 0 => 0,
    (Some(_), Some((lo, hi))) => usize::at(bits(g).into(), lo, hi.min(lo.max(most))),
    (None, Some((lo, hi))) => {
      usize::at(bits(g).into(), lo, hi.min(lo.saturating_add(100).max(most)))
    }
    // 0, 1, 2..4, 4..8, ..: each class as likely as the next, so that chains and wide values
    // both come up.
    (Some(_), None) => match below(g, most.ilog2() as usize + 2) {
      0 => 0,
      class => {
        let lo = 1 << (class - 1);
        (lo + below(g, lo)).min(most)
      }
    },
    (None, None) => below(g, most.max(1)),
  };
  let share = budget.unwrap_or_default();
  (n, share.divided(u32::try_from(n).unwrap_or(u32::MAX)))
}

pub fn list<C: FromIterator<T>, T>(
  g: &mut Gen,
  budget: Option<Budget>,
  len: Option<(usize, usize)>,
  mut make: impl FnMut(&mut Gen, Budget) -> T,
) -> C {
  let (n, budget) = length(g, budget, len);
  (0..n).map(|_| make(g, budget)).collect()
}

/// A set or a map: one that came out too short, since a value was made twice, is filled up.
#[track_caller]
pub fn set<C, T>(
  g: &mut Gen,
  budget: Option<Budget>,
  len: Option<(usize, usize)>,
  what: &str,
  mut make: impl FnMut(&mut Gen, Budget) -> T,
) -> C
where
  C: FromIterator<T> + Extend<T>,
  for<'a> &'a C: IntoIterator,
{
  let (n, budget) = length(g, budget, len);
  let mut made: C = (0..n).map(|_| make(g, budget)).collect();
  let least = len.map_or(0, |(lo, _)| lo.min(n));
  for _ in 0..100 {
    let count = made.held();
    if count >= least {
      return made;
    }
    made.extend((count..least).map(|_| make(g, budget)));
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

pub fn array<T, const N: usize>(
  g: &mut Gen,
  budget: Option<Budget>,
  mut make: impl FnMut(&mut Gen, Budget) -> T,
) -> [T; N] {
  let budget = budget.unwrap_or_default().divided(N as u32);
  core::array::from_fn(|_| make(g, budget))
}

/// The size from which a text takes its length, at least. Most values of a cycle are its leaves,
/// with a size near 1: their texts would all be empty.
const TEXT: usize = 8;

pub fn plain_text<T: Arbitrary>(g: &mut Gen) -> T {
  if g.size() < TEXT {
    T::arbitrary(&mut child(g, Budget::new(TEXT as u32)))
  } else {
    T::arbitrary(g)
  }
}

pub fn text<C: FromIterator<char>>(
  g: &mut Gen,
  len: Option<(usize, usize)>,
  mut make: impl FnMut(&mut Gen) -> char,
) -> C {
  let most = g.size().max(TEXT);
  let (lo, hi) = len.unwrap_or((0, most - 1));
  let n = usize::at(bits(g).into(), lo, hi.min(lo.saturating_add(100).max(most)));
  (0..n).map(|_| make(g)).collect()
}

/// An ASCII character, so every character fits in a single UTF-8 octet.
pub fn ascii(g: &mut Gen) -> char {
  char::from(u8::arbitrary(g) & 0x7f)
}

/// The bounds themselves come up one time in ten.
#[track_caller]
pub fn range<T: Ranged>(g: &mut Gen, range: impl RangeBounds<T>) -> T {
  let (lo, hi) = ends(&range);
  match below(g, 20) {
    0 => lo,
    1 => hi,
    _ => T::at(u128::from(bits(g)) << 64 | u128::from(bits(g)), lo, hi),
  }
}

pub fn through<U, T>(
  g: &mut Gen,
  make: impl FnOnce(&mut Gen) -> U,
  turn: impl FnOnce(U) -> T,
) -> T {
  turn(make(g))
}

/// quickcheck cannot refuse a value, so after the last attempt there is only a panic.
#[track_caller]
pub fn try_through<U, T, R: Tried<T>>(
  g: &mut Gen,
  attempts: u32,
  what: &str,
  mut make: impl FnMut(&mut Gen) -> U,
  mut turn: impl FnMut(U) -> R,
) -> T {
  for _ in 0..attempts {
    if let Some(value) = turn(make(g)).tried() {
      return value;
    }
  }
  panic!("{what}: {attempts} values one after another were refused")
}

pub fn nothing<T: 'static>() -> Smaller<T> {
  Box::new(iter::empty())
}

/// The smaller values of a struct, a variant or a tuple: each part is asked only when those before
/// it have no more.
pub struct Shrinker<S> {
  whole: Rc<S>,
  parts: Vec<Box<dyn FnOnce() -> Smaller<S>>>,
}

pub fn shrinker<S: Clone + 'static>(whole: &S) -> Shrinker<S> {
  Shrinker {
    whole: Rc::new(whole.clone()),
    parts: Vec::new(),
  }
}

impl<S: Clone + 'static> Shrinker<S> {
  /// The values of the same type that are inside: each may take the place of the whole.
  pub fn children(mut self, visit: impl Fn(&S, &mut Vec<S>) + 'static) -> Self {
    let whole = self.whole.clone();
    self.parts.push(Box::new(move || {
      let mut found = Vec::new();
      visit(&whole, &mut found);
      Box::new(found.into_iter())
    }));
    self
  }

  pub fn part<T: 'static>(
    mut self,
    get: impl Fn(&S) -> Smaller<T> + 'static,
    set: impl Fn(&mut S, T) + 'static,
  ) -> Self {
    let whole = self.whole.clone();
    self.parts.push(Box::new(move || {
      Box::new(get(&whole).map(move |part| {
        let mut smaller = S::clone(&whole);
        set(&mut smaller, part);
        smaller
      }))
    }));
    self
  }

  pub fn done(self) -> Smaller<S> {
    Box::new(self.parts.into_iter().flat_map(|part| part()))
  }
}

pub fn shrink_range<T: Ranged>(value: &T, range: impl RangeBounds<T>) -> Smaller<T> {
  let (lo, hi) = ends(&range);
  Box::new(nearer(*value, lo, hi))
}

pub fn shrink_optional<T: 'static>(
  value: &Option<T>,
  shrink: impl Fn(&T) -> Smaller<T>,
) -> Smaller<Option<T>> {
  match value {
    None => nothing(),
    Some(value) => Box::new(iter::once(None).chain(shrink(value).map(Some))),
  }
}

pub fn shrink_boxed<P, T>(value: &P, shrink: impl Fn(&T) -> Smaller<T>) -> Smaller<P>
where
  P: Deref<Target = T> + From<T> + 'static,
  T: 'static,
{
  Box::new(shrink(value).map(P::from))
}

/// Fewer values first, in ever smaller steps, then each value by itself.
fn shrink_values<T: Clone + 'static>(
  values: Vec<T>,
  least: usize,
  shrink: impl Fn(&T) -> Smaller<T> + 'static,
) -> impl Iterator<Item = Vec<T>> {
  let values: Rc<[T]> = values.into();
  let n = values.len();
  let all = values.clone();
  let fewer = iter::successors(Some(n.saturating_sub(least)), |&k| Some(k / 2))
    .take_while(|&k| k > 0)
    .flat_map(move |k| {
      let all = all.clone();
      (0..n)
        .step_by(k)
        .filter(move |at| at + k <= n)
        .map(move |at| {
          let mut fewer = all[..at].to_vec();
          fewer.extend_from_slice(&all[at + k..]);
          fewer
        })
    });
  let each = (0..n).flat_map(move |i| {
    let values = values.clone();
    shrink(&values[i]).map(move |value| {
      let mut smaller = values.to_vec();
      smaller[i] = value;
      smaller
    })
  });
  fewer.chain(each)
}

pub fn shrink_list<C, T>(
  value: &C,
  len: Option<(usize, usize)>,
  shrink: impl Fn(&T) -> Smaller<T> + 'static,
) -> Smaller<C>
where
  C: Clone + IntoIterator<Item = T> + FromIterator<T> + 'static,
  for<'a> &'a C: IntoIterator,
  T: Clone + 'static,
{
  let least = len.map_or(0, |(lo, _)| lo);
  let values: Vec<T> = value.clone().into_iter().collect();
  Box::new(
    shrink_values(values, least, shrink)
      .map(C::from_iter)
      // Two values of a set may have become one.
      .filter(move |c| least == 0 || c.held() >= least),
  )
}

pub fn shrink_array<T: Clone + 'static, const N: usize>(
  value: &[T; N],
  shrink: impl Fn(&T) -> Smaller<T> + 'static,
) -> Smaller<[T; N]> {
  let value = Rc::new(value.clone());
  Box::new((0..N).flat_map(move |i| {
    let value = value.clone();
    shrink(&value[i]).map(move |part| {
      let mut smaller = <[T; N]>::clone(&value);
      smaller[i] = part;
      smaller
    })
  }))
}

pub fn shrink_text<C>(
  value: &C,
  len: Option<(usize, usize)>,
  shrink: impl Fn(&char) -> Smaller<char> + 'static,
) -> Smaller<C>
where
  C: AsRef<str> + FromIterator<char> + 'static,
{
  let least = len.map_or(0, |(lo, _)| lo);
  let chars = value.as_ref().chars().collect();
  Box::new(shrink_values(chars, least, shrink).map(C::from_iter))
}
