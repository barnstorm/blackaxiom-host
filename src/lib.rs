//! blackaxiom-host: the host library. One session over `nexus::compose::Composition`, with the engines behind cargo
//! features (`edict`, `animus`, `omen`) and no host toolkit in it. The host is an implementor of the engines' slots
//! through the NEXUS contract (Bill's rule of 2026-12-02: "Godot and any game are implementors of these engines, NOT
//! the other way round"). The Godot binding (`blackaxiom-godot`) and SCRIBE's living runs both stand on this crate:
//! one session, no second copy (AGENTS.md rule 2).
//!
//! ORACLE is a fourth, optional feature (`oracle`, off by default: nothing requires it). With it and `animus`, the
//! library carries [`OracleDecisionAdapter`], which puts ANIMUS's decision stages to ORACLE's algorithms behind
//! ANIMUS's own decision-provider trait; a session registers it by name (`Session::register_oracle_provider`).

#[cfg(all(feature = "animus", feature = "oracle"))]
pub mod oracle_adapter;
pub mod session;

#[cfg(all(feature = "animus", feature = "oracle"))]
pub use oracle_adapter::OracleDecisionAdapter;

pub use session::{features, ActionRoute, HostWorld, Session, SessionLimits, CLOCK, DEFAULT_BUDGET, HOST_ISSUER, RECORDING_FORMAT, SAVE_FORMAT};
