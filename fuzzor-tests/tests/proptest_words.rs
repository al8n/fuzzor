//! Every value, and every shrunk one, keeps what its words say under `proptest`.

use std::fmt::Debug;

use fuzzor::{
  Budget,
  proptest::{
    arbitrary::{Arbitrary, any, any_with},
    strategy::{Strategy, ValueTree},
    test_runner::{Config, TestRunner},
  },
};
use fuzzor_tests::proptest_words::*;

fn holds<T: Arbitrary + Debug>(check: impl Fn(&T)) {
  let mut runner = TestRunner::deterministic();
  let strategy = any::<T>();
  for i in 0..200 {
    let mut tree = strategy.new_tree(&mut runner).unwrap();
    check(&tree.current());
    if i < 40 {
      for _ in 0..40 {
        if !tree.simplify() {
          break;
        }
        check(&tree.current());
      }
    }
  }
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
fn parameters_match_recursion() {
  let _: () = <Numbers as Arbitrary>::Parameters::default();
  let _: () = <Lengths as Arbitrary>::Parameters::default();
  let _: () = <Made as Arbitrary>::Parameters::default();
  let _: () = <Span as Arbitrary>::Parameters::default();
  let _: () = <Weighted as Arbitrary>::Parameters::default();
  let _: () = <Grouped as Arbitrary>::Parameters::default();
  let _: Budget = <Limited as Arbitrary>::Parameters::default();
  let _: Budget = <ThroughTree as Arbitrary>::Parameters::default();
  let _: Budget = <A as Arbitrary>::Parameters::default();
  let _: Budget = <Expr as Arbitrary>::Parameters::default();
  let _: Budget = <Page<u8> as Arbitrary>::Parameters::default();
  let _: Budget = <Paged as Arbitrary>::Parameters::default();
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
    assert!(v.fixed.0.len() <= 4, "{v:?}");
    assert!(v.array.iter().all(|n| (7..9).contains(n)), "{v:?}");
  });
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
fn try_map_try_from_and_impossible_set_reject() {
  let config = Config {
    max_local_rejects: 32,
    ..Config::default()
  };
  let mut runner = TestRunner::new_with_rng(config.clone(), TestRunner::deterministic().new_rng());
  assert!(any::<Impossible>().new_tree(&mut runner).is_err());

  let mut runner = TestRunner::new_with_rng(config.clone(), TestRunner::deterministic().new_rng());
  assert!(any::<ImpossibleTryFrom>().new_tree(&mut runner).is_err());

  let mut runner = TestRunner::new_with_rng(config, TestRunner::deterministic().new_rng());
  assert!(any::<ImpossibleSet>().new_tree(&mut runner).is_err());
}

#[test]
fn weights_skip_and_flip_shrinking() {
  let mut runner = TestRunner::deterministic();
  let strategy = any::<Weighted>();
  let (mut seldom, mut often) = (0usize, 0usize);
  for i in 0..2000 {
    let mut tree = strategy.new_tree(&mut runner).unwrap();
    match tree.current() {
      Weighted::Seldom(_) => seldom += 1,
      Weighted::Often { n } => {
        assert!((3..=5).contains(&n));
        often += 1;
        if i < 50 {
          // Flip offers Seldom first and never offers weight-0 Never or Skipped.
          assert!(tree.simplify());
          assert!(matches!(tree.current(), Weighted::Seldom(_)));
        }
      }
      other => panic!("unexpected variant: {other:?}"),
    }
  }
  assert!(
    (7 * seldom..11 * seldom).contains(&often),
    "{seldom}:{often}"
  );
}

#[test]
fn proptest_group_beats_common_words() {
  holds(|v: &Grouped| {
    assert!((50..60).contains(&v.n), "{v:?}");
    assert_eq!(v.list.len(), 3);
    assert!(v.list.iter().all(|n| *n < 2), "{v:?}");
  });
}

#[test]
fn words_in_a_recursive_type() {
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
  on_a_small_stack(|| {
    holds(|v: &Limited| {
      check(v);
    });
  });
}

#[test]
fn length_may_name_a_const_parameter() {
  fn check(v: &Generic<String, 3>) {
    assert!((1..=2).contains(&v.list.len()), "{v:?}");
    assert!(v.other.0.len() <= 3, "{v:?}");
    if let Some(next) = &v.next {
      check(next);
    }
  }
  holds(|v: &Generic<String, 3>| check(v));
  let mut runner = TestRunner::deterministic();
  for budget in [0, 1, 64] {
    let strat = any_with::<Generic<String, 3>>(Budget::new(budget));
    for _ in 0..50 {
      check(&strat.new_tree(&mut runner).unwrap().current());
    }
  }

  fn check_non_rec(v: &NonRecLenInRec) {
    assert!((1..=2).contains(&v.list.len()), "{v:?}");
    assert!((1..=2).contains(&v.set.len()), "{v:?}");
    assert!((1..=2).contains(&v.map.len()), "{v:?}");
    if let Some(next) = &v.next {
      check_non_rec(next);
    }
  }
  for budget in [0, 1, 64] {
    let strat = any_with::<NonRecLenInRec>(Budget::new(budget));
    for _ in 0..50 {
      check_non_rec(&strat.new_tree(&mut runner).unwrap().current());
    }
  }
}

#[test]
fn custom_strategy_functions_receive_budget() {
  let mut runner = TestRunner::deterministic();
  let big = any_with::<Own>(Budget::new(64))
    .new_tree(&mut runner)
    .unwrap()
    .current();
  assert_eq!(big.path, "hello");
  assert!(big.expr_field <= 9);
  assert!(!big.inner.is_empty());

  let small = any_with::<Own>(Budget::new(0))
    .new_tree(&mut runner)
    .unwrap()
    .current();
  assert_eq!(small.path, "hello");
  assert!(small.inner.is_empty());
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
    holds(|v: &WeightedTree| no_empty(v));
  });
}

#[test]
fn whole_type_through_shares_the_budget() {
  fn check(tree: &ThroughTree) {
    assert!(tree.0.len() <= 4, "len {} > 4", tree.0.len());
    tree.0.iter().for_each(check);
  }
  on_a_small_stack(|| {
    holds(|v: &ThroughTree| check(v));
  });
}

#[test]
fn collections_bounds_and_group_generate() {
  holds(|v: &Blocks| assert!(v.items.0.len() <= 8));
  holds(|v: &LibraryBounded<u8>| {
    let _ = v.value;
  });
  holds(|v: &Queue<u8>| assert!(v.items.len() <= 8));
  holds(|v: &ThinBlocks| assert!(v.items.0.iter().all(|b| b.len() == 4)));

  #[derive(Default, Debug, PartialEq)]
  struct OnlyDefault;
  holds(|v: &CommonBounded<OnlyDefault>| assert_eq!(v.value, OnlyDefault));
  holds(|v: &WholeGen| assert_eq!(v.tag, 77));
  holds(|v: &VariantGroupDemo| assert_eq!(*v, VariantGroupDemo::Custom(99)));
}

#[test]
fn mutual_and_indirect_cycles_terminate() {
  on_a_small_stack(|| {
    let mut runner = TestRunner::deterministic();
    for budget in [0, 1, 64] {
      let b = Budget::new(budget);
      for _ in 0..30 {
        let _ = any_with::<A>(b).new_tree(&mut runner).unwrap().current();
        let _ = any_with::<Expr>(b).new_tree(&mut runner).unwrap().current();
        let _ = any_with::<Call>(b).new_tree(&mut runner).unwrap().current();
        let _ = any_with::<IfBlock>(b)
          .new_tree(&mut runner)
          .unwrap()
          .current();
        let _ = any_with::<Paged>(b)
          .new_tree(&mut runner)
          .unwrap()
          .current();
        let _ = any_with::<Aliased>(b)
          .new_tree(&mut runner)
          .unwrap()
          .current();
        let _ = any::<Same>().new_tree(&mut runner).unwrap().current();
      }
    }
  });
}

#[test]
#[should_panic(expected = "every `Endless` would hold another `Endless` without end")]
fn mutual_cycle_without_end_panics_cleanly() {
  let handle = std::thread::Builder::new()
    .stack_size(512 * 1024)
    .spawn(|| {
      let mut runner = TestRunner::deterministic();
      let _ = any_with::<Endless>(Budget::new(1)).new_tree(&mut runner);
    })
    .unwrap();
  if let Err(payload) = handle.join() {
    std::panic::resume_unwind(payload);
  }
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
  let mut runner = TestRunner::deterministic();
  let strat = any::<LongRanges>();
  let mut list_lens = std::collections::BTreeSet::new();
  let mut text_lens = std::collections::BTreeSet::new();
  for _ in 0..40 {
    let v = strat.new_tree(&mut runner).unwrap().current();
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
fn explicit_map_and_try_map_source_types_are_preserved() {
  holds(|v: &TypedSource| {
    assert_eq!(
      v.byte_size, 1,
      "expected u8 source, got size {}",
      v.byte_size
    );
    assert!(v.non_empty_len >= 1, "{v:?}");
    let _ = v.text_len;
  });
}

#[test]
fn recursive_explicit_len_draws_count_before_dividing_budget() {
  fn depth(tree: &OpenLenTree) -> usize {
    1 + tree.0.iter().map(depth).max().unwrap_or(0)
  }
  let mut runner = TestRunner::deterministic();
  let strat = any_with::<OpenLenTree>(Budget::default());
  let mut deepest = 0usize;
  let mut shrunk_deep = false;
  for _ in 0..100 {
    let mut tree = strat.new_tree(&mut runner).unwrap();
    let d = depth(&tree.current());
    deepest = deepest.max(d);
    if d >= 4 && !shrunk_deep {
      while tree.simplify() {}
      assert!(tree.current().0.is_empty());
      shrunk_deep = true;
    }
  }
  assert!(deepest >= 4, "expected depth >= 4, got {deepest}");
  assert!(shrunk_deep);
}

#[test]
fn singleton_float_range_and_large_weights_hold() {
  holds(|v: &SingletonFloat| {
    assert_eq!(v.f64_val, 1.0);
    assert_eq!(v.f32_val, -2.5);
  });

  let mut runner = TestRunner::deterministic();
  let strat = any::<HugeWeights>();
  let (mut first, mut second) = (0usize, 0usize);
  for _ in 0..400 {
    match strat.new_tree(&mut runner).unwrap().current() {
      HugeWeights::First => first += 1,
      HugeWeights::Second => second += 1,
    }
  }
  assert!(first > 120 && second > 120, "{first}:{second}");
}

#[test]
fn indirect_exit_beats_foreign_cycle_in_both_variant_orders() {
  on_a_small_stack(|| {
    let mut runner = TestRunner::deterministic();
    let sa = any_with::<StmtA>(Budget::new(0));
    let sb = any_with::<StmtB>(Budget::new(0));
    for _ in 0..32 {
      let a = sa.new_tree(&mut runner).unwrap().current();
      assert!(matches!(a, StmtA::Expr(_)), "{a:?}");
      let b = sb.new_tree(&mut runner).unwrap().current();
      assert!(matches!(b, StmtB::Expr(_)), "{b:?}");
    }
  });
}

#[test]
fn fixed_capacity_text_draws_ascii_only() {
  let mut runner = TestRunner::deterministic();
  let strat = any::<FixedLabel>();
  let mut saw_non_empty = false;
  for _ in 0..1000 {
    let v = strat.new_tree(&mut runner).unwrap().current();
    assert!(v.text.0.is_ascii() && v.text.0.len() <= 8, "{v:?}");
    saw_non_empty |= !v.text.0.is_empty();
  }
  assert!(saw_non_empty);
}
