/// About how many values a type that holds itself may be made of.
///
/// The fields that lead back to the type share it, and a list divides its share among its
/// elements, so a value ends however it is nested. A value that has to be there is made even when
/// nothing is left: the budget is a measure, not a limit.
///
/// ```
/// use fuzzor::Budget;
///
/// assert_eq!(Budget::new(200).get(), 200);
/// assert_eq!(Budget::default().get(), 64);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Budget(u32);

impl Budget {
  /// A budget of `nodes` values.
  pub const fn new(nodes: u32) -> Self {
    Self(nodes)
  }

  /// The number of values.
  pub const fn get(self) -> u32 {
    self.0
  }

  /// The part of one of `parts` that stand side by side.
  #[doc(hidden)]
  pub const fn divided(self, parts: u32) -> Self {
    Self(self.0 / if parts == 0 { 1 } else { parts })
  }

  /// The shares of `N` places, none of which depends on where the place stands: the budget is cut
  /// at random points. `below(n)` is a random number under `n`.
  pub(crate) fn shares<const N: usize>(self, mut below: impl FnMut(u32) -> u32) -> [Self; N] {
    let left = self.0.saturating_sub(1);
    // One place alone would otherwise hand on nearly everything, level after level.
    let most = self.0 - self.0.div_ceil(4);
    let mut cuts = [left; N];
    if let Some((_, cuts)) = cuts.split_last_mut() {
      if left > 0 {
        for cut in cuts {
          *cut = below(left.saturating_add(1));
        }
      }
    }
    cuts.sort_unstable();
    let mut last = 0;
    cuts.map(|cut| {
      let share = cut - last;
      last = cut;
      Self(share.min(most))
    })
  }
}

impl Default for Budget {
  /// A budget of 64 values.
  fn default() -> Self {
    Self(64)
  }
}
