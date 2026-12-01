//! Shared drawing widgets: rail buttons, chips, avatars, name colors.
//!
//! The component library, grouped by family into submodules:
//! buttons, menus, inputs, avatars, indicators and brand. Everything is
//! re-exported here, so callers keep using `crate::widgets::button`
//! style paths.

mod avatars;
mod brand;
mod buttons;
mod indicators;
mod inputs;
mod list_row;
mod menus;
mod scroll;

pub use avatars::*;
pub use brand::*;
pub use buttons::*;
pub use indicators::*;
pub use inputs::*;
pub use list_row::*;
pub use menus::*;
pub use scroll::*;
