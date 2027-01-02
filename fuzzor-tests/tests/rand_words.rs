//! Every value keeps what its words say under `rand` 0.10.

use std::fmt::Debug;

use fuzzor::{
  Budget,
  rand::{
    RngExt, SeedableRng,
    distr::{Distribution, StandardUniform},
    rngs::SmallRng,
  },
};
use fuzzor_tests::rand_words::*;

fn holds<T: Debug>(check: impl Fn(&T))
where
  StandardUniform: Distribution<T>,
  Budget: Distribution<T>,
{
  let mut rng = SmallRng::seed_from_u64(0x2027_0102);
  for _ in 0..200 {
    let v: T = rng.random();
    check(&v);
  }
  for budget in [0u32, 1, 16, 64] {
    for _ in 0..50 {
      let v: T = rng.sample(Budget::new(budget));
      check(&v);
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
    assert!((-50..=50).contains(&v.signed_size), "{v:?}");
    assert!((10..=20).contains(&v.unsigned_size), "{v:?}");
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
#[should_panic(expected = "Impossible::never: 5 values one after another were refused")]
fn try_map_refusal_panics_with_field_and_attempts() {
  let mut rng = SmallRng::seed_from_u64(1);
  let _: Impossible = rng.random();
}

#[test]
#[should_panic(expected = "ImpossibleTryFrom::never: 4 values one after another were refused")]
fn try_from_refusal_panics_with_field_and_attempts() {
  let mut rng = SmallRng::seed_from_u64(2);
  let _: ImpossibleTryFrom = rng.random();
}

#[test]
#[should_panic(expected = "ImpossibleSet::set: found no 5 values that differ")]
fn impossible_set_panics_with_field_and_count() {
  let mut rng = SmallRng::seed_from_u64(3);
  let _: ImpossibleSet = rng.random();
}

#[test]
fn weights_and_skip_hold() {
  let mut rng = SmallRng::seed_from_u64(42);
  let (mut seldom, mut often) = (0usize, 0usize);
  for _ in 0..4000 {
    match rng.random::<Weighted>() {
      Weighted::Seldom(_) => seldom += 1,
      Weighted::Often { n } => {
        assert!((3..=5).contains(&n));
        often += 1;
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
fn rand_group_beats_common_words() {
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
fn length_may_name_a_const_parameter_and_non_rec_len_holds_at_zero_budget() {
  fn check(v: &Generic<String, 3>) {
    assert!((1..=2).contains(&v.list.len()), "{v:?}");
    assert!(v.other.0.len() <= 3, "{v:?}");
    if let Some(next) = &v.next {
      check(next);
    }
  }
  holds(|v: &Generic<String, 3>| check(v));

  fn check_non_rec(v: &NonRecLenInRec) {
    assert!((1..=2).contains(&v.list.len()), "{v:?}");
    assert!((1..=2).contains(&v.set.len()), "{v:?}");
    assert!((1..=2).contains(&v.map.len()), "{v:?}");
    if let Some(next) = &v.next {
      check_non_rec(next);
    }
  }
  holds(|v: &NonRecLenInRec| check_non_rec(v));
}

#[test]
fn custom_generate_functions_receive_rng_and_budget() {
  let mut rng = SmallRng::seed_from_u64(99);
  let big: Own = rng.sample(Budget::new(64));
  assert_eq!(big.path, "hello");
  assert!(big.closure <= 9);
  assert!(!big.inner.is_empty());

  let small: Own = rng.sample(Budget::new(0));
  assert_eq!(small.path, "hello");
  assert!(small.closure <= 9);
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
fn foreign_standard_uniform_and_type_aliases_work() {
  let mut rng = SmallRng::seed_from_u64(777);
  let (mut saw_some, mut saw_many, mut saw_non_empty_text) = (false, false, false);
  for _ in 0..200 {
    let v: UsesForeign = rng.random();
    assert_eq!(v.direct.0 & 1, 1);
    assert!(v.many.iter().all(|f| f.0 & 1 == 1));
    if let Some(f) = v.maybe {
      assert_eq!(f.0 & 1, 1);
      saw_some = true;
    }
    saw_many |= !v.many.is_empty();
    saw_non_empty_text |= !v.alias_text.is_empty();
    let _ = v.alias_index;
  }
  assert!(saw_some && saw_many && saw_non_empty_text);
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
    let mut rng = SmallRng::seed_from_u64(12345);
    for budget in [0u32, 1, 64] {
      let b = Budget::new(budget);
      for _ in 0..40 {
        let _: A = rng.sample(b);
        let _: Expr = rng.sample(b);
        let _: Call = rng.sample(b);
        let _: IfBlock = rng.sample(b);
        let _: Paged = rng.sample(b);
        let _: Aliased = rng.sample(b);
        let _: Same = rng.sample(b);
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
      let mut rng = SmallRng::seed_from_u64(0);
      let _: Endless = rng.sample(Budget::new(1));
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
fn non_recursive_collection_elements_keep_budget_floor() {
  let mut rng = SmallRng::seed_from_u64(0xE004);
  for _ in 0..40 {
    let v: ManyVecKeys = rng.random();
    assert_eq!(v.map.len(), 64);
  }
}

#[test]
fn len_ceiling_stands_above_lower_bound() {
  let mut rng = SmallRng::seed_from_u64(0xF010);
  let mut list_lens = std::collections::BTreeSet::new();
  let mut text_lens = std::collections::BTreeSet::new();
  for _ in 0..40 {
    let v: LongRanges = rng.random();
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
fn generic_self_path_and_inline_self_bound_compile_and_generate() {
  let mut rng = SmallRng::seed_from_u64(0xCAFE);
  let (mut empty, mut value) = (0usize, 0usize);
  for _ in 0..400 {
    match rng.random::<Choice<u8>>() {
      Choice::Empty => empty += 1,
      Choice::Value(_) => value += 1,
    }
  }
  // 3:1 weight ratio.
  assert!(empty > value * 2, "{empty}:{value}");
  let _: InlineSelfBound<u8> = rng.random();
}

#[test]
fn text_draws_ascii_half_the_time_with_and_without_len() {
  let mut rng = SmallRng::seed_from_u64(0xA5C1_1001);
  let (mut plain_a, mut plain_n) = (0usize, 0usize);
  let (mut lim_a, mut lim_n) = (0usize, 0usize);
  let (mut box_a, mut box_n) = (0usize, 0usize);
  for _ in 0..500 {
    let v: AsciiText = rng.random();
    for ch in v.plain.chars() {
      plain_n += 1;
      plain_a += usize::from(ch.is_ascii());
    }
    for ch in v.limited.chars() {
      lim_n += 1;
      lim_a += usize::from(ch.is_ascii());
    }
    for ch in v.boxed.chars() {
      box_n += 1;
      box_a += usize::from(ch.is_ascii());
    }
    assert!(
      v.ranged.chars().all(|c| ('ä'..='ö').contains(&c)),
      "{:?}",
      v.ranged
    );
  }
  for (label, ascii, total) in [
    ("plain", plain_a, plain_n),
    ("limited", lim_a, lim_n),
    ("boxed", box_a, box_n),
  ] {
    assert!(total > 1000, "{label}: too few chars ({total})");
    assert!(
      ascii * 100 >= total * 40 && ascii * 100 <= total * 60,
      "{label}: expected ~50% ASCII, got {ascii}/{total}"
    );
  }
}

#[test]
fn indirect_exit_beats_foreign_cycle_in_both_variant_orders() {
  on_a_small_stack(|| {
    let mut rng = SmallRng::seed_from_u64(0x57A7);
    for _ in 0..32 {
      let a: StmtA = rng.sample(Budget::new(0));
      assert!(matches!(a, StmtA::Expr(_)), "{a:?}");
      let b: StmtB = rng.sample(Budget::new(0));
      assert!(matches!(b, StmtB::Expr(_)), "{b:?}");
    }
  });
}

#[test]
fn fixed_capacity_text_draws_ascii_only() {
  let mut rng = SmallRng::seed_from_u64(0xF1ED);
  let mut saw_non_empty = false;
  for _ in 0..1000 {
    let v: FixedLabel = rng.random();
    assert!(v.text.0.is_ascii() && v.text.0.len() <= 8, "{v:?}");
    saw_non_empty |= !v.text.0.is_empty();
  }
  assert!(saw_non_empty);
}

#[test]
fn generic_self_constructors_compile_and_generate() {
  let mut rng = SmallRng::seed_from_u64(0x5E1F);
  let id: GenericId<u16> = rng.random();
  let named: NamedGenericId<u16> = rng.random();
  let typed: TypedGenericId<u16> = rng.random();
  let _ = (id.0, named.value, typed.0);
}
