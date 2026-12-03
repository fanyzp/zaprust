//! The backend contract: the command and event vocabulary and
//! the data types they carry. The crate root re-exports all of
//! it, so callers keep using `backend::{BackendCommand,
//! BackendEvent, ...}` exactly as before this split.

pub mod commands;
pub mod events;
pub mod types;

pub use commands::BackendCommand;
pub use events::{BackendEvent, EventRsvp};
pub use types::*;
