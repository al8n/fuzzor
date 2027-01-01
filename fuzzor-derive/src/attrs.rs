//! Parsing of `#[quickcheck(...)]` attributes for containers, fields, and enum variants.

use fuzzor_codegen::derive::{BodySpec, ContainerSpec, DeriveSpec, FieldSpec, VariantSpec};
use syn::{
  Attribute, Data, DeriveInput, Error, Fields, Path, Token, WherePredicate, parse_str,
  punctuated::Punctuated,
};

fn parse_path(lit: &syn::LitStr) -> syn::Result<Path> {
  parse_str::<Path>(&lit.value()).map_err(|e| Error::new(lit.span(), e))
}

fn parse_predicates(lit: &syn::LitStr) -> syn::Result<Vec<WherePredicate>> {
  let parser = Punctuated::<WherePredicate, Token![,]>::parse_terminated;
  syn::parse::Parser::parse_str(parser, &lit.value())
    .map(|p| p.into_iter().collect())
    .map_err(|e| {
      Error::new(
        lit.span(),
        format!("failed to parse `bound` as where-predicates: {e}"),
      )
    })
}

/// Parse all `#[quickcheck(...)]` attributes on `input` into a [`DeriveSpec`], validating every
/// field and variant upfront regardless of which codegen path runs later.
pub(crate) fn parse_derive_spec(input: &DeriveInput) -> syn::Result<DeriveSpec> {
  let container = parse_container_attrs(&input.attrs)?;
  let body = match &input.data {
    Data::Struct(data) => BodySpec::Struct(parse_fields_attrs(&data.fields)?),
    Data::Enum(data) => {
      let mut variants = Vec::with_capacity(data.variants.len());
      for variant in &data.variants {
        let mut spec = parse_variant_attrs(&variant.attrs)?;
        spec.fields = parse_fields_attrs(&variant.fields)?;
        variants.push(spec);
      }
      BodySpec::Enum(variants)
    }
    Data::Union(_) => BodySpec::Union,
  };
  Ok(DeriveSpec { container, body })
}

fn parse_fields_attrs(fields: &Fields) -> syn::Result<Vec<FieldSpec>> {
  fields.iter().map(|f| parse_field_attrs(&f.attrs)).collect()
}

fn parse_container_attrs(attrs: &[Attribute]) -> syn::Result<ContainerSpec> {
  let mut out = ContainerSpec::default();
  for attr in attrs {
    if !attr.path().is_ident("quickcheck") {
      continue;
    }
    attr.parse_nested_meta(|meta| {
      if meta.path.is_ident("crate") {
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.crate_path = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("bound") {
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.bounds.extend(parse_predicates(&lit)?);
      } else if meta.path.is_ident("with") {
        if out.arbitrary.is_some() {
          return Err(meta.error(
            "`with` and `arbitrary` are mutually exclusive on a container — \
             `with = \"mod\"` already provides `arbitrary` via `mod::arbitrary`",
          ));
        }
        if out.shrink.is_some() {
          return Err(meta.error(
            "`with` and `shrink` are mutually exclusive on a container — \
             `with = \"mod\"` already provides `shrink` via `mod::shrink`",
          ));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.with = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("arbitrary") {
        if out.with.is_some() {
          return Err(meta.error(
            "`arbitrary` and `with` are mutually exclusive on a container — \
             `with = \"mod\"` already provides `arbitrary` via `mod::arbitrary`",
          ));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.arbitrary = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("shrink") {
        if out.with.is_some() {
          return Err(meta.error(
            "`shrink` and `with` are mutually exclusive on a container — \
             `with = \"mod\"` already provides `shrink` via `mod::shrink`",
          ));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.shrink = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("box") {
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.box_path = Some(parse_path(&lit)?);
      } else {
        return Err(meta.error(
          "unknown container attribute; expected `crate`, `bound`, `with`, \
           `arbitrary`, `shrink`, or `box`",
        ));
      }
      Ok(())
    })?;
  }
  Ok(out)
}

fn parse_field_attrs(attrs: &[Attribute]) -> syn::Result<FieldSpec> {
  let mut out = FieldSpec::default();
  for attr in attrs {
    if !attr.path().is_ident("quickcheck") {
      continue;
    }
    attr.parse_nested_meta(|meta| {
      if meta.path.is_ident("with") {
        if out.arbitrary.is_some() {
          return Err(meta.error(
            "`with` and `arbitrary` are mutually exclusive on a field — \
             `with = \"mod\"` already provides `arbitrary` via `mod::arbitrary`",
          ));
        }
        if out.shrink.is_some() {
          return Err(meta.error(
            "`with` and `shrink` are mutually exclusive on a field — \
             `with = \"mod\"` already provides `shrink` via `mod::shrink`",
          ));
        }
        if out.default {
          return Err(meta.error("`with` and `default` are mutually exclusive on a field"));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.with = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("arbitrary") {
        if out.with.is_some() {
          return Err(meta.error(
            "`arbitrary` and `with` are mutually exclusive on a field — \
             `with = \"mod\"` already provides `arbitrary` via `mod::arbitrary`",
          ));
        }
        if out.default {
          return Err(meta.error("`arbitrary` and `default` are mutually exclusive on a field"));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.arbitrary = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("shrink") {
        if out.with.is_some() {
          return Err(meta.error(
            "`shrink` and `with` are mutually exclusive on a field — \
             `with = \"mod\"` already provides `shrink` via `mod::shrink`",
          ));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.shrink = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("default") {
        if out.with.is_some() || out.arbitrary.is_some() {
          return Err(
            meta.error("`default` is mutually exclusive with `with` and `arbitrary` on a field"),
          );
        }
        out.default = true;
      } else {
        return Err(
          meta
            .error("unknown field attribute; expected `with`, `arbitrary`, `shrink`, or `default`"),
        );
      }
      Ok(())
    })?;
  }
  Ok(out)
}

fn parse_variant_attrs(attrs: &[Attribute]) -> syn::Result<VariantSpec> {
  let mut out = VariantSpec::default();
  for attr in attrs {
    if !attr.path().is_ident("quickcheck") {
      continue;
    }
    attr.parse_nested_meta(|meta| {
      if meta.path.is_ident("skip") {
        out.skip = true;
      } else if meta.path.is_ident("with") {
        if out.arbitrary.is_some() {
          return Err(meta.error("`with` and `arbitrary` are mutually exclusive on a variant"));
        }
        if out.shrink.is_some() {
          return Err(meta.error("`with` and `shrink` are mutually exclusive on a variant"));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.with = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("arbitrary") {
        if out.with.is_some() {
          return Err(meta.error("`arbitrary` and `with` are mutually exclusive on a variant"));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.arbitrary = Some(parse_path(&lit)?);
      } else if meta.path.is_ident("shrink") {
        if out.with.is_some() {
          return Err(meta.error("`shrink` and `with` are mutually exclusive on a variant"));
        }
        let lit: syn::LitStr = meta.value()?.parse()?;
        out.shrink = Some(parse_path(&lit)?);
      } else {
        return Err(
          meta
            .error("unknown variant attribute; expected `skip`, `with`, `arbitrary`, or `shrink`"),
        );
      }
      Ok(())
    })?;
  }
  Ok(out)
}
