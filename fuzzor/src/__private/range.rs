//! Numbers and `char`s between two bounds.

use core::{
  fmt::Debug,
  ops::{Bound, RangeBounds},
};

pub trait Ranged: Copy + PartialOrd + Debug + 'static {
  const LEAST: Self;
  const MOST: Self;

  fn up(self) -> Self;
  fn down(self) -> Self;
  /// A value of `lo..=hi`, each as likely as the next when `bits` are.
  fn at(bits: u128, lo: Self, hi: Self) -> Self;
  /// The value of `lo..=hi` that is nearest to zero.
  fn origin(lo: Self, hi: Self) -> Self;
  /// `self`, moved towards `origin` by 1/2^k of the way.
  fn step(self, origin: Self, k: u32) -> Self;
}

macro_rules! integers {
  ($($t:ident as $u:ident)*) => {
    $(impl Ranged for $t {
      const LEAST: Self = $t::MIN;
      const MOST: Self = $t::MAX;

      fn up(self) -> Self {
        self.saturating_add(1)
      }

      fn down(self) -> Self {
        self.saturating_sub(1)
      }

      fn at(bits: u128, lo: Self, hi: Self) -> Self {
        let span = hi.wrapping_sub(lo) as $u as u128;
        let offset = match span.checked_add(1) {
          Some(values) => bits % values,
          None => bits,
        };
        lo.wrapping_add(offset as $t)
      }

      fn origin(lo: Self, hi: Self) -> Self {
        (0 as $t).clamp(lo, hi)
      }

      fn step(self, origin: Self, k: u32) -> Self {
        let part = self.abs_diff(origin).checked_shr(k).unwrap_or(0) as $t;
        if self > origin { self.wrapping_sub(part) } else { self.wrapping_add(part) }
      }
    })*
  };
}

integers!(
  u8 as u8 u16 as u16 u32 as u32 u64 as u64 u128 as u128 usize as usize
  i8 as u8 i16 as u16 i32 as u32 i64 as u64 i128 as u128 isize as usize
);

macro_rules! floats {
  ($($t:ident)*) => {
    $(impl Ranged for $t {
      const LEAST: Self = $t::MIN;
      const MOST: Self = $t::MAX;

      fn up(self) -> Self {
        -(-self).down()
      }

      // `next_down` of the standard library came after Rust 1.85.
      fn down(self) -> Self {
        if self == 0.0 {
          -$t::from_bits(1)
        } else if self > 0.0 {
          $t::from_bits(self.to_bits() - 1)
        } else if self == $t::NEG_INFINITY {
          self
        } else {
          $t::from_bits(self.to_bits() + 1)
        }
      }

      fn at(bits: u128, lo: Self, hi: Self) -> Self {
        let part = (bits as u64 >> 11) as $t / ((1u64 << 53) - 1) as $t;
        (lo * (1.0 - part) + hi * part).clamp(lo, hi)
      }

      fn origin(lo: Self, hi: Self) -> Self {
        (0.0 as $t).clamp(lo, hi)
      }

      fn step(self, origin: Self, k: u32) -> Self {
        let part = (self / 2.0 - origin / 2.0) / (1u64 << k.min(63)) as $t * 2.0;
        let moved = self - part;
        // A whole number is easier to read than the exact half.
        let whole = moved as i64 as $t;
        if whole != self { whole } else { moved }
      }
    })*
  };
}

floats!(f32 f64);

/// The numbers between that no `char` has.
const GAP: u32 = 0xE000 - 0xD800;

impl Ranged for char {
  const LEAST: Self = '\0';
  const MOST: Self = char::MAX;

  fn up(self) -> Self {
    (self..).nth(1).unwrap_or(self)
  }

  fn down(self) -> Self {
    ('\0'..=self).nth_back(1).unwrap_or(self)
  }

  fn at(bits: u128, lo: Self, hi: Self) -> Self {
    let dense = |c: char| {
      if c < '\u{E000}' {
        c as u32
      } else {
        c as u32 - GAP
      }
    };
    let n = u32::at(bits, dense(lo), dense(hi));
    char::from_u32(if n < 0xD800 { n } else { n + GAP }).unwrap_or(lo)
  }

  fn origin(lo: Self, hi: Self) -> Self {
    'a'.clamp(lo, hi)
  }

  fn step(self, origin: Self, k: u32) -> Self {
    char::from_u32((self as u32).step(origin as u32, k)).unwrap_or(origin)
  }
}

/// The bounds of a range, both inside.
#[track_caller]
pub fn ends<T: Ranged>(range: &impl RangeBounds<T>) -> (T, T) {
  let (lo, above) = match range.start_bound() {
    Bound::Included(lo) => (*lo, true),
    Bound::Excluded(lo) => (lo.up(), lo.up() > *lo),
    Bound::Unbounded => (T::LEAST, true),
  };
  let (hi, below) = match range.end_bound() {
    Bound::Included(hi) => (*hi, true),
    Bound::Excluded(hi) => (hi.down(), hi.down() < *hi),
    Bound::Unbounded => (T::MOST, true),
  };
  assert!(
    above && below && lo <= hi,
    "the range of a generated value is empty"
  );
  (lo, hi)
}

/// Values of `lo..=hi`, each strictly nearer to the origin than `value`. So shrinking comes to an
/// end, also where zero is not in the range.
pub fn nearer<T: Ranged>(value: T, lo: T, hi: T) -> impl Iterator<Item = T> {
  let origin = T::origin(lo, hi);
  let first = (value != origin).then_some(origin);
  let steps = (1..128)
    .map(move |k| value.step(origin, k))
    .filter(move |v| (origin < *v && *v < value) || (value < *v && *v < origin))
    .scan(None, |last, v| {
      let new = *last != Some(v);
      *last = Some(v);
      Some(new.then_some(v))
    })
    .flatten();
  first.into_iter().chain(steps)
}
