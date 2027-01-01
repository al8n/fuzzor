//! Types whose implementations `build.rs` writes from models, without a macro.

#![allow(missing_docs)]

include!(concat!(env!("OUT_DIR"), "/words.rs"));

pub mod arbitrary_words {
  use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque},
  };

  use super::{ArrayVec, Even, ThinVec};

  pub mod other {
    #[derive(Clone, Debug, PartialEq, fuzzor::ArbitraryArbitrary)]
    pub struct Same {
      pub n: u8,
    }
  }

  pub type Several<T> = Vec<T>;
  pub type Id = u16;

  pub fn hello(_: &mut fuzzor::arbitrary::Unstructured<'_>) -> fuzzor::arbitrary::Result<String> {
    Ok("hello".into())
  }

  pub fn limits() -> std::ops::RangeInclusive<i64> {
    -20..=-10
  }

  pub fn seven() -> u8 {
    7
  }

  pub fn ordered((a, b): (u32, u32)) -> (u32, u32) {
    (a.min(b), a.max(b))
  }

  /// Always refuses `TryFrom<u8>`.
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub struct NeverFrom(pub u8);

  impl TryFrom<u8> for NeverFrom {
    type Error = ();

    fn try_from(_: u8) -> Result<Self, ()> {
      Err(())
    }
  }

  include!(concat!(env!("OUT_DIR"), "/arbitrary_words.rs"));
}

pub mod proptest_words {
  use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};

  use super::{ArrayVec, Even, ThinVec};

  pub mod other {
    #[derive(Clone, Debug, PartialEq, fuzzor::ProptestArbitrary)]
    pub struct Same {
      pub n: u8,
    }
  }

  pub type Several<T> = Vec<T>;
  pub type Id = u16;

  pub fn hello() -> fuzzor::proptest::strategy::Just<String> {
    fuzzor::proptest::strategy::Just("hello".into())
  }

  pub fn limits() -> std::ops::RangeInclusive<i64> {
    -20..=-10
  }

  pub fn seven() -> u8 {
    7
  }

  pub fn ordered((a, b): (u32, u32)) -> (u32, u32) {
    (a.min(b), a.max(b))
  }

  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub struct NeverFrom(pub u8);

  impl TryFrom<u8> for NeverFrom {
    type Error = ();

    fn try_from(_: u8) -> Result<Self, ()> {
      Err(())
    }
  }

  include!(concat!(env!("OUT_DIR"), "/proptest_words.rs"));
}

pub mod rand_words {
  use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};

  use fuzzor::rand::{
    Rng,
    distr::{Distribution, StandardUniform},
  };

  use super::{ArrayVec, Even, ThinVec};

  pub mod other {
    #[derive(Clone, Debug, PartialEq, fuzzor::RandDistribution)]
    pub struct Same {
      pub n: u8,
    }
  }

  pub type Several<T> = Vec<T>;
  pub type Id = u16;
  pub type AliasText = String;
  pub type AliasIndex = usize;

  /// Foreign type that implements only `StandardUniform`, not `Budget`.
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub struct Foreign(pub u16);

  impl Distribution<Foreign> for StandardUniform {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> Foreign {
      Foreign((rng.next_u32() as u16) | 1)
    }
  }

  pub fn hello<R: Rng + ?Sized>(_: &mut R) -> String {
    "hello".into()
  }

  pub fn limits() -> std::ops::RangeInclusive<i64> {
    -20..=-10
  }

  pub fn seven() -> u8 {
    7
  }

  pub fn ordered((a, b): (u32, u32)) -> (u32, u32) {
    (a.min(b), a.max(b))
  }

  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub struct NeverFrom(pub u8);

  impl TryFrom<u8> for NeverFrom {
    type Error = ();

    fn try_from(_: u8) -> Result<Self, ()> {
      Err(())
    }
  }

  include!(concat!(env!("OUT_DIR"), "/rand_words.rs"));
}

use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};

use fuzzor::quickcheck::Gen;

pub type Id = u16;

/// Even numbers alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Even(pub u32);

impl TryFrom<u32> for Even {
  type Error = u32;

  fn try_from(n: u32) -> Result<Self, u32> {
    if n % 2 == 0 { Ok(Self(n)) } else { Err(n) }
  }
}

impl From<u8> for Even {
  fn from(n: u8) -> Self {
    Self(u32::from(n) * 2)
  }
}

impl Even {
  pub fn new(n: u32) -> Option<Self> {
    Self::try_from(n).ok()
  }
}

pub fn hello(_: &mut Gen) -> String {
  "hello".into()
}

pub fn to_empty(text: &str) -> Box<dyn Iterator<Item = String>> {
  Box::new((!text.is_empty()).then(String::new).into_iter())
}

pub fn limits() -> std::ops::RangeInclusive<i64> {
  -20..=-10
}

pub fn seven() -> u8 {
  7
}

pub fn ordered((a, b): (u32, u32)) -> (u32, u32) {
  (a.min(b), a.max(b))
}

/// A list that quickcheck has no implementation for.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrayVec<T, const N: usize>(pub Vec<T>);

impl<T, const N: usize> FromIterator<T> for ArrayVec<T, N> {
  fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
    let values: Vec<T> = values.into_iter().collect();
    assert!(values.len() <= N, "more than {N} values");
    Self(values)
  }
}

impl<T, const N: usize> IntoIterator for ArrayVec<T, N> {
  type Item = T;
  type IntoIter = std::vec::IntoIter<T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.into_iter()
  }
}

impl<'a, T, const N: usize> IntoIterator for &'a ArrayVec<T, N> {
  type Item = &'a T;
  type IntoIter = std::slice::Iter<'a, T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.iter()
  }
}

/// A foreign list collecting `T` directly (no backing-array convention).
#[derive(Clone, Debug, PartialEq)]
pub struct ThinVec<T>(pub Vec<T>);

impl<T> FromIterator<T> for ThinVec<T> {
  fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
    Self(values.into_iter().collect())
  }
}

impl<T> IntoIterator for ThinVec<T> {
  type Item = T;
  type IntoIter = std::vec::IntoIter<T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.into_iter()
  }
}

impl<'a, T> IntoIterator for &'a ThinVec<T> {
  type Item = &'a T;
  type IntoIter = std::slice::Iter<'a, T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.iter()
  }
}
