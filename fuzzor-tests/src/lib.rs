//! Types whose implementations `build.rs` writes from models, without a macro.

#![allow(missing_docs)]

include!(concat!(env!("OUT_DIR"), "/words.rs"));

pub mod arbitrary_words {
  use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque},
    hash::{BuildHasherDefault, DefaultHasher},
    sync::{Arc, Mutex},
  };

  pub use super::GoodMarker;
  use super::{ArrayVec, Even, IndexSet, ThinVec, heapless};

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

  /// Refuses empty strings.
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub struct NonEmptyName(pub String);

  impl TryFrom<String> for NonEmptyName {
    type Error = ();

    fn try_from(s: String) -> Result<Self, ()> {
      if s.is_empty() { Err(()) } else { Ok(Self(s)) }
    }
  }

  impl NonEmptyName {
    pub fn parse(s: String) -> Option<Self> {
      Self::try_from(s).ok()
    }
  }

  /// A 16-byte identifier that refuses slices shorter than 16 bytes, like `uuid::Uuid`.
  #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
  pub struct Uuid(pub [u8; 16]);

  impl<'a> fuzzor::arbitrary::Arbitrary<'a> for Uuid {
    fn arbitrary(u: &mut fuzzor::arbitrary::Unstructured<'a>) -> fuzzor::arbitrary::Result<Self> {
      let bytes: [u8; 16] = u.bytes(16)?.try_into().unwrap();
      Ok(Self(bytes))
    }

    fn size_hint(_depth: usize) -> (usize, Option<usize>) {
      (16, Some(16))
    }
  }

  include!(concat!(env!("OUT_DIR"), "/arbitrary_words.rs"));
}

pub mod proptest_words {
  use std::{
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque},
    hash::{BuildHasherDefault, DefaultHasher},
  };

  pub use super::GoodMarker;
  use super::{ArrayVec, Even, IndexSet, ThinVec, heapless};

  pub mod other {
    #[derive(Clone, Debug, PartialEq, fuzzor::ProptestArbitrary)]
    pub struct Same {
      pub n: u8,
    }
  }

  pub type Several<T> = Vec<T>;
  pub type Id = u16;
  pub type SharedPtr<T> = Box<T>;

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
  use std::{
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque},
    hash::{BuildHasherDefault, DefaultHasher},
  };

  use fuzzor::rand::{
    Rng,
    distr::{Distribution, StandardUniform},
  };

  pub use super::GoodMarker;
  use super::{ArrayVec, Even, IndexSet, ThinVec, heapless};

  pub mod other {
    #[derive(Clone, Debug, PartialEq, fuzzor::RandDistribution)]
    pub struct Same {
      pub n: u8,
    }
  }

  pub type Several<T> = Vec<T>;
  pub type Id = u16;
  pub type SharedPtr<T> = Box<T>;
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

  pub trait Tag<X> {}

  impl Tag<InlineSelfBound<u8>> for u8 {}

  impl<T> Choice<T> {
    pub const EMPTY_WEIGHT: u32 = 3;
  }

  include!(concat!(env!("OUT_DIR"), "/rand_words.rs"));
}

use std::{
  collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque},
  hash::{BuildHasherDefault, DefaultHasher},
  marker::PhantomData,
};

/// Marker required only by `IntoIterator` on `&IndexSet<T, S>`.
pub trait BorrowMarker {}

/// Fixed-byte-capacity string matching `heapless::String<N>`'s UTF-8 capacity limit.
pub mod heapless {
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub struct String<const N: usize>(pub std::string::String);

  impl<const N: usize> AsRef<str> for String<N> {
    fn as_ref(&self) -> &str {
      &self.0
    }
  }

  impl<const N: usize> FromIterator<char> for String<N> {
    fn from_iter<I: IntoIterator<Item = char>>(iter: I) -> Self {
      let mut out = std::string::String::new();
      for ch in iter {
        assert!(
          out.len() + ch.len_utf8() <= N,
          "heapless::String<{N}> overflow at {} bytes adding {ch:?}",
          out.len()
        );
        out.push(ch);
      }
      Self(out)
    }
  }
}

pub type SharedPtr<T> = Box<T>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoodMarker;

impl BorrowMarker for GoodMarker {}

/// A foreign generic set whose `&Self: IntoIterator` requires an extra bound beyond
/// `FromIterator + Extend`.
pub struct IndexSet<T, S>(pub Vec<T>, pub PhantomData<S>);

impl<T: Clone, S> Clone for IndexSet<T, S> {
  fn clone(&self) -> Self {
    Self(self.0.clone(), PhantomData)
  }
}

impl<T: std::fmt::Debug, S> std::fmt::Debug for IndexSet<T, S> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_tuple("IndexSet").field(&self.0).finish()
  }
}

impl<T: PartialEq, S> PartialEq for IndexSet<T, S> {
  fn eq(&self, other: &Self) -> bool {
    self.0 == other.0
  }
}

impl<T, S> FromIterator<T> for IndexSet<T, S> {
  fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
    Self(values.into_iter().collect(), PhantomData)
  }
}

impl<T, S> Extend<T> for IndexSet<T, S> {
  fn extend<I: IntoIterator<Item = T>>(&mut self, values: I) {
    self.0.extend(values);
  }
}

impl<T, S> IntoIterator for IndexSet<T, S> {
  type Item = T;
  type IntoIter = std::vec::IntoIter<T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.into_iter()
  }
}

impl<'a, T, S: BorrowMarker> IntoIterator for &'a IndexSet<T, S> {
  type Item = &'a T;
  type IntoIter = std::slice::Iter<'a, T>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.iter()
  }
}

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
