use fuzzor::QuickcheckArbitrary;

#[derive(Clone, QuickcheckArbitrary)]
struct Page<T> {
  #[quickcheck(recursive)]
  items: Vec<T>,
}

#[derive(Clone, QuickcheckArbitrary)]
struct Folder {
  entries: Page<Entry>,
}

#[derive(Clone, QuickcheckArbitrary)]
struct Entry {
  folder: Option<Box<Folder>>,
}

fn main() {}
