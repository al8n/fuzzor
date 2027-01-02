//! Every value, and every smaller one, keeps what its words say.

use std::fmt::Debug;

use fuzzor::quickcheck::{Arbitrary, Gen};
use fuzzor_tests::*;

/// Checks many values and a walk through the smaller ones of each.
fn holds<T: Arbitrary + Debug>(check: impl Fn(&T)) {
  for size in [1, 10, 100] {
    let mut g = Gen::from_size_and_seed(size, 42);
    for _ in 0..300 {
      let mut value = T::arbitrary(&mut g);
      check(&value);
      for step in 0..200 {
        let smaller: Vec<T> = value.shrink().take(40).collect();
        smaller.iter().for_each(&check);
        let n = smaller.len();
        let Some(next) = smaller.into_iter().nth(step % n.max(1)) else {
          break;
        };
        value = next;
      }
    }
  }
}

fn least<T: Arbitrary>(mut value: T) -> T {
  for _ in 0..100_000 {
    match value.shrink().next() {
      Some(next) => value = next,
      None => return value,
    }
  }
  panic!("shrinking does not end")
}

#[test]
fn numbers_stay_in_their_range() {
  holds(|v: &Numbers| {
    assert!((1..=100).contains(&v.closed), "{v:?}");
    assert!(v.open >= 5, "{v:?}");
    assert!((-20..=-10).contains(&v.negative), "{v:?}");
    assert!((0.25..0.75).contains(&v.float), "{v:?}");
    assert!(v.letter.is_ascii_lowercase(), "{v:?}");
    assert!(
      v.inside.as_ref().is_none_or(|n| (10..20).contains(&**n)),
      "{v:?}"
    );
  });
  let least = least(Numbers::arbitrary(&mut Gen::from_size_and_seed(10, 1)));
  assert_eq!(
    (least.closed, least.open, least.negative, least.letter),
    (1, 5, -10, 'a')
  );
  assert_eq!((least.float, least.inside, least.all), (0.25, None, 0));
}

#[test]
fn both_ends_of_a_range_come_up() {
  let mut g = Gen::from_size_and_seed(10, 1);
  let all: Vec<u8> = (0..500)
    .map(|_| Numbers::arbitrary(&mut g).closed)
    .collect();
  assert!(all.contains(&1) && all.contains(&100));
}

#[test]
fn lengths_and_what_is_inside() {
  holds(|v: &Lengths| {
    assert!((2..=6).contains(&v.list.len()), "{v:?}");
    assert!(v.list.iter().all(|n| (1..10).contains(n)), "{v:?}");
    assert!(v.queue.as_ref().is_none_or(|q| q.len() < 3), "{v:?}");
    assert!((1..=8).contains(&v.text.chars().count()), "{v:?}");
    assert!(v.text.chars().all(|c| ('ä'..='ö').contains(&c)), "{v:?}");
    assert!((3..=5).contains(&v.set.len()), "{v:?}");
    assert!(v.set.iter().all(|n| *n < 6), "{v:?}");
    assert!(v.map.len() <= 4 && v.map.keys().all(|k| *k >= 100), "{v:?}");
    assert!(v.map.values().all(|t| t.chars().count() == 2), "{v:?}");
    assert!(v.array.iter().all(|n| (7..9).contains(n)), "{v:?}");
  });
  let least = least(Lengths::arbitrary(&mut Gen::from_size_and_seed(50, 1)));
  assert_eq!((least.list, least.array), (vec![1, 1], [7, 7, 7]));
  assert_eq!((least.queue, least.fixed.0), (None, vec![]));
}

#[test]
fn values_made_from_others() {
  holds(|v: &Made| {
    assert_eq!((v.always, v.called, v.default), (42, 7, 0));
    assert!([2, 4, 6].contains(&v.from.0), "{v:?}");
    assert!(
      [v.try_from, v.map, v.try_map].iter().all(|n| n.0 % 2 == 0),
      "{v:?}"
    );
    assert!(v.pair.0 <= v.pair.1, "{v:?}");
    assert!(v.each.iter().all(|n| n.0 <= 510 && n.0 % 2 == 0), "{v:?}");
  });
  holds(|v: &Span| assert!(v.start <= v.end));
}

#[test]
#[should_panic(expected = "Impossible::never: 5 values one after another were refused")]
fn what_is_always_refused_names_the_field() {
  let _ = Impossible::arbitrary(&mut Gen::new(10));
}

#[test]
fn weights() {
  let mut g = Gen::from_size_and_seed(100, 1);
  let (mut seldom, mut often) = (0, 0);
  for _ in 0..2000 {
    match Weighted::arbitrary(&mut g) {
      Weighted::Seldom(_) => seldom += 1,
      Weighted::Often { n } => {
        assert!((3..=5).contains(&n));
        often += 1;
      }
      other => panic!("{other:?}"),
    }
  }
  assert!(
    (7 * seldom..11 * seldom).contains(&often),
    "{seldom}:{often}"
  );
}

#[test]
fn a_library_s_own_word_beats_the_common_one() {
  holds(|v: &Grouped| {
    assert!((50..60).contains(&v.n), "{v:?}");
    assert_eq!(v.list.len(), 3);
    assert!(v.list.iter().all(|n| *n < 2), "{v:?}");
  });
}

#[test]
fn words_in_a_type_that_holds_itself() {
  fn check(v: &Limited) -> usize {
    assert!((1..=9).contains(&v.weight), "{v:?}");
    assert!(v.inner.len() <= 3 && v.named.len() <= 2, "{v:?}");
    assert!(v.named.keys().all(|k| k.chars().count() == 3), "{v:?}");
    let inner = v.inner.iter().map(|(_, v)| v);
    1 + inner
      .chain(v.named.values().flatten().map(|v| &**v))
      .map(check)
      .sum::<usize>()
  }
  holds(|v: &Limited| {
    check(v);
  });
  let mut g = Gen::from_size_and_seed(1000, 1);
  let most = (0..300).map(|_| check(&Limited::arbitrary(&mut g))).max();
  assert!((20..2000).contains(&most.unwrap()), "{most:?}");
}

#[test]
fn a_length_may_name_a_parameter() {
  holds(|v: &Generic<String, 3>| {
    assert!((1..=2).contains(&v.list.len()) && v.other.0.len() <= 3);
  });
}

#[test]
fn functions_of_one_s_own() {
  let value = Own::arbitrary(&mut Gen::from_size_and_seed(100, 1));
  assert_eq!((&*value.path, value.closure), ("hello", 9));
  let inner = &value.inner[0];
  assert!(inner.closure <= 9);
  let least = least(value);
  assert_eq!((&*least.path, least.closure), ("", 0));
}

fn on_a_small_stack(f: impl FnOnce() + Send + 'static) {
  std::thread::Builder::new()
    .stack_size(512 * 1024)
    .spawn(f)
    .unwrap()
    .join()
    .unwrap();
}

#[test]
fn zero_weight_flat_variant_falls_back_to_terminating_forest() {
  fn no_empty(tree: &WeightedTree) {
    match tree {
      WeightedTree::Empty => panic!("weight-0 variant was chosen"),
      WeightedTree::Forest(children) => children.iter().for_each(no_empty),
      WeightedTree::Pair(a, b) => {
        no_empty(a);
        no_empty(b);
      }
    }
  }
  on_a_small_stack(|| {
    let mut g = Gen::from_size_and_seed(100, 7);
    for _ in 0..1000 {
      let value = WeightedTree::arbitrary(&mut g);
      no_empty(&value);
    }
  });
}

#[test]
fn whole_type_through_shares_the_budget() {
  fn check(tree: &ThroughTree) {
    assert!(tree.0.len() <= 4, "len {} > 4", tree.0.len());
    tree.0.iter().for_each(check);
  }
  on_a_small_stack(|| {
    let mut g = Gen::from_size_and_seed(100, 7);
    for _ in 0..1000 {
      let value = ThroughTree::arbitrary(&mut g);
      check(&value);
    }
  });
}

#[test]
fn array_elements_inside_two_arg_arrayvec() {
  holds(|v: &Blocks| {
    assert!(v.items.0.len() <= 8, "{v:?}");
  });
  let least = least(Blocks::arbitrary(&mut Gen::from_size_and_seed(20, 1)));
  assert!(least.items.0.is_empty());
}

#[test]
fn library_group_bounds_allow_inferred_through_source() {
  let mut g = Gen::from_size_and_seed(10, 1);
  let _ = LibraryBounded::<u8>::arbitrary(&mut g);
}

#[test]
fn generic_binary_heap_infers_from_iterator_bound() {
  holds(|v: &Queue<u8>| {
    assert!(v.items.len() <= 8, "{v:?}");
  });
  let least = least(Queue::<u8>::arbitrary(&mut Gen::from_size_and_seed(20, 1)));
  assert!(least.items.is_empty());
}

#[test]
fn array_elements_inside_thin_vec() {
  holds(|v: &ThinBlocks| {
    assert!(v.items.0.iter().all(|block| block.len() == 4), "{v:?}");
  });
  let least = least(ThinBlocks::arbitrary(&mut Gen::from_size_and_seed(20, 1)));
  assert!(least.items.0.is_empty());
}

#[test]
fn ranged_alias_key_holds_under_recursive_map() {
  fn check(tree: &RangedKeyTree) {
    for (k, v) in &tree.children {
      assert!((1..=9).contains(k), "key {k} out of range 1..=9");
      check(v);
    }
  }
  on_a_small_stack(|| holds(|v: &RangedKeyTree| check(v)));
}

#[test]
fn custom_hasher_and_generic_foreign_set_work() {
  holds(|v: &CustomHashCollections| {
    let _ = (v.map.len(), v.set.len());
  });
  holds(|v: &Seen<u8, GoodMarker>| {
    let _ = v.0.0.len();
  });
}

#[test]
fn len_ceiling_stands_above_lower_bound() {
  let mut g = Gen::from_size_and_seed(100, 0xF010);
  let mut list_lens = std::collections::BTreeSet::new();
  let mut text_lens = std::collections::BTreeSet::new();
  for _ in 0..40 {
    let v = LongRanges::arbitrary(&mut g);
    assert!((128..=256).contains(&v.list.len()), "{}", v.list.len());
    let chars = v.text.chars().count();
    assert!((128..=256).contains(&chars), "{chars}");
    list_lens.insert(v.list.len());
    text_lens.insert(chars);
  }
  assert!(list_lens.len() > 1, "collapsed list lengths: {list_lens:?}");
  assert!(text_lens.len() > 1, "collapsed text lengths: {text_lens:?}");
}

#[test]
fn indirect_exit_beats_foreign_cycle_in_both_variant_orders() {
  on_a_small_stack(|| {
    let mut g = Gen::new(0);
    for _ in 0..32 {
      let a = StmtA::arbitrary(&mut g);
      assert!(matches!(a, StmtA::Expr(_)), "{a:?}");
      let b = StmtB::arbitrary(&mut g);
      assert!(matches!(b, StmtB::Expr(_)), "{b:?}");
    }
  });
}

#[test]
fn fixed_capacity_text_draws_ascii_only() {
  let mut g = Gen::from_size_and_seed(64, 0xF1ED);
  let mut saw_non_empty = false;
  for _ in 0..1000 {
    let v = FixedLabel::arbitrary(&mut g);
    assert!(v.text.0.is_ascii() && v.text.0.len() <= 8, "{v:?}");
    saw_non_empty |= !v.text.0.is_empty();
    for smaller in v.shrink().take(16) {
      assert!(
        smaller.text.0.is_ascii() && smaller.text.0.len() <= 8,
        "{smaller:?}"
      );
    }
  }
  assert!(saw_non_empty);
}
