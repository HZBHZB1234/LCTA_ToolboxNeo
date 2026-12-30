//! Shared options, UI metadata and versioned JSON lines for game enhancement.
//! Only persistent settings belong in [Options]. A single [ApplyRequest] carries
//! the draft, one-shot actions and their shared, non-persistent confirmation.
#![forbid(unsafe_code)]

mod actions;
mod data;
mod feedback;
mod ids;
mod options;
mod protocol;
mod sanitize;

pub use actions::*;
pub use data::*;
pub use feedback::*;
pub use ids::*;
pub use options::*;
pub use protocol::*;
pub use sanitize::*;
