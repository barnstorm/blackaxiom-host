//! blackaxiom-host: the host library. One session over `nexus::compose::Composition`, with the engines behind cargo
//! features (`edict`, `animus`, `omen`) and no host toolkit in it. The host is an implementor of the engines' slots
//! through the NEXUS contract (Bill's rule of 2026-12-02: "Godot and any game are implementors of these engines, NOT
//! the other way round"). The Godot binding (`blackaxiom-godot`) and SCRIBE's living runs both stand on this crate:
//! one session, no second copy (AGENTS.md rule 2).

pub mod session;

pub use session::{features, ActionRoute, HostWorld, Session, CLOCK, DEFAULT_BUDGET, HOST_ISSUER, SAVE_FORMAT};
