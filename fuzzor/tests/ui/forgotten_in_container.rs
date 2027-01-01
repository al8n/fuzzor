use fuzzor::QuickcheckArbitrary;

#[derive(Clone, QuickcheckArbitrary)]
struct Page<T> {
  items: Vec<T>,
}

#[derive(Clone, QuickcheckArbitrary)]
struct Folder {
  entries: Page<Folder>,
}

fn main() {}
