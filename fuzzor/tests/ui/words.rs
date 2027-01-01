use fuzzor::QuickcheckArbitrary;

#[derive(Clone, QuickcheckArbitrary)]
struct Unknown {
  #[quickcheck(rekursive)]
  next: Vec<Unknown>,
}

#[derive(Clone, QuickcheckArbitrary)]
struct Twice {
  #[quickcheck(recursive, recursive)]
  next: Vec<Twice>,
}

#[derive(Clone, QuickcheckArbitrary)]
struct Other {
  #[quickcheck(recursive = tree)]
  next: Vec<Other>,
}

fn main() {}
