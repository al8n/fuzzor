//! What the written code calls. Not part of the interface: any release may change it.

pub mod cycle;
pub mod range;

#[cfg(feature = "arbitrary")]
pub mod arbitrary;
#[cfg(all(feature = "proptest", any(feature = "std", feature = "alloc")))]
pub mod proptest;
#[cfg(feature = "quickcheck")]
pub mod quickcheck;
#[cfg(feature = "rand_0_10")]
pub mod rand;

/// What a fallible way from one value to another returns.
pub trait Tried<T> {
  fn tried(self) -> Option<T>;
}

impl<T> Tried<T> for Option<T> {
  fn tried(self) -> Option<T> {
    self
  }
}

impl<T, E> Tried<T> for Result<T, E> {
  fn tried(self) -> Option<T> {
    self.ok()
  }
}
