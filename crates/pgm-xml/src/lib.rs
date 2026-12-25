//! Lossless XML for PGM `map.xml` files.
//!
//! - [`syntax`]: parse any text, valid or not, into a tree of byte ranges.
//!   `Document::parse(s).text == s` always holds.
//! - [`edit`]: change the document with range edits that leave everything else untouched.
//! - [`pgm`]: PGM meaning: id definitions and references, rename, quick filters, outline.
//! - [`model`]: typed views for the UI: metadata, region shapes, filter suggestions.
//! - [`regions`]: write drawn and reshaped regions back as edits.
//! - [`schema`]: a catalogue of PGM modules and fields that the forms are built from.
//! - [`highlight`]: syntax-highlighting spans for the editor.

pub mod edit;
pub mod highlight;
pub mod model;
pub mod pgm;
pub mod includes;
pub mod protos;
pub mod recipes;
pub mod regions;
pub mod schema;
pub mod syntax;

pub use edit::{TextEdit, apply_edits};
pub use syntax::{Document, NodeId, NodeKind};

#[cfg(test)]
mod tests;
