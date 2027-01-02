//! The layers of a field's type: what is inside what, down to the leaves.

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::{GenericArgument, GenericParam, Generics, Ident, PathArguments, PathSegment, Type};

/// A type, and what is inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
  /// The type of the whole.
  pub ty: Type,
  /// Whether `ty` names a parameter of the type around it, and so may need a bound.
  pub generic: bool,
  /// What it is.
  pub kind: Kind,
}

/// What a layer is.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
  /// `Option`.
  Optional(Box<Layer>),
  /// A pointer that owns one value, is made by `From` and read by `Deref`.
  Boxed(Pointer, Box<Layer>),
  /// A list.
  List(Collection, Box<Layer>),
  /// A set, which may hold fewer values than were put in.
  Set(Collection, Box<Layer>),
  /// A map: its keys, and its values.
  Map(Collection, Box<Layer>, Box<Layer>),
  /// A tuple.
  Tuple(Vec<Layer>),
  /// An array.
  Array(Box<Layer>),
  /// A text. One that is not `native` is made from `char`s by `FromIterator`, and read by
  /// `AsRef<str>`.
  Text {
    /// It is `String`, which every library knows.
    native: bool,
    /// It holds a fixed number of values at most. Nobody can read how many, so a `len` is needed.
    fixed: bool,
  },
  /// Anything else: its own implementation makes it.
  Leaf(Leaf),
}

/// An owning pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
  /// `Box`
  Box,
  /// `Rc`
  Rc,
  /// `Arc`
  Arc,
  /// Another one.
  Other,
}

/// What is known of a list, a set or a map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Collection {
  /// It is one of the standard library, for which every library has an implementation. Another
  /// one is made by `FromIterator`.
  pub native: bool,
  /// It holds a fixed number of values at most. Nobody can read how many, so a `len` is needed.
  pub fixed: bool,
}

/// The innermost layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
  /// Its place in a cycle.
  pub role: Role,
  /// The types among its own arguments, and among theirs.
  pub arguments: Vec<Type>,
  /// The type parameters that it names.
  pub parameters: Vec<Ident>,
}

/// The place of a leaf in a cycle of types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
  /// In none.
  Plain,
  /// It is the type itself, with its own parameters.
  Itself,
  /// It leads back to the type.
  Cycle,
}

/// What a field says about its part in a cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Recursive {
  /// Nothing: a field is recursive if it names the type itself.
  #[default]
  Inferred,
  /// `recursive`: every leaf of the field takes a share, but for the primitive types.
  Yes,
  /// `recursive = list`: the same, and the outermost type is a list although its name does not
  /// say so.
  List,
  /// `recursive = false`: the type that is named is another one of the same name.
  No,
}

/// What [`Layer::read`] knows of the type around a field.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scope<'a> {
  /// The name of the type. Without one nothing is seen to be the type itself.
  pub name: Option<&'a Ident>,
  /// Its parameters.
  pub generics: Option<&'a Generics>,
  /// What the field says.
  pub recursive: Recursive,
}

impl Layer {
  /// Reads the layers off a type, by the names of the standard library and of a few well-known
  /// collections.
  ///
  /// ```
  /// use fuzzor_codegen::layers::{Kind, Layer, Scope};
  /// use syn::parse_quote;
  ///
  /// let layer = Layer::read(&parse_quote!(Option<Vec<u8>>), &Scope::default());
  /// let Kind::Optional(inner) = layer.kind else { panic!() };
  /// assert!(matches!(inner.kind, Kind::List(..)));
  /// ```
  pub fn read(ty: &Type, scope: &Scope<'_>) -> Self {
    let as_list = scope.recursive == Recursive::List;
    Self {
      ty: ty.clone(),
      generic: scope.is_generic(ty),
      kind: scope.kind(ty, as_list),
    }
  }

  /// Whether a leaf of it goes round.
  pub fn is_recursive(&self) -> bool {
    match &self.kind {
      Kind::Leaf(leaf) => leaf.role != Role::Plain,
      _ => self.inner().into_iter().any(Self::is_recursive),
    }
  }

  /// The layers directly inside.
  pub fn inner(&self) -> Vec<&Layer> {
    match &self.kind {
      Kind::Optional(inner)
      | Kind::Boxed(_, inner)
      | Kind::List(_, inner)
      | Kind::Set(_, inner)
      | Kind::Array(inner) => vec![inner],
      Kind::Map(_, key, value) => vec![key, value],
      Kind::Tuple(parts) => parts.iter().collect(),
      Kind::Text { .. } | Kind::Leaf(_) => Vec::new(),
    }
  }

  /// The leaves, from left to right.
  pub fn leaves(&self) -> Vec<(&Layer, &Leaf)> {
    match &self.kind {
      Kind::Leaf(leaf) => vec![(self, leaf)],
      _ => self.inner().into_iter().flat_map(Self::leaves).collect(),
    }
  }
}

impl Scope<'_> {
  fn kind(&self, ty: &Type, as_list: bool) -> Kind {
    let read = |ty: &Type| {
      let recursive = match self.recursive {
        Recursive::List => Recursive::Yes,
        other => other,
      };
      Box::new(Layer::read(ty, &Scope { recursive, ..*self }))
    };
    match ty {
      Type::Paren(inner) => return self.kind(&inner.elem, as_list),
      Type::Group(inner) => return self.kind(&inner.elem, as_list),
      Type::Tuple(tuple) if !tuple.elems.is_empty() => {
        return Kind::Tuple(tuple.elems.iter().map(|ty| *read(ty)).collect());
      }
      Type::Array(array) => return Kind::Array(read(&array.elem)),
      Type::Path(path) if path.qself.is_none() => {
        let Some(segment) = path.path.segments.last() else {
          return self.leaf(ty);
        };
        let arguments = arguments(segment);
        let native = Collection {
          native: true,
          fixed: false,
        };
        let foreign = Collection::default();
        let sized = |ty: &Type| !is_unsized(ty);
        if let (true, Some(inner)) = (as_list, arguments.first()) {
          return Kind::List(foreign, read(inner));
        }
        let name = segment.ident.to_string();
        match (name.as_str(), &*arguments) {
          ("String", []) => {
            let fixed =
              path.path.segments[0].ident == "heapless" || value_argument_count(segment) > 0;
            return Kind::Text {
              native: !fixed,
              fixed,
            };
          }
          ("String", [arg]) if self.is_constant(arg) => {
            return Kind::Text {
              native: false,
              fixed: true,
            };
          }
          ("ArrayString", _) => {
            return Kind::Text {
              native: false,
              fixed: true,
            };
          }
          ("Option", [inner]) => return Kind::Optional(read(inner)),
          ("Box", [inner]) if sized(inner) => return Kind::Boxed(Pointer::Box, read(inner)),
          ("Rc", [inner]) if sized(inner) => return Kind::Boxed(Pointer::Rc, read(inner)),
          ("Arc", [inner]) if sized(inner) => return Kind::Boxed(Pointer::Arc, read(inner)),
          ("Vec", [inner, ..]) => {
            let second_is_const = second_value_argument(segment).is_some_and(|arg| match arg {
              GenericArgument::Const(expr) => is_const_expr(expr),
              GenericArgument::Type(ty) => self.is_constant(ty),
              _ => false,
            });
            let heapless = path.path.segments[0].ident == "heapless" || second_is_const;
            let list = Collection {
              native: !heapless && value_argument_count(segment) == 1,
              fixed: heapless,
            };
            return Kind::List(list, read(inner));
          }
          ("VecDeque" | "LinkedList" | "BinaryHeap", [inner]) => {
            return Kind::List(native, read(inner));
          }
          ("ArrayVec", [inner, ..]) => {
            let fixed = Collection {
              native: false,
              fixed: true,
            };
            let item = if value_argument_count(segment) == 1 {
              element(inner)
            } else {
              inner
            };
            return Kind::List(fixed, read(item));
          }
          ("SmallVec" | "TinyVec", [inner, ..]) => {
            let item = if value_argument_count(segment) == 1 {
              element(inner)
            } else {
              inner
            };
            return Kind::List(foreign, read(item));
          }
          ("ThinVec", [inner, ..]) => return Kind::List(foreign, read(inner)),
          ("BTreeSet", [inner, ..]) => return Kind::Set(native, read(inner)),
          ("HashSet" | "IndexSet", [inner, ..]) => return Kind::Set(foreign, read(inner)),
          ("BTreeMap", [key, value, ..]) => {
            return Kind::Map(native, read(key), read(value));
          }
          ("HashMap" | "IndexMap", [key, value, ..]) => {
            return Kind::Map(foreign, read(key), read(value));
          }
          _ => {}
        }
      }
      _ => {}
    }
    self.leaf(ty)
  }

  fn leaf(&self, ty: &Type) -> Kind {
    if is_phantom_data(ty) {
      return Kind::Leaf(Leaf {
        role: Role::Plain,
        arguments: Vec::new(),
        parameters: Vec::new(),
      });
    }
    let mut nested = Vec::new();
    collect_arguments(ty, &mut nested);
    if self.recursive == Recursive::No {
      nested.retain(|ty| !self.is_itself(ty) && !self.names_itself(ty) && !self.is_constant(ty));
    } else {
      nested.retain(|ty| self.names_itself(ty) || !self.is_constant(ty));
    }
    let role = match self.recursive {
      Recursive::No => Role::Plain,
      _ if self.is_itself(ty) => Role::Itself,
      _ if nested.iter().any(|ty| self.is_itself(ty)) || self.names_itself(ty) => Role::Cycle,
      Recursive::Yes | Recursive::List if !is_primitive(ty) => Role::Cycle,
      _ => Role::Plain,
    };
    Kind::Leaf(Leaf {
      role,
      arguments: nested,
      parameters: self.parameters(ty, |param| matches!(param, GenericParam::Type(_))),
    })
  }

  /// `Self`, or the name with the type's own parameters in their order.
  fn is_itself(&self, ty: &Type) -> bool {
    let Some(segment) = single_segment(ty) else {
      return false;
    };
    if segment.ident == "Self" {
      return self.name.is_some();
    }
    if self.name != Some(&segment.ident) {
      return false;
    }
    let own: Vec<String> = self
      .generics
      .iter()
      .flat_map(|generics| &generics.params)
      .map(|param| match param {
        GenericParam::Type(ty) => ty.ident.to_string(),
        GenericParam::Const(constant) => constant.ident.to_string(),
        GenericParam::Lifetime(lifetime) => lifetime.lifetime.to_token_stream().to_string(),
      })
      .collect();
    let given: Vec<String> = match &segment.arguments {
      PathArguments::AngleBracketed(given) => given
        .args
        .iter()
        .map(|arg| arg.to_token_stream().to_string())
        .collect(),
      _ => Vec::new(),
    };
    own == given
  }

  /// The argument of a constant parameter looks like a type where it is a name: one of the
  /// type's own constant parameters, or a constant, told by its spelling.
  fn is_constant(&self, ty: &Type) -> bool {
    let Some(segment) = single_segment(ty) else {
      return false;
    };
    let own_const = self
      .generics
      .is_some_and(|generics| generics.const_params().any(|c| c.ident == segment.ident));
    if own_const {
      return true;
    }
    let own_type = self
      .generics
      .is_some_and(|generics| generics.type_params().any(|t| t.ident == segment.ident));
    if own_type {
      return false;
    }
    let name = segment.ident.to_string();
    segment.arguments.is_empty()
      && name.chars().any(|c| c.is_ascii_uppercase())
      && name
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
  }

  /// The name with other arguments.
  fn names_itself(&self, ty: &Type) -> bool {
    single_segment(ty).is_some_and(|segment| Some(&segment.ident) == self.name)
  }

  fn is_generic(&self, ty: &Type) -> bool {
    !self.parameters(ty, |_| true).is_empty()
      || self
        .generics
        .is_some_and(|generics| !generics.params.is_empty())
        && names_str(ty.to_token_stream(), "Self")
  }

  fn parameters(&self, ty: &Type, select: fn(&GenericParam) -> bool) -> Vec<Ident> {
    self
      .generics
      .iter()
      .flat_map(|generics| &generics.params)
      .filter(|param| select(param))
      .filter_map(|param| match param {
        GenericParam::Type(ty) => Some(&ty.ident),
        GenericParam::Const(constant) => Some(&constant.ident),
        GenericParam::Lifetime(_) => None,
      })
      .filter(|ident| names(ty.to_token_stream(), ident))
      .cloned()
      .collect()
  }
}

fn names(tokens: TokenStream, ident: &Ident) -> bool {
  tokens.into_iter().any(|tree| match tree {
    TokenTree::Ident(found) => found == *ident,
    TokenTree::Group(group) => names(group.stream(), ident),
    _ => false,
  })
}

fn names_str(tokens: TokenStream, name: &str) -> bool {
  tokens.into_iter().any(|tree| match tree {
    TokenTree::Ident(found) => found == name,
    TokenTree::Group(group) => names_str(group.stream(), name),
    _ => false,
  })
}

fn single_segment(ty: &Type) -> Option<&PathSegment> {
  match ty {
    Type::Paren(inner) => single_segment(&inner.elem),
    Type::Group(inner) => single_segment(&inner.elem),
    Type::Path(path) if path.qself.is_none() && path.path.segments.len() == 1 => {
      path.path.segments.first()
    }
    _ => None,
  }
}

fn arguments(segment: &PathSegment) -> Vec<&Type> {
  match &segment.arguments {
    PathArguments::AngleBracketed(given) => given
      .args
      .iter()
      .filter_map(|arg| match arg {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
      })
      .collect(),
    _ => Vec::new(),
  }
}

fn value_argument_count(segment: &PathSegment) -> usize {
  match &segment.arguments {
    PathArguments::AngleBracketed(given) => given
      .args
      .iter()
      .filter(|arg| matches!(arg, GenericArgument::Type(_) | GenericArgument::Const(_)))
      .count(),
    _ => 0,
  }
}

fn second_value_argument(segment: &PathSegment) -> Option<&GenericArgument> {
  match &segment.arguments {
    PathArguments::AngleBracketed(given) => given
      .args
      .iter()
      .filter(|arg| matches!(arg, GenericArgument::Type(_) | GenericArgument::Const(_)))
      .nth(1),
    _ => None,
  }
}

fn is_const_expr(expr: &syn::Expr) -> bool {
  match expr {
    syn::Expr::Lit(_) | syn::Expr::Block(_) => true,
    syn::Expr::Group(inner) => is_const_expr(&inner.expr),
    _ => false,
  }
}

/// Every type argument inside `ty`, at any depth.
fn collect_arguments(ty: &Type, out: &mut Vec<Type>) {
  let inner: Vec<&Type> = match ty {
    Type::Path(path) => path.path.segments.iter().flat_map(arguments).collect(),
    Type::Paren(inner) => return collect_arguments(&inner.elem, out),
    Type::Group(inner) => return collect_arguments(&inner.elem, out),
    Type::Tuple(tuple) => tuple.elems.iter().collect(),
    Type::Array(array) => vec![&array.elem],
    Type::Slice(slice) => vec![&slice.elem],
    _ => return,
  };
  for ty in inner {
    out.push(ty.clone());
    collect_arguments(ty, out);
  }
}

/// `SmallVec<[T; 4]>` and its like name the array that they hold.
fn element(ty: &Type) -> &Type {
  match ty {
    Type::Array(array) => &array.elem,
    ty => ty,
  }
}

fn is_unsized(ty: &Type) -> bool {
  match ty {
    Type::Slice(_) | Type::TraitObject(_) => true,
    _ => single_segment(ty).is_some_and(|segment| segment.ident == "str"),
  }
}

pub(crate) fn is_phantom_data(ty: &Type) -> bool {
  match ty {
    Type::Paren(inner) => is_phantom_data(&inner.elem),
    Type::Group(inner) => is_phantom_data(&inner.elem),
    Type::Path(path) if path.qself.is_none() => path
      .path
      .segments
      .last()
      .is_some_and(|segment| segment.ident == "PhantomData"),
    _ => false,
  }
}

pub(crate) fn is_primitive(ty: &Type) -> bool {
  const NAMES: &[&str] = &[
    "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32",
    "f64", "bool", "char",
  ];
  matches!(ty, Type::Tuple(tuple) if tuple.elems.is_empty())
    || single_segment(ty).is_some_and(|segment| NAMES.iter().any(|name| segment.ident == name))
}
