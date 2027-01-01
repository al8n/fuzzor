use fuzzor::QuickcheckArbitrary;

#[derive(Clone, QuickcheckArbitrary)]
struct Folder {
  entries: Vec<Entry>,
}

#[derive(Clone, QuickcheckArbitrary)]
struct Entry {
  folder: Option<Box<Folder>>,
}

fn main() {}
