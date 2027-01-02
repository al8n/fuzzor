//! The description of a type that every emitter reads.
//!
//! It is plain data. A macro fills it from attributes, a build script by hand:
//!
//! ```
//! use fuzzor_codegen::model::{Arg, Body, Field, Fields, Item, Paths};
//! use syn::parse_quote;
//!
//! let mut port = Field::named(parse_quote!(port), parse_quote!(u16));
//! port.rules.range = Some(Arg::Expr(parse_quote!(1024..)));
//!
//! let item = Item::new(
//!   parse_quote!(Server),
//!   Default::default(),
//!   Body::Struct(Fields::Named(vec![port])),
//!   Paths::default(),
//! );
//! let code = fuzzor_codegen::quickcheck::expand(&item)?;
//! assert!(code.to_string().contains("for Server"));
//! # Ok::<(), syn::Error>(())
//! ```
//!
//! What holds for every library stands beside what one library alone is told: see [`Group`].

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::{Expr, ExprPath, Generics, Ident, Member, Path, Type, WherePredicate, parse_quote};

use crate::layers::{Layer, Scope};

/// A library that an implementation can be written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Library {
  /// `quickcheck` 1
  Quickcheck,
  /// `arbitrary` 1
  Arbitrary,
  /// `proptest` 1
  Proptest,
  /// `rand` 0.10
  Rand,
}

/// One value for each library.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Libraries<T> {
  /// For `quickcheck`.
  pub quickcheck: T,
  /// For `arbitrary`.
  pub arbitrary: T,
  /// For `proptest`.
  pub proptest: T,
  /// For `rand`.
  pub rand: T,
}

impl<T> Libraries<T> {
  /// The value for `library`.
  pub const fn get(&self, library: Library) -> &T {
    match library {
      Library::Quickcheck => &self.quickcheck,
      Library::Arbitrary => &self.arbitrary,
      Library::Proptest => &self.proptest,
      Library::Rand => &self.rand,
    }
  }
}

/// The paths that the written code names.
#[derive(Clone, Debug, PartialEq)]
pub struct Paths {
  /// The module with the runtime part.
  pub runtime: Path,
  /// The libraries. Each has to be the very crate that the runtime part links.
  pub libraries: Libraries<Path>,
}

impl Paths {
  /// The paths below a crate that is `fuzzor`, or hands it on.
  pub fn under(fuzzor: &Path) -> Self {
    Self {
      runtime: parse_quote!(#fuzzor::__private),
      libraries: Libraries {
        quickcheck: parse_quote!(#fuzzor::quickcheck),
        arbitrary: parse_quote!(#fuzzor::arbitrary),
        proptest: parse_quote!(#fuzzor::proptest),
        rand: parse_quote!(#fuzzor::rand),
      },
    }
  }
}

impl Default for Paths {
  /// The paths below `::fuzzor`.
  fn default() -> Self {
    Self::under(&parse_quote!(::fuzzor))
  }
}

/// What a word is given: a path in quotes, or an expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
  /// `word = "a::f"`
  Path(ExprPath),
  /// `word = expression`
  Expr(Expr),
}

impl Arg {
  /// For a word that wants a value: a path is called without arguments.
  pub fn value(&self) -> TokenStream {
    match self {
      Self::Path(path) => quote!(#path()),
      Self::Expr(expr) => expr.to_token_stream(),
    }
  }

  /// For a word that wants a function: a path is the function.
  pub fn function(&self) -> TokenStream {
    match self {
      Self::Path(path) => path.to_token_stream(),
      Self::Expr(expr) => expr.to_token_stream(),
    }
  }
}

/// A type to write implementations for.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
  /// Its name.
  pub name: Ident,
  /// Its parameters, with their bounds.
  pub generics: Generics,
  /// What it is made of.
  pub body: Body,
  /// The paths that the written code names.
  pub paths: Paths,
  /// Predicates in place of the inferred ones, for every library. Empty: inferred.
  pub bounds: Vec<WherePredicate>,
  /// How a value of the type is made, if not from its fields.
  pub make: Make,
  /// What one library alone is told.
  pub groups: Libraries<ItemGroup>,
}

impl Item {
  /// A type about which nothing else is said.
  pub fn new(name: Ident, generics: Generics, body: Body, paths: Paths) -> Self {
    Self {
      name,
      generics,
      body,
      paths,
      bounds: Vec::new(),
      make: Make::Typed,
      groups: Libraries::default(),
    }
  }
}

/// What one library alone is told about a type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemGroup {
  /// Predicates in place of all others, for this library. Empty: those of the item.
  pub bounds: Vec<WherePredicate>,
  /// How a value is made, in place of what the item says.
  pub make: Make,
  /// A function of the user's that makes a value.
  pub generate: Option<Arg>,
  /// A function of the user's that shrinks a value.
  pub shrink: Option<Arg>,
  /// The path of `Box` in the signature of `shrink`.
  pub boxed: Option<Path>,
}

/// The inside of a type.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
  /// A struct.
  Struct(Fields),
  /// An enum.
  Enum(Vec<Variant>),
}

/// A variant of an enum.
#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
  /// Its name.
  pub name: Ident,
  /// Its fields.
  pub fields: Fields,
  /// Never made.
  pub skip: bool,
  /// How often it is made, beside the others: an expression of type `u32`. `None` is 1.
  pub weight: Option<Arg>,
  /// What one library alone is told.
  pub groups: Libraries<VariantGroup>,
}

impl Variant {
  /// A variant about which nothing else is said.
  pub fn new(name: Ident, fields: Fields) -> Self {
    Self {
      name,
      fields,
      skip: false,
      weight: None,
      groups: Libraries::default(),
    }
  }
}

/// What one library alone is told about a variant.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariantGroup {
  /// In place of the variant's weight.
  pub weight: Option<Arg>,
  /// A function of the user's that makes a value of the type.
  pub generate: Option<Arg>,
  /// A function of the user's that shrinks a value of the type.
  pub shrink: Option<Arg>,
}

/// The fields of a struct or a variant.
#[derive(Clone, Debug, PartialEq)]
pub enum Fields {
  /// `{ a: A }`
  Named(Vec<Field>),
  /// `(A)`
  Unnamed(Vec<Field>),
  /// None.
  Unit,
}

impl Fields {
  /// The fields, in the order in which they stand.
  pub fn as_slice(&self) -> &[Field] {
    match self {
      Self::Named(fields) | Self::Unnamed(fields) => fields,
      Self::Unit => &[],
    }
  }

  /// Each field with its name, or with its number.
  pub fn members(&self) -> impl Iterator<Item = (Member, &Field)> {
    self.as_slice().iter().enumerate().map(|(i, field)| {
      let member = field
        .name
        .clone()
        .map_or_else(|| Member::from(i), Member::Named);
      (member, field)
    })
  }
}

/// A field.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
  /// Its name, if it has one.
  pub name: Option<Ident>,
  /// Its type, down to the leaves.
  pub layer: Layer,
  /// The field was named as part of a cycle. A function of the user's is then handed the field's
  /// share; without one the leaves of `layer` say what goes round.
  pub recursive: bool,
  /// What the words say about the value.
  pub rules: Rules,
  /// What one library alone is told.
  pub groups: Libraries<Group>,
}

impl Field {
  /// A field without a name about which nothing else is said.
  pub fn new(layer: Layer) -> Self {
    Self {
      name: None,
      layer,
      recursive: false,
      rules: Rules::default(),
      groups: Libraries::default(),
    }
  }

  /// A field with a name, whose type is read without knowing the type around it. So nothing in
  /// it is recursive, and nothing a parameter; [`Layer::read`] sees both.
  pub fn named(name: Ident, ty: Type) -> Self {
    Self {
      name: Some(name),
      ..Self::new(Layer::read(&ty, &Scope::default()))
    }
  }
}

/// What one library alone is told about a field.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
  /// Laid over the field's own rules: a word that stands here beats the same word there.
  pub rules: Rules,
  /// A function of the user's that makes the value. No rule holds then.
  pub generate: Option<Arg>,
  /// A function of the user's that shrinks the value.
  pub shrink: Option<Arg>,
}

/// What is said about a value.
///
/// `Option`, `Box` and their like are looked through: a `range` on an `Option<u8>` speaks of the
/// number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
  /// Where the value comes from.
  pub make: Make,
  /// The bounds of a number or a `char`: any range over its type.
  pub range: Option<Arg>,
  /// The length of a list, a set, a map or a text in `char`s: any range over `usize`.
  pub len: Option<Arg>,
  /// The rules of what is inside a list, a set, an array or a text.
  pub each: Option<Box<Rules>>,
  /// The rules of a map's keys.
  pub key: Option<Box<Rules>>,
  /// The rules of a map's values.
  pub value: Option<Box<Rules>>,
}

impl Rules {
  /// Whether nothing is said.
  pub fn is_empty(&self) -> bool {
    *self == Self::default()
  }

  /// These rules with `over` laid on top, word by word.
  pub fn overlaid(&self, over: &Self) -> Self {
    fn inner(below: &Option<Box<Rules>>, over: &Option<Box<Rules>>) -> Option<Box<Rules>> {
      match (below, over) {
        (Some(below), Some(over)) => Some(Box::new(below.overlaid(over))),
        (below, over) => over.clone().or_else(|| below.clone()),
      }
    }
    Self {
      make: over.make.clone().or(&self.make),
      range: over.range.clone().or_else(|| self.range.clone()),
      len: over.len.clone().or_else(|| self.len.clone()),
      each: inner(&self.each, &over.each),
      key: inner(&self.key, &over.key),
      value: inner(&self.value, &over.value),
    }
  }
}

/// Where a value comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Make {
  /// From its type.
  #[default]
  Typed,
  /// From `Default`.
  Default,
  /// Always this value, made anew each time.
  Always(Arg),
  /// From another value.
  Through(Box<Through>),
}

impl Make {
  pub(crate) fn or(self, below: &Self) -> Self {
    match self {
      Self::Typed => below.clone(),
      make => make,
    }
  }
}

/// A value that is made from another.
#[derive(Clone, Debug, PartialEq)]
pub struct Through {
  /// The type of the other value and its rules. `None`: whatever the function takes.
  pub source: Option<(Layer, Rules)>,
  /// The way from the one to the other.
  pub by: By,
}

/// The way from one value to another.
#[derive(Clone, Debug, PartialEq)]
pub enum By {
  /// By `From`.
  From,
  /// By `TryFrom`.
  TryFrom {
    /// How often to try, of type `u32`. `None` is 100. `proptest` counts refusals itself.
    attempts: Option<Arg>,
  },
  /// By a function.
  Map(Arg),
  /// By a function that returns an `Option` or a `Result`.
  TryMap {
    /// The function.
    function: Arg,
    /// How often to try, of type `u32`. `None` is 100. `proptest` counts refusals itself.
    attempts: Option<Arg>,
  },
}
