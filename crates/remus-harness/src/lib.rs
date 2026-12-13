//! Acceptance harness: the transaction client, the ID query, the evidence
//! file formats and the pure survival checker. Formats are specified in
//! `acceptance/FORMATS.md`; the wire protocol lives in `remus-wire`.
//!
//! IO is confined to [`client::run`], [`query::query`] and the binary; the
//! formats and [`check::check`] are pure.

pub mod check;
pub mod client;
pub mod client_log;
pub mod gate;
pub mod guest_frames;
pub mod ids;
pub mod manifest;
pub mod query;
pub mod rig_log;
pub mod text;
pub mod verdict;
