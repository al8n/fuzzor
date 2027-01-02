//! Every value keeps what its words say under `arbitrary::Arbitrary`.

use std::fmt::Debug;

use fuzzor::arbitrary::{Arbitrary, Error, Unstructured};
use fuzzor_tests::arbitrary_words::*;

fn bytes(seed: u64, len: usize) -> Vec<u8> {
  let mut x = seed.wrapping_add(1);
  (0..len)
    .map(|_| {
      x ^= x << 13;
      x ^= x >> 7;
      x ^= x << 17;
      (x >> 32) as u8
    })
    .collect()
}

fn holds<T: for<'a> Arbitrary<'a> + Debug>(check: impl Fn(&T)) {
  let mut ok = 0usize;
  for i in 0..400u64 {
    let data = bytes(i, (i as usize * 37) % 512);
    if let Ok(value) = T::arbitrary(&mut Unstructured::new(&data)) {
      check(&value);
      ok += 1;
    }
  }
  assert!(ok > 100, "too few values generated: {ok}");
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
  });
  let empty = Numbers::arbitrary(&mut Unstructured::new(&[])).unwrap();
  assert!((1..=100).contains(&empty.closed));
  assert!(empty.open >= 5);
  assert!((-20..=-10).contains(&empty.negative));
  assert!((0.25..0.75).contains(&empty.float));
  assert!(empty.letter.is_ascii_lowercase());
}

#[test]
fn both_ends_of_a_range_come_up() {
  let all: Vec<u8> = (0u8..=255)
    .map(|b| {
      Numbers::arbitrary(&mut Unstructured::new(&[b]))
        .unwrap()
        .closed
    })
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
    assert!(v.fixed.0.len() <= 4, "{v:?}");
    assert!(v.array.iter().all(|n| (7..9).contains(n)), "{v:?}");
  });
  // Empty input cannot produce 3 distinct elements for `set`.
  assert_eq!(
    Lengths::arbitrary(&mut Unstructured::new(&[])),
    Err(Error::NotEnoughData)
  );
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
fn try_map_and_try_from_refusal_returns_err() {
  let data = bytes(7, 64);
  assert_eq!(
    Impossible::arbitrary(&mut Unstructured::new(&data)),
    Err(Error::IncorrectFormat)
  );
  assert_eq!(
    Impossible::arbitrary(&mut Unstructured::new(&[])),
    Err(Error::IncorrectFormat)
  );
  assert_eq!(
    ImpossibleTryFrom::arbitrary(&mut Unstructured::new(&data)),
    Err(Error::IncorrectFormat)
  );
}

#[test]
fn weights_and_skip() {
  let (mut seldom, mut often) = (0usize, 0usize);
  for i in 0..2000u64 {
    let data = bytes(i, 16);
    match Weighted::arbitrary(&mut Unstructured::new(&data)).unwrap() {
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
fn arbitrary_group_beats_common_words() {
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
    let ff = vec![0xFF; 200_000];
    let big = Limited::arbitrary(&mut Unstructured::new(&ff)).unwrap();
    assert!(check(&big) > 1);
  });
}

#[test]
fn length_may_name_a_const_parameter() {
  holds(|v: &Generic<String, 3>| {
    assert!((1..=2).contains(&v.list.len()) && v.other.0.len() <= 3);
  });
}

#[test]
fn custom_generate_functions_receive_share() {
  let data = bytes(1, 256);
  let value = Own::arbitrary(&mut Unstructured::new(&data)).unwrap();
  assert_eq!(value.path, "hello");
  assert!(value.closure <= 9);
  assert!(!value.inner.is_empty());
  let empty = Own::arbitrary(&mut Unstructured::new(&[])).unwrap();
  assert_eq!(empty.path, "hello");
  assert!(empty.inner.is_empty());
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
    for i in 0..500u64 {
      let data = bytes(i, (i as usize * 17) % 256);
      no_empty(&WeightedTree::arbitrary(&mut Unstructured::new(&data)).unwrap());
    }
    let ff = vec![0xFF; 200_000];
    no_empty(&WeightedTree::arbitrary(&mut Unstructured::new(&ff)).unwrap());
  });
}

#[test]
fn whole_type_through_shares_the_octets() {
  fn check(tree: &ThroughTree) {
    assert!(tree.0.len() <= 4, "len {} > 4", tree.0.len());
    tree.0.iter().for_each(check);
  }
  on_a_small_stack(|| {
    holds(|v: &ThroughTree| check(v));
    let ff = vec![0xFF; 200_000];
    check(&ThroughTree::arbitrary(&mut Unstructured::new(&ff)).unwrap());
  });
}

#[test]
fn collections_and_bounds() {
  holds(|v: &Blocks| assert!(v.items.0.len() <= 8));
  holds(|v: &LibraryBounded<u8>| {
    let _ = v.value;
  });
  holds(|v: &Queue<u8>| assert!(v.items.len() <= 8));
  holds(|v: &ThinBlocks| assert!(v.items.0.iter().all(|b| b.len() == 4)));
}

#[test]
fn mutual_and_indirect_cycles_terminate() {
  on_a_small_stack(|| {
    let ff = vec![0xFF; 200_000];
    for data in [&[][..], &bytes(5, 512)[..], &ff[..]] {
      let _ = A::arbitrary(&mut Unstructured::new(data)).unwrap();
      let _ = Expr::arbitrary(&mut Unstructured::new(data)).unwrap();
      let _ = Call::arbitrary(&mut Unstructured::new(data)).unwrap();
      let _ = IfBlock::arbitrary(&mut Unstructured::new(data)).unwrap();
      let _ = Paged::arbitrary(&mut Unstructured::new(data)).unwrap();
      let _ = Aliased::arbitrary(&mut Unstructured::new(data)).unwrap();
      let _ = Same::arbitrary(&mut Unstructured::new(data)).unwrap();
    }
  });
}

#[test]
#[should_panic(expected = "every `Endless` would hold another `Endless` without end")]
fn mutual_cycle_without_end_panics_cleanly() {
  let handle = std::thread::Builder::new()
    .stack_size(512 * 1024)
    .spawn(|| {
      let _ = Endless::arbitrary(&mut Unstructured::new(&[]));
    })
    .unwrap();
  if let Err(payload) = handle.join() {
    std::panic::resume_unwind(payload);
  }
}

#[test]
fn borrowed_types_with_words_and_recursion() {
  let data: Vec<u8> = (0..512).map(|i| b'a' + (i % 26) as u8).collect();
  let range_start = data.as_ptr() as usize;
  let range_end = range_start + data.len();

  let borrowed = BorrowedWords::arbitrary(&mut Unstructured::new(&data)).unwrap();
  assert!((10..=20).contains(&borrowed.num));
  if !borrowed.text.is_empty() {
    let ptr = borrowed.text.as_ptr() as usize;
    assert!((range_start..range_end).contains(&ptr));
  }
  if !borrowed.bytes.is_empty() {
    let ptr = borrowed.bytes.as_ptr() as usize;
    assert!((range_start..range_end).contains(&ptr));
  }

  let generic = BorrowedGeneric::<u16>::arbitrary(&mut Unstructured::new(&data)).unwrap();
  if !generic.label.is_empty() {
    let ptr = generic.label.as_ptr() as usize;
    assert!((range_start..range_end).contains(&ptr));
  }

  let two = TwoLifetimes::<u8>::arbitrary(&mut Unstructured::new(&data)).unwrap();
  if !two.left.is_empty() {
    let ptr = two.left.as_ptr() as usize;
    assert!((range_start..range_end).contains(&ptr));
  }
  if !two.right.is_empty() {
    let ptr = two.right.as_ptr() as usize;
    assert!((range_start..range_end).contains(&ptr));
  }
}

#[test]
fn item_bounds_and_group_generate_work() {
  #[derive(Default, Debug, PartialEq)]
  struct OnlyDefault;

  let data = bytes(9, 32);
  let bounded = CommonBounded::<OnlyDefault>::arbitrary(&mut Unstructured::new(&data)).unwrap();
  assert_eq!(bounded.value, OnlyDefault);
  assert_eq!(
    WholeGen::arbitrary(&mut Unstructured::new(&data)).unwrap(),
    WholeGen { tag: 77 }
  );
  assert_eq!(
    VariantGroupDemo::arbitrary(&mut Unstructured::new(&data)).unwrap(),
    VariantGroupDemo::Custom(99)
  );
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
fn non_recursive_len_leaves_input_for_following_fields() {
  for size in [64usize, 256] {
    let mut first = 0usize;
    let total = 2000usize;
    for i in 0..total as u64 {
      let data = bytes(i + size as u64 * 1000, size);
      let v = VecBeforeMode::arbitrary(&mut Unstructured::new(&data)).unwrap();
      assert!(!v.items.is_empty());
      if v.mode == Mode::First {
        first += 1;
      }
    }
    assert!(
      (380..=620).contains(&first),
      "size {size}: Mode::First came up {first}/{total} times (expected ~25%)"
    );
  }
}

#[test]
fn try_from_and_try_map_advance_past_bad_text_bytes() {
  let (mut ok_from, mut ok_map) = (0usize, 0usize);
  let total = 500usize;
  for i in 0..total as u64 {
    let data = bytes(i + 5000, 64);
    if let Ok(v) = NamedFrom::arbitrary(&mut Unstructured::new(&data)) {
      assert!(!v.name.0.is_empty());
      ok_from += 1;
    }
    if let Ok(v) = NamedMap::arbitrary(&mut Unstructured::new(&data)) {
      assert!(!v.name.0.is_empty());
      ok_map += 1;
    }
  }
  assert!(
    ok_from >= 490,
    "NamedFrom succeeded on only {ok_from}/{total} 64-byte inputs"
  );
  assert!(
    ok_map >= 490,
    "NamedMap succeeded on only {ok_map}/{total} 64-byte inputs"
  );
}

#[test]
fn text_with_len_draws_ascii_unless_each_overrides() {
  let (mut ascii, mut chars) = (0usize, 0usize);
  for i in 0..500u64 {
    let data = bytes(i + 9000, 128);
    let v = AsciiText::arbitrary(&mut Unstructured::new(&data)).unwrap();
    for ch in v.limited.chars() {
      chars += 1;
      ascii += usize::from(ch.is_ascii());
    }
    assert!(
      v.ranged.chars().all(|c| ('ä'..='ö').contains(&c)),
      "{:?}",
      v.ranged
    );
  }
  assert!(
    ascii * 100 >= chars * 40 && ascii * 100 <= chars * 60,
    "expected ~50% ASCII in limited text, got {ascii}/{chars}"
  );

  let req = b"GET /index1.html HTTP/1.1\r\nHost: example.com\r\n\r\n";
  let v = AsciiText::arbitrary(&mut Unstructured::new(req)).unwrap();
  assert!(!v.limited.is_empty());
  assert!(
    v.limited.is_ascii(),
    "ASCII input gave non-ASCII chars: {:?}",
    v.limited
  );
  assert!(v.ranged.chars().all(|c| ('ä'..='ö').contains(&c)));
}

#[test]
fn recursive_leaves_and_try_through_recover_while_non_recursive_errors_stay() {
  on_a_small_stack(|| {
    // Outside a recursion, short input still returns an error.
    assert_eq!(
      PlainUuid::arbitrary(&mut Unstructured::new(&[])),
      Err(Error::NotEnoughData)
    );
    assert_eq!(
      PlainUuid::arbitrary(&mut Unstructured::new(&[0u8; 15])),
      Err(Error::NotEnoughData)
    );
    assert_eq!(
      NamedFrom::arbitrary(&mut Unstructured::new(&[])),
      Err(Error::IncorrectFormat)
    );
    assert_eq!(
      NamedMap::arbitrary(&mut Unstructured::new(&[])),
      Err(Error::IncorrectFormat)
    );

    // Inside a recursive type, Pair gives a value from every input.
    let (lo, hi) = Pair::size_hint(0);
    for len in 0..=64usize {
      let data = bytes(len as u64 + 100, len);
      let mut u = Unstructured::new(&data);
      let before = u.len();
      let _ = Pair::arbitrary(&mut u).unwrap_or_else(|e| panic!("Pair failed at len {len}: {e:?}"));
      let consumed = before - u.len();
      assert!(consumed >= lo, "Pair consumed {consumed} < lo {lo}");
      if let Some(hi) = hi {
        assert!(consumed <= hi, "Pair consumed {consumed} > hi {hi}");
      }
    }
    for i in 0..500u64 {
      let len = match i % 5 {
        0 => 0,
        1 => 16,
        2 => 128,
        3 => 1024,
        _ => 4096,
      };
      let data = bytes(i + 20_000, len);
      let _ = Pair::arbitrary(&mut Unstructured::new(&data))
        .unwrap_or_else(|e| panic!("Pair failed on input {i} (len {len}): {e:?}"));
      let folder = Folder::arbitrary(&mut Unstructured::new(&data))
        .unwrap_or_else(|e| panic!("Folder failed on input {i} (len {len}): {e:?}"));
      assert!(!folder.name.0.is_empty());
      let mapped = MappedFolder::arbitrary(&mut Unstructured::new(&data))
        .unwrap_or_else(|e| panic!("MappedFolder failed on input {i} (len {len}): {e:?}"));
      assert!(!mapped.name.0.is_empty());
    }
    let ff = vec![0xFF; 200_000];
    let _ = Pair::arbitrary(&mut Unstructured::new(&ff)).unwrap();
    let _ = Folder::arbitrary(&mut Unstructured::new(&ff)).unwrap();
    let _ = MappedFolder::arbitrary(&mut Unstructured::new(&ff)).unwrap();
  });
}

#[test]
fn indirect_exit_beats_foreign_cycle_in_both_variant_orders() {
  on_a_small_stack(|| {
    let a = StmtA::arbitrary(&mut Unstructured::new(&[])).unwrap();
    assert!(
      matches!(a, StmtA::Expr(ref e) if matches!(**e, StmtExprA::Lit(0))),
      "{a:?}"
    );
    let b = StmtB::arbitrary(&mut Unstructured::new(&[])).unwrap();
    assert!(
      matches!(b, StmtB::Expr(ref e) if matches!(**e, StmtExprB::Lit(0))),
      "{b:?}"
    );
  });
}

#[test]
fn fixed_capacity_text_draws_ascii_only() {
  let mut saw_non_empty = false;
  for i in 0..1000u64 {
    let data = bytes(i + 40_000, 64);
    let v = FixedLabel::arbitrary(&mut Unstructured::new(&data)).unwrap();
    assert!(v.text.0.is_ascii() && v.text.0.len() <= 8, "{v:?}");
    saw_non_empty |= !v.text.0.is_empty();
  }
  assert!(saw_non_empty);
}
