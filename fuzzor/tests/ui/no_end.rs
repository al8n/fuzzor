use fuzzor::QuickcheckArbitrary;

#[derive(Clone, QuickcheckArbitrary)]
struct Chain {
  next: Box<Chain>,
}

#[derive(Clone, QuickcheckArbitrary)]
enum Both {
  One(Box<Both>),
  Two(Box<Both>, u8),
}

fn main() {}
