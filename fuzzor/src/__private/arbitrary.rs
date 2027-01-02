//! What an implementation of `arbitrary::Arbitrary` calls.
//!
//! Each recursive place reads from a slice of the octets that are left, so every value ends
//! whatever the input, except across a cycle inside a type that is not read (such as
//! `Result<_, Box<Self>>`).

// arbitrary links the standard library in every build.
#[cfg(not(feature = "std"))]
extern crate std;

use core::{iter, mem, ops::RangeBounds};
use std::vec::Vec;

use ::arbitrary::{Arbitrary, Error, MaxRecursionReached, Result, Unstructured};

use super::{
  Tried,
  range::{Ranged, ends},
};

pub type Height = fn(u32) -> Option<u32>;

/// Fixed varied octets used once a cut slice inside a recursive type runs dry.
static SPARE: &[u8; 64] = b"Fuzzor makes a leaf of these when a slice is used up: 0123456789";

/// Makes a leaf inside a recursive type, retrying once from `SPARE` if the cut slice refuses.
pub fn leaf<'a, T: Arbitrary<'a>>(u: &mut Unstructured<'a>) -> Result<T> {
  T::arbitrary(u).or_else(|_| T::arbitrary(&mut Unstructured::new(SPARE)))
}

/// The lower bound of an element's size hint, or `1` when recursion prevented computing it.
pub fn least(
  hint: impl FnOnce(usize) -> core::result::Result<(usize, Option<usize>), MaxRecursionReached>,
) -> usize {
  hint(0).map_or(1, |(lo, _)| lo)
}

/// A character: one octet where it is ASCII, else `char::arbitrary`.
pub fn character(u: &mut Unstructured<'_>) -> Result<char> {
  let b = u8::arbitrary(u)?;
  if b < 0x80 {
    Ok(char::from(b))
  } else {
    char::arbitrary(u)
  }
}

/// An ASCII character, so every character fits in a single UTF-8 octet.
pub fn ascii(u: &mut Unstructured<'_>) -> Result<char> {
  Ok(char::from(u8::arbitrary(u)? & 0x7f))
}

/// Cuts a slice of its own for a recursive place: field `k` of `n` (`following = n - k`) takes
/// `left / (following + 2)`.
pub fn part<'a>(u: &mut Unstructured<'a>, following: usize) -> Result<Unstructured<'a>> {
  let take = u.len() / (following + 2);
  Ok(Unstructured::new(u.bytes(take)?))
}

/// Calls a closure that makes a value.
pub fn make<'a, T>(
  u: &mut Unstructured<'a>,
  make: impl FnOnce(&mut Unstructured<'a>) -> Result<T>,
) -> Result<T> {
  make(u)
}

fn weighted(mut at: u64, weights: impl IntoIterator<Item = u64>) -> usize {
  for (i, weight) in weights.into_iter().enumerate() {
    if at < weight {
      return i;
    }
    at -= weight;
  }
  unreachable!()
}

/// The number of a variant, by weight. When no octets are left, one of those with the smallest
/// height.
#[track_caller]
pub fn pick(u: &mut Unstructured<'_>, name: &str, variants: &[(u32, Height)]) -> Result<usize> {
  let (mut active, mut only, mut all) = (0usize, 0usize, 0u64);
  for (i, &(weight, _)) in variants.iter().enumerate() {
    if weight > 0 {
      active += 1;
      only = i;
      all = all.saturating_add(u64::from(weight));
    }
  }
  assert!(all > 0, "the weights of all variants are 0");
  if !u.is_empty() {
    if active == 1 {
      return Ok(only);
    }
    let at = u.int_in_range(0..=all - 1)?;
    return Ok(weighted(
      at,
      variants.iter().map(|&(weight, _)| u64::from(weight)),
    ));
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
      return Ok(
        variants
          .iter()
          .zip(&heights)
          .position(|(&(weight, _), &h)| weight > 0 && h == Some(least))
          .unwrap(),
      );
    }
  }
  panic!("every `{name}` would hold another `{name}` without end");
}

/// Combines the discriminant size hint with the active variants' size hints.
pub fn enum_size_hint(variants: &[(u32, (usize, Option<usize>))]) -> (usize, Option<usize>) {
  let (mut active, mut total) = (0usize, 0u64);
  let mut body: Option<(usize, Option<usize>)> = None;
  for &(weight, hint) in variants {
    if weight > 0 {
      active += 1;
      total = total.saturating_add(u64::from(weight));
      body = Some(match body {
        Some(cur) => ::arbitrary::size_hint::or(cur, hint),
        None => hint,
      });
    }
  }
  let disc = if active <= 1 || total <= 1 {
    (0, Some(0))
  } else {
    let bytes = ((u64::BITS - (total - 1).leading_zeros()) as usize).div_ceil(8);
    (bytes, Some(bytes))
  };
  ::arbitrary::size_hint::and(disc, body.unwrap_or((0, Some(0))))
}

pub fn optional<'a, T>(
  u: &mut Unstructured<'a>,
  shared: bool,
  make: impl FnOnce(&mut Unstructured<'a>) -> Result<T>,
) -> Result<Option<T>> {
  if shared && u.is_empty() {
    return Ok(None);
  }
  if bool::arbitrary(u)? {
    Ok(Some(make(u)?))
  } else {
    Ok(None)
  }
}

/// Generates elements according to `len` and `shared`, returning the effective minimum length `lo`
/// (0 when at the bottom of a recursive field or unbounded).
fn fill<'a, T>(
  u: &mut Unstructured<'a>,
  shared: bool,
  len: Option<(usize, usize)>,
  least: usize,
  mut make: impl FnMut(&mut Unstructured<'a>) -> Result<T>,
  mut push: impl FnMut(T),
) -> Result<usize> {
  if shared && u.is_empty() {
    return Ok(0);
  }
  match len {
    None => {
      while !u.is_empty() && bool::arbitrary(u)? {
        push(make(u)?);
      }
      Ok(0)
    }
    Some((lo, hi)) if shared => {
      let cap = hi.min(u.len());
      if lo > cap {
        return Ok(0);
      }
      let n = u.int_in_range(lo..=cap)?;
      for i in 0..n {
        let take = u.len() / (n - i);
        let mut sub = Unstructured::new(u.bytes(take)?);
        push(make(&mut sub)?);
      }
      Ok(lo)
    }
    Some((lo, hi)) => {
      let step = least.max(1).saturating_mul(2);
      let cap = hi.min(lo.max(u.len() / step));
      let n = u.int_in_range(lo..=cap)?;
      for i in 0..n {
        if i >= lo && u.is_empty() {
          break;
        }
        push(make(u)?);
      }
      Ok(lo)
    }
  }
}

pub fn list<'a, C: FromIterator<T>, T>(
  u: &mut Unstructured<'a>,
  shared: bool,
  len: Option<(usize, usize)>,
  least: usize,
  make: impl FnMut(&mut Unstructured<'a>) -> Result<T>,
) -> Result<C> {
  let mut out = Vec::new();
  fill(u, shared, len, least, make, |item| out.push(item))?;
  Ok(out.into_iter().collect())
}

/// A set or a map: one that came out too short, since a value was made twice, is filled up.
pub fn set<'a, C, T>(
  u: &mut Unstructured<'a>,
  shared: bool,
  spare: bool,
  len: Option<(usize, usize)>,
  least: usize,
  mut make: impl FnMut(&mut Unstructured<'a>) -> Result<T>,
) -> Result<C>
where
  C: FromIterator<T> + Extend<T>,
  for<'b> &'b C: IntoIterator,
{
  let mut made: C = iter::empty().collect();
  let lo = fill(u, shared, len, least, &mut make, |item| made.extend([item]))?;
  if !shared {
    for _ in 0..100 {
      if made.held() >= lo || u.is_empty() {
        break;
      }
      made.extend([make(u)?]);
    }
    if spare && made.held() < lo {
      let mut spare_u = Unstructured::new(SPARE);
      for _ in 0..100 {
        if made.held() >= lo || spare_u.is_empty() {
          break;
        }
        made.extend([make(&mut spare_u)?]);
      }
    }
  }
  if lo == 0 || made.held() >= lo {
    Ok(made)
  } else {
    Err(Error::NotEnoughData)
  }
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

pub fn array<'a, T, const N: usize>(
  u: &mut Unstructured<'a>,
  shared: bool,
  mut make: impl FnMut(&mut Unstructured<'a>) -> Result<T>,
) -> Result<[T; N]> {
  let mut out = Vec::with_capacity(N);
  for i in 0..N {
    if shared {
      let take = u.len() / (N - i);
      let mut sub = Unstructured::new(u.bytes(take)?);
      out.push(make(&mut sub)?);
    } else {
      out.push(make(u)?);
    }
  }
  Ok(out.try_into().ok().unwrap())
}

pub fn text<'a, C: FromIterator<char>>(
  u: &mut Unstructured<'a>,
  len: Option<(usize, usize)>,
  make: impl FnMut(&mut Unstructured<'a>) -> Result<char>,
) -> Result<C> {
  list(u, false, len, 1, make)
}

#[track_caller]
pub fn range<T: Ranged>(u: &mut Unstructured<'_>, range: impl RangeBounds<T>) -> Result<T> {
  let (lo, hi) = ends(&range);
  if lo == hi {
    return Ok(lo);
  }
  let bits = match mem::size_of::<T>() {
    1 => u128::from(u8::arbitrary(u)?),
    2 => u128::from(u16::arbitrary(u)?),
    4 => {
      let b = u32::arbitrary(u)?;
      u128::from((u64::from(b.swap_bytes()) << 32) | u64::from(b))
    }
    8 => u128::from(u64::arbitrary(u)?.swap_bytes()),
    _ => u128::arbitrary(u)?.swap_bytes(),
  };
  Ok(T::at(bits, lo, hi))
}

pub fn through<'a, U, T>(
  u: &mut Unstructured<'a>,
  make: impl FnOnce(&mut Unstructured<'a>) -> Result<U>,
  turn: impl FnOnce(U) -> T,
) -> Result<T> {
  Ok(turn(make(u)?))
}

/// Refuses with `Error::IncorrectFormat` if no value passes within `attempts`.
///
/// When `spare` is true (inside a recursive type), once the cut slice cannot produce a passing
/// value, a final fallback reads from `SPARE`.
pub fn try_through<'a, U, T, R: Tried<T>>(
  u: &mut Unstructured<'a>,
  attempts: u32,
  spare: bool,
  mut make: impl FnMut(&mut Unstructured<'a>) -> Result<U>,
  mut turn: impl FnMut(U) -> R,
) -> Result<T> {
  for attempt in 0..attempts {
    if attempt > 0 && u.is_empty() {
      break;
    }
    match make(u) {
      Ok(raw) => {
        if let Some(value) = turn(raw).tried() {
          return Ok(value);
        }
      }
      Err(_) if spare => break,
      Err(err) => return Err(err),
    }
    if attempt + 1 < attempts && !u.is_empty() {
      let _ = u.bytes(1)?;
    }
  }
  if spare && attempts > 0 {
    let mut spare_u = Unstructured::new(SPARE);
    for attempt in 0..attempts {
      if attempt > 0 && spare_u.is_empty() {
        break;
      }
      if let Some(value) = turn(make(&mut spare_u)?).tried() {
        return Ok(value);
      }
      if attempt + 1 < attempts && !spare_u.is_empty() {
        let _ = spare_u.bytes(1)?;
      }
    }
  }
  Err(Error::IncorrectFormat)
}
