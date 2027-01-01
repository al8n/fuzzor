//! Finds a cycle of types in which a field was not named, and measures the height of the lowest
//! value that ends.

use core::marker::PhantomData;

/// Written for every type, once for each library.
#[cfg_attr(feature = "quickcheck", doc = "```compile_fail,E0391")]
#[cfg_attr(not(feature = "quickcheck"), doc = "```ignore")]
/// use fuzzor::{
///   QuickcheckArbitrary,
///   quickcheck::{Arbitrary, Gen},
/// };
///
/// #[derive(Clone, QuickcheckArbitrary)]
/// #[quickcheck(bound = "T: Arbitrary")]
/// struct A<T>(T, Vec<B<T>>);
///
/// #[derive(Clone, QuickcheckArbitrary)]
/// #[quickcheck(bound = "T: Arbitrary")]
/// struct B<T>(T, Box<A<T>>);
///
/// let _ = A::<u8>::arbitrary(&mut Gen::new(1));
/// ```
pub trait Cycle<L> {
  /// Whether a field of the type takes a share of the budget.
  const TAKES: bool;
  /// Whether an unmarked field of the type generates a value from a type parameter.
  const USES_PARAM: bool;
  /// Asks the same of every type to which no share is handed. Round a cycle that is endless, and
  /// the compiler says so, with this name.
  const MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE: ();
  /// The height of the lowest value that can be made within `fuel` steps across the cycle.
  fn height(fuel: u32) -> Option<u32>;
}

pub struct Quickcheck;

#[cfg_attr(feature = "arbitrary", doc = "```compile_fail,E0391")]
#[cfg_attr(not(feature = "arbitrary"), doc = "```ignore")]
/// use fuzzor::{
///   ArbitraryArbitrary,
///   arbitrary::{Arbitrary, Unstructured},
/// };
///
/// #[derive(ArbitraryArbitrary)]
/// struct A(Vec<B>);
///
/// #[derive(ArbitraryArbitrary)]
/// struct B(Box<A>);
///
/// let _ = A::arbitrary(&mut Unstructured::new(&[]));
/// ```
pub struct Arbitrary;

#[cfg_attr(
  all(feature = "proptest", any(feature = "std", feature = "alloc")),
  doc = "```compile_fail,E0391"
)]
#[cfg_attr(
  not(all(feature = "proptest", any(feature = "std", feature = "alloc"))),
  doc = "```ignore"
)]
/// use fuzzor::{
///   ProptestArbitrary,
///   proptest::arbitrary::Arbitrary,
/// };
///
/// #[derive(Debug, ProptestArbitrary)]
/// struct A(Vec<B>);
///
/// #[derive(Debug, ProptestArbitrary)]
/// struct B(Box<A>);
///
/// let _ = A::arbitrary();
/// ```
pub struct Proptest;

#[cfg_attr(
  all(feature = "rand_0_10", any(feature = "std", feature = "alloc")),
  doc = "```compile_fail,E0391"
)]
#[cfg_attr(
  not(all(feature = "rand_0_10", any(feature = "std", feature = "alloc"))),
  doc = "```ignore"
)]
/// use fuzzor::{
///   RandDistribution,
///   rand::{RngExt, SeedableRng, rngs::SmallRng},
/// };
///
/// #[derive(RandDistribution)]
/// struct A(Vec<B>);
///
/// #[derive(RandDistribution)]
/// struct B(Box<A>);
///
/// let mut rng = SmallRng::seed_from_u64(0);
/// let _: A = rng.random();
/// ```
pub struct Rand;

/// Asks a type of which nobody knows whether it has a [`Cycle`]: where it has one, the inherent
/// items win over those of [`Foreign`].
pub struct Probe<L, T: ?Sized>(PhantomData<L>, PhantomData<T>);

impl<L, T: Cycle<L> + ?Sized> Probe<L, T> {
  pub const TAKES: bool = T::TAKES;
  pub const USES_PARAM: bool = T::USES_PARAM;
  pub const MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE: () =
    T::MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE;

  pub fn height(fuel: u32) -> Option<u32> {
    T::height(fuel)
  }
}

/// The answers for a type without a [`Cycle`]: it may well take a share, and it ends, but its
/// height is withheld below 4 steps so any known way out through another type wins first.
pub trait Foreign {
  const TAKES: bool = true;
  const USES_PARAM: bool = false;
  const MARK_THE_FIELDS_OF_THIS_CYCLE_RECURSIVE: () = ();

  fn height(fuel: u32) -> Option<u32> {
    (fuel >= 4).then_some(4)
  }
}

impl<L, T: ?Sized> Foreign for Probe<L, T> {}

pub const fn check_share(takes: bool) {
  assert!(
    takes,
    "the type of a `recursive` field hands no share on: in that type, mark the field that leads back here `recursive` too"
  );
}
