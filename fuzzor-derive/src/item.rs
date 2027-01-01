//! From a type and its `#[quickcheck(...)]` attributes to the model.

use fuzzor_codegen::{
  derive::{BodySpec, FieldSpec},
  layers::{Layer, Recursive, Scope},
  model::{Arg, Body, Field, Fields, Item, ItemGroup, Make, Paths, Variant, VariantGroup},
};
use syn::{Data, DeriveInput, Error, Path, parse_quote};

use crate::attrs;

/// Reads a type with no attributes into the model, inferring direct recursion only.
pub(crate) fn read_plain(input: &DeriveInput) -> syn::Result<Item> {
  let scope = Scope {
    name: Some(&input.ident),
    generics: Some(&input.generics),
    recursive: Recursive::Inferred,
  };
  let fields = |declared: &syn::Fields| {
    let read = declared
      .iter()
      .map(|declared| {
        let mut field = Field::new(Layer::read(&declared.ty, &scope));
        field.name = declared.ident.clone();
        field
      })
      .collect();
    match declared {
      syn::Fields::Named(_) => Fields::Named(read),
      syn::Fields::Unnamed(_) => Fields::Unnamed(read),
      syn::Fields::Unit => Fields::Unit,
    }
  };
  let body = match &input.data {
    Data::Struct(data) => Body::Struct(fields(&data.fields)),
    Data::Enum(data) => Body::Enum(
      data
        .variants
        .iter()
        .map(|variant| Variant::new(variant.ident.clone(), fields(&variant.fields)))
        .collect(),
    ),
    Data::Union(_) => return Err(Error::new_spanned(input, "a union cannot be derived")),
  };
  Ok(Item::new(
    input.ident.clone(),
    input.generics.clone(),
    body,
    Paths::default(),
  ))
}

pub(crate) fn read(input: &DeriveInput) -> syn::Result<Item> {
  let (spec, recursive) = attrs::parse_recursive_spec(input)?;
  let mut recursive = recursive.into_iter();
  let mut fields = |declared: &syn::Fields, specs: Vec<FieldSpec>| {
    let read = declared
      .iter()
      .zip(specs)
      .zip(recursive.by_ref())
      .map(|((declared, spec), recursive)| field(input, declared, spec, recursive))
      .collect();
    match declared {
      syn::Fields::Named(_) => Fields::Named(read),
      syn::Fields::Unnamed(_) => Fields::Unnamed(read),
      syn::Fields::Unit => Fields::Unit,
    }
  };
  let body = match (&input.data, spec.body) {
    (Data::Struct(data), BodySpec::Struct(specs)) => Body::Struct(fields(&data.fields, specs)),
    (Data::Enum(data), BodySpec::Enum(specs)) => {
      let variants = data.variants.iter().zip(specs);
      Body::Enum(
        variants
          .map(|(declared, spec)| {
            let fields = fields(&declared.fields, spec.fields);
            let mut variant = Variant::new(declared.ident.clone(), fields);
            variant.skip = spec.skip;
            let (generate, shrink) = functions(spec.with, spec.arbitrary, spec.shrink);
            variant.groups.quickcheck = VariantGroup {
              generate,
              shrink,
              ..VariantGroup::default()
            };
            variant
          })
          .collect(),
      )
    }
    _ => return Err(Error::new_spanned(input, "a union cannot be derived")),
  };

  let mut paths = Paths::default();
  let container = spec.container;
  if let Some(path) = container.crate_path {
    paths.libraries.quickcheck = path;
  }
  let mut item = Item::new(input.ident.clone(), input.generics.clone(), body, paths);
  let (generate, shrink) = functions(container.with, container.arbitrary, container.shrink);
  item.groups.quickcheck = ItemGroup {
    bounds: container.bounds,
    generate,
    shrink,
    boxed: container.box_path,
    ..ItemGroup::default()
  };
  Ok(item)
}

fn field(
  input: &DeriveInput,
  declared: &syn::Field,
  spec: FieldSpec,
  recursive: Recursive,
) -> Field {
  let scope = Scope {
    name: Some(&input.ident),
    generics: Some(&input.generics),
    recursive,
  };
  let mut field = Field::new(Layer::read(&declared.ty, &scope));
  field.name = declared.ident.clone();
  field.recursive = matches!(recursive, Recursive::Yes | Recursive::List);
  if spec.default {
    field.rules.make = Make::Default;
  }
  let (generate, shrink) = functions(spec.with, spec.arbitrary, spec.shrink);
  field.groups.quickcheck.generate = generate;
  field.groups.quickcheck.shrink = shrink;
  field
}

/// The functions that make and shrink a value; a module has both.
fn functions(
  with: Option<Path>,
  arbitrary: Option<Path>,
  shrink: Option<Path>,
) -> (Option<Arg>, Option<Arg>) {
  let function = |path: Path| Arg::Path(parse_quote!(#path));
  match with {
    Some(module) => (
      Some(function(parse_quote!(#module::arbitrary))),
      Some(function(parse_quote!(#module::shrink))),
    ),
    None => (arbitrary.map(function), shrink.map(function)),
  }
}
