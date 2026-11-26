//! Text data formats (`docs/mscn.md`): the shared value syntax, `.mscn` scenes and flat
//! `key = value` documents (project manifest, save files). One parser and one writer for
//! all of them; the lexer is MurkaPL's, so strings and numbers behave exactly as in scripts.

pub mod flat;
pub mod mscn;
pub mod syntax;

pub use flat::{FlatDoc, parse_flat, write_flat};
pub use mscn::{
    MSCN_VERSION, NodeDesc, NodeSource, OverrideDesc, PropertyDesc, ResourceDecl, SceneDesc,
    node_name_error, parse_scene, write_scene, write_scene_checked,
};
pub use syntax::Pos;
