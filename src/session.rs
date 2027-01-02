//! `Session`: the host library's session over `nexus::compose::Composition` (NEXUS §7, §11; AGENTS.md rules 1 to
//! 3), used by the Godot binding (`blackaxiom-godot`) and by SCRIBE's living runs alike: one session, no second copy.
//!
//! The host is an implementor of the engines' slots through the NEXUS contract and never a consumer of an
//! engine's internals. A session is opened from a SCRIBE export folder, read as data: the symbol file (the one
//! vocabulary), and the package of each engine that is compiled in (`cargo build --features ...`). The engines
//! that are present fill their slots through the contract:
//!
//! - EDICT, when compiled in, is the world (`nexus::Provider`, `Advance`, `Checkpoint`); otherwise the world slot
//!   is filled by the host's own code: anything implementing [`HostWorld`] (the contract with `Advance` and
//!   `Checkpoint`; in the Godot host, a GDScript node behind its `HostWorld`).
//! - ANIMUS, when compiled in, is the agency (`DecisionCollector` for the composition; its kernel decides at B2
//!   against the world as a `Provider`). What the export gives the agency beside its package
//!   (`<world>.actorbindings.json`: each actor's visibility policies, each goal's execution window) the session applies
//!   at open through the kernel's own host calls (`set_agent_observer_policies`, `set_goal_temporal`). The need each
//!   action satisfies (`actions.<id>.satisfies`, in the same file) falls when the action's outcome is committed, whether
//!   the world or a host executor carried it out. Its choosing may be filled by the host: any `animus::decision::DecisionPoint`
//!   answers the kernel's decision requests, as data (in the Godot host, a GDScript node behind `HostChooser`).
//! - OMEN, when compiled in, is the narrative (`NarrativeRunner`; it reads the world through `ProviderView`).
//!
//! The composition builds the ownership map from the slots, drives B0 to B7, and enforces AUTH-001 and AUTH-005.
//! Everything a host hands in or reads out is `nexus::Value`. Errors are `NexusError`s; a binding turns them into
//! what its host reads.
//!
//! The surface a game needs beyond a tick (the Corvasse adapter's eleven calls), over the contract:
//!
//! - `save()` / `load()`: every present slot's `nexus::Checkpoint` export in one `nexus::CoordinatedCheckpoint`
//!   (checksummed, content-hash locked), with the tick, the cursor the agency has been shown up to, the open
//!   narrative requests, the host intents, the claims and what the executors have at the world. A changed export is refused (`EXPORT_CHANGED`). A slot
//!   with no checkpoint (a build or an engine without it) is named in the block's `unsaved` and refused on load unless
//!   the host accepts that it restarts from the export (OMEN restores since omen 0ab967e); the agency never restarts
//!   from the export (its operation ids would be issued again), so a save without its component is refused. The composition's own
//!   record (world cursor, requests outstanding at the world, receipts owed, transaction counter, coordinator record,
//!   authority map) is a component of the checkpoint (NEXUS §18), restored into the fresh composition on a load; the
//!   session's own cursor and request list are kept beside it for a save made before it was. Before anything is
//!   restored a load also compares each component's `engine_type` with its slot's descriptor
//!   (`INCOMPATIBLE_VERSION`) and the components' frontier ticks with the manifest's tick and with each other
//!   (`INVALID_SCHEMA`, `INCONSISTENT_FRONTIER`): the world stands at the saved tick, the agency and the narrative
//!   at the last tick they took part in, never beyond the world's or the coordinator's. The actors' decision leases are
//!   the world's and come back with its checkpoint (ED-A020); the agency's epochs come back from the save, and the load
//!   registers nothing with the world (`decision_authorities` in its result is empty), except for a save made before the
//!   session kept its epochs, whose world held no leases: then each actor's authority is registered again there. Any
//!   deferred decision-authority registration (`pending_decision_authorities`, or an entity-bound actor missing from a
//!   non-empty saved `decision_epochs`) and any deferred `promotion_beliefs` are restored on `load` without mutating the
//!   world (NEXUS §18: restore without executing decisions, preserving the saved world hash for `replay_begin`) and
//!   retried once at the start of the next `step_tick` before B2.
//! - `report_outcome(id, ok, code)`: a host-carried action's result to the agency through
//!   `DecisionCollector::apply_outcome`, or a narrative request's result through the narrative's input
//!   (`core:record_task_result`). `report_outcome_as(id, executor, epoch, ok, code, measures)` is a host-carried
//!   action's result from a named executor under its lease. A report that names no executor stands only while the
//!   intent is held under the lease it was given to the host under (`given_under`): after a hand-over it is refused
//!   (`NOT_AUTHORISED`, `STALE_EPOCH`) and the executor that holds the lease reports under its name. Both named and
//!   unnamed reports also check `Composition::authorise_execution` over the held intent's resolved operation
//!   (`held.performs` / `held.action`): anything for an operation assigned to another holder (or a declared
//!   decision-state write) is refused (`NOT_AUTHORISED`) for `ok: true` and `ok: false` alike, before a save and after
//!   a load, leaving ANIMUS state, `host_intents`, and `telemetry()` unchanged.
//! - `host_requests()`, `host_intents()`, `host_intent_receipts()`, `claim(actor, executor)`, `release(actor)`,
//!   `release_execution_authority(operation, actor)`: the narrative's requests to
//!   the host, and an actor whose actions the host carries out itself. At B2 (`Agency::collect_decisions`), a claimed
//!   actor's planned action is held in `host_intents` only when `Composition::authorise_execution` authorises the
//!   claiming executor for `(actor, action_type)`; operations carved out to an agency executor or assigned to another
//!   holder are forwarded to B3 instead (where NEXUS commits an agency carve-out or refuses another holder's operation
//!   `NOT_AUTHORISED` with a receipt applied back to ANIMUS). Provisional `host_intents` inserted during B2 are rolled
//!   back atomically in `Agency::abort_decisions` if B3 fails (NEXUS §11, I-08). The executor is fenced by its lease
//!   (NEXUS §9, §13; I-14). A held intent names the lease it is held under (`executor`, `epoch`); after a hand-over it
//!   is the new executor's. `submit({intent, executor, epoch})` hands the world a held intent as the actor's own only
//!   from the executor that holds the actor's execution lease at that epoch and is authorised for `(actor, action_type)`
//!   by `Composition::authorise_execution` (respecting explicit operation execution assignments across the actor's
//!   registered names and any-actor assignments, not whole-actor `family::DECISIONS` alone; NEXUS §7, §14), and
//!   `report_outcome_as` / `report_outcome` commit an outcome only from an executor holding that lease and authorised
//!   over the held intent's operation: anything under a revoked epoch, by another executor, or for an operation
//!   assigned to another holder is refused (`NOT_AUTHORISED`), before a save and after a load alike, and changes
//!   nothing. What an executor or host actor command has queued at the world is kept with its `action_type` (and
//!   `lease_fenced` flag when not tied to a whole-actor lease) in `dispatched` (and in `save`/`load`, where any
//!   malformed or `action_type`-less entry is rejected atomically in Pass 1 with `INVALID_SCHEMA` before restoring
//!   components; NEXUS §18). Operations the world has already answered (terminal `Provider::status` or
//!   `UNKNOWN_REFERENCE` outside a forwarded held intent) are retired from `dispatched` in `after_tick`, on `step_tick`'s error path (so a B4, B5, or
//!   B6 failure after B3 committed does not leave completed entries in `dispatched` or `save()`), and upfront in
//!   `fence_dispatched` (so a restored terminal entry is retired without calling `world.cancel`). On `step_tick`'s
//!   error path, whenever B3 committed this step (`coordinator.tick_committed` journaled) before a post-B3 barrier
//!   (B4, B5, or B6) failed, the session also applies every post-B3 agency reconciliation `after_tick` applies, once:
//!   `settle_transitions()` finishes or reverts any pending `expand_cohort`/`contract_cohort` whose `core:transfer` is
//!   already terminal at the world (preserving settled `representation` answers across `save`/`load` for the recovery
//!   tick's report),
//!   B2 `performs`-refused intents in `Agency::refused` take their `FAILED` outcome immediately, terminal outcome
//!   receipts for B2->B3 agency intents are applied to ANIMUS and recorded in `telemetry()` once B4 event delivery has
//!   run (while intents still awaiting B4 `observe_events` stay in NEXUS's `pending_outcomes` so recovery delivers
//!   events before outcomes in uninterrupted causal order and `after_tick` records their `final_receipts` in
//!   `telemetry()` once), and any B4-promoted actors are registered in `actors`, `Composition`
//!   (`register_decision_controller`, `register_identity`),
//!   `identities`, and the world (`register_decision_authority`, ED-A020) with rule promotion beliefs submitted (any
//!   transient `ProviderUnavailable` world registration or belief submission is deferred into
//!   `pending_decision_authorities` / `promotion_beliefs`, restored on `load` without mutating the world, and retried
//!   once at the start of the next `step_tick` before B2). On a retry tick after a post-B4 B5/B6 failure (where B4
//!   already advanced `composition.world_cursor`), `after_tick` recovers the unreported committed events in
//!   `(reported_cursor, delivered_cursor]` into `report["world_events"]`, advances `world_cursor` and
//!   `reported_cursor`, and runs `raise_wakes` identically to the uninterrupted tick. Every still-pending
//!   entry is revalidated unconditionally before every advance of the world (with or without an agency, Rule 1),
//!   resolving the actor across its agent id and world entity through the composition's identities (`actor_names`)
//!   against `Composition::authorise_execution` / `Composition::execution_assignment` (and the active lease when
//!   `lease_fenced`, or an explicit operation assignment when `lease_fenced: false` on an agency actor), cancelling
//!   any operation whose authority no longer stands (and refusing the tick `NOT_AUTHORISED` if `world.cancel` fails);
//!   an actor is handed over (`claim`, `release`) or contracted (`contract_cohort`) only at a safe point: not while
//!   the world has yet to answer any operation dispatched under either its agent id or its world entity
//!   (`PRECONDITION_FAILED`). A host command that acts as an actor (`submit({type, actor, ..})`, by agent id or world
//!   entity) decides whether the operation writes decision state strictly from the vocabulary's declaration
//!   (`writes_decision_state`: `family::AGENCY_UPDATES`), never from who would be authorised to do it; checks explicit
//!   `Composition::execution_assignment` before any `execution_epoch` check; never bypasses execution fencing on
//!   `execution_epoch` — authorising first (requiring `HOST_ISSUER` to hold an explicit operation assignment —
//!   tracked in `dispatched` with `lease_fenced: false` — or the actor's active execution lease matching any supplied
//!   `execution_epoch` and pass `Composition::authorise_execution`, refusing declared decision-state writes with or
//!   without an epoch — unclaimed, claimed, or after `claim`+`release` — on EDICT and any `HostWorld` alike, and
//!   returning the same defined `NOT_AUTHORISED` refusal with zero world submission whichever actor name — agent id or
//!   world entity — was given) and rewriting/submitting the authorised intent to the world last as it will be sent;
//!   and for a non-agency entity or no-agency session, enforcing `Composition::execution_assignment` and any
//!   `family::DECISIONS` grant across all linked identity names, tracked in `dispatched` with `lease_fenced: false`).
//!   When an agency is present,
//!   `Session::open` registers `animus::DEFAULT_EXECUTOR` with `Composition::register_agency_executor` so content
//!   carving out an operation to `"executor:default"` commits before the first `claim`, while claimed, and across
//!   pre-`agency_executors` restores.
//! - `contract_cohort(request)`, `expand_cohort(request)`, `representation_changes()`: a change of representation
//!   at the host's request (NEXUS §13 fidelity transfer; ANIMUS 12.2, A10; `session/representation.rs`). The figures
//!   are read from the world through the contract, the agency converts the subjects, and the world moves their
//!   quantities between their own accounts and the cohort's in one atomic `core:transfer`; the next tick's report
//!   says under `representation` whether each change completed, or was undone in the agency because the world
//!   refused it. Changes under way are in the save and the record; a member of a cohort is not handed over.
//! - `open_intents(prefix)`, `explain(id)`: the agency's open intents through its state query (the contract), and
//!   each one's basis from the kernel (ANIMUS keeps it; its state query does not carry it).
//! - `set_promotion_callback(answer, event_types)`: when the world commits an event of a registered type, "who
//!   becomes an actor" goes to the host's answer with the event and the candidate individuals as data, before the
//!   agency is shown the event. Default: nobody. Each answer is created through `agent.create` and registered as an
//!   actor. A host question with a fixed-order default from the project's declarations (D4-1): no rule in any engine.
//!   A promoted actor's registrations (its decision controller and its world entity with the composition, its
//!   decision authority with the world) that are refused are listed under `promotion_problems` in the report of the
//!   tick that promoted it (`{actor, entity, call, code, message}`); the key is absent when there are none.
//! - `action_bindings()`, `set_action_route(route)`, `actors()`: the action definitions in the symbol file that name
//!   the world action carrying them out (`performs`, D6), and the identity map (`bindings`: actor -> world entity).
//!   With the route `performs`, an actor's action reaches the world as that world action, its parameters the
//!   definition's mapping filled (`performs {command, params}`, SCRIBE cf3e71f: `{name}` is the intent's parameter,
//!   `$actor`/`{actor}` the acting actor's world entity, `$account` its account, other text as written) and its
//!   `actor_ref` that entity; a mapping that names a parameter the intent lacks refuses the intent (`refused` in the
//!   tick report, FAILED / INVALID_SCHEMA to the agency, nothing sent). A definition that names the command alone
//!   (a `performs` string, a file written before cf3e71f) is still accepted: the action is routed under that name with
//!   the intent's parameters and actor as they are (D4-2: the mapping and the identity are data in the symbol file now).
//!
//! - `register_decision_provider(name, provider)`, `register_oracle_provider(name)` (feature `oracle`),
//!   `decision_providers()`: the choosing of the subjects a decision profile binds, filled by the host's own provider
//!   or by ORACLE's algorithms behind ANIMUS's decision-provider trait (ANIMUS addendum A6.1; D9). Optional: with
//!   none registered every subject decides as before.
//! - `suspend_part(part)`, `resume_part(part)`, `suspended_parts()`: a part that failed (the agency, the narrative)
//!   is held out of the ticks while the others go on, and takes part again from where it stood (NEXUS §20, I-23).
//!   Every tick report says under `ran` whether the agency and the narrative took part and which world events the
//!   agency was shown; `world_events` carries each committed event once, whether or not the agency was shown it yet.
//!   A tick whose world fails does not commit: the error says what became of the intents the world had taken
//!   (`cancelled`), and the same tick is stepped again.
//! - Multi-rate scheduling (NEXUS §11; BA-CAR-001 NX-02). The session's clock (`slots.clock`) is the composition's
//!   registered clock owner: `step_tick` authorizes a tick in its name, and `step_tick_as(caller, ..)` in any other
//!   name is refused. `set_schedule(part, every_n_ticks, offset)` gives the agency or the narrative its interval (the
//!   world advances with every tick); `set_wake_policy(part, event_types)` names the committed world events that
//!   require a part's evaluation at the next tick, ahead of its interval, and `wake(part, reason)` is the host's own;
//!   the report says under `ran.<part>.woken_by` what woke a part. `advance_to(target, budget)` runs every logical
//!   tick up to `target` and returns one report a tick, so the authoritative results do not depend on how many ticks
//!   a host frame covers; `submit_at(tick, command)` is a host command due at a logical tick, handed to the world
//!   when the clock authorizes that tick. (What the host answers between frames, an outcome it reports or a task it
//!   completes, is an input of the tick after the frame: hosts whose frames differ give equivalent inputs when they
//!   give them for the same logical ticks.) The intervals, the policy and the commands waiting are in the save; the
//!   wakes owed are the composition's (`Composition::wake`), kept through a tick that fails and in its checkpoint, a
//!   component of the save, and the session keeps no copy of them.
//! - Recording, replay and first divergence (NEXUS §19, I-18; BA-CAR-001 NX-03, SC-04.T2; `session/recording.rs`).
//!   The record is NEXUS's `RunRecord`, the one record there is: `start_recording()` begins it at this frontier
//!   (`Composition::begin_run_with`, the seed as its random state) and saves the session as the frontier a replay
//!   loads; from then on every call the host makes that changes the session goes into it with
//!   `Composition::input_recorded` (its arguments, its result, the world's and the agency's hashes after it; the
//!   session's `submit` under `submit_command`, since the record keeps `submit` for the composition's own input), and
//!   every step with `Composition::step_tick_recorded` (caller, target, budget, the scheduling, how it ended, NEXUS's
//!   `TickRecord`, the canonical hashes of the world, the agency and the coordinator). Beside each step the session
//!   keeps only its own observations: the narrative's hash, the content of the events each journal gained, the world's
//!   answers to its commands, what each part was shown, and the answers the host's own code gave inside the step (the
//!   chooser's, the promotion callback's, each decision provider's). `export_recording()` gives the record as data
//!   (`RECORDING_FORMAT`, version 2); a save carries it, and a loaded session goes on recording.
//!   `Session::replay_recording(dir, world_id, recording, host_world)` loads a fresh session from the export and the
//!   starting save and replays the run on its own composition with NEXUS's replay (`Composition::replay_begin`,
//!   `Replay::host_input`, `Replay::step`, `Replay::finish`), the host's inputs given again by calling the session as
//!   the host did and its code's answers given from the record, so no host code and no decision library is called; it
//!   reports the first divergence as NEXUS's `Divergence`, with the host's own differing event and the input it came
//!   from. `Session::compare_recordings(a, b)` compares two records as data and reports their first differing input
//!   and their first differing state transition and causal event: the call SCRIBE's inspector uses.
//!
//! Also: the composition delivers at B4 the final receipt of an intent the world queued at B3 (NEXUS §12.2; nexus
//! cf00703). After each tick the session also asks the world for the status of each intent it queued at B3 that was
//! not finally answered at submit: one the world has answered since is applied to the agency now, ahead of the B4
//! that follows, and goes into the outcome telemetry at the tick the world answered.

use nexus::ownership::{Authority, Grant, Slots};
use nexus::{Checkpoint, ComponentCheckpoint, CoordinatedCheckpoint, DecisionCollector, ErrorCode, Frontier, NarrativeRunner, NexusError, Observer, Provider, Receipt, Result, ServiceDescriptor, Tick, TickReport, Value};
#[cfg(feature = "animus")]
use nexus::Status;
#[cfg(feature = "omen")]
use nexus::contract::INPUT_RECORD_TASK_RESULT;
use std::collections::BTreeMap;


mod history;
mod migration;
mod outcomes;
mod recording;
pub use recording::RECORDING_FORMAT;
mod representation;

/// The host's name as an issuer of commands.
pub const HOST_ISSUER: &str = "host:game";
/// The host owns the clock (NEXUS §11): it calls `step_tick`.
pub const CLOCK: &str = "host:clock";
/// The work budget of one step when the host names none.
pub const DEFAULT_BUDGET: i64 = 1000;
pub const SAVE_FORMAT: &str = "blackaxiom.session_save";

/// Configurable operational queue and telemetry retention limits for a [`Session`] (NEXUS §20; I-20;
/// SYS-R04.T4, SYS-R02.T5). Excess queued inputs are rejected with `WORK_LIMIT_REACHED` without silent drop, and
/// retained telemetry keeps the newest `max_retained_outcomes` records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionLimits {
    pub max_due_commands: usize,
    pub max_host_commands: usize,
    pub max_retained_outcomes: usize,
}

impl Default for SessionLimits {
    fn default() -> Self {
        SessionLimits {
            max_due_commands: 4096,
            max_host_commands: 4096,
            max_retained_outcomes: 4096,
        }
    }
}

impl SessionLimits {
    pub fn validate(&self) -> Result<()> {
        if self.max_due_commands == 0 || self.max_host_commands == 0 || self.max_retained_outcomes == 0 {
            return Err(bad("session limits (max_due_commands, max_host_commands, max_retained_outcomes) must be positive"));
        }
        Ok(())
    }

    pub fn to_value(&self) -> Value {
        Value::map([
            ("max_due_commands", (self.max_due_commands as i64).into()),
            ("max_host_commands", (self.max_host_commands as i64).into()),
            ("max_retained_outcomes", (self.max_retained_outcomes as i64).into()),
        ])
    }

    pub fn from_value(v: &Value) -> Result<Self> {
        let map = v.as_map().ok_or_else(|| bad("session limits must be an object"))?;
        let req_pos = |k: &str| -> Result<usize> {
            match map.get(k) {
                Some(Value::Int(n)) if *n > 0 => usize::try_from(*n).map_err(|_| bad(format!("session limit `{k}` out of range"))),
                _ => Err(bad(format!("session limit `{k}` must be a positive integer"))),
            }
        };
        Ok(SessionLimits {
            max_due_commands: req_pos("max_due_commands")?,
            max_host_commands: req_pos("max_host_commands")?,
            max_retained_outcomes: req_pos("max_retained_outcomes")?,
        })
    }
}

fn bad(message: impl Into<String>) -> NexusError {
    NexusError::new(ErrorCode::InvalidSchema, message)
}

struct ParsedCommand {
    id: Option<String>,
    action_type: String,
    actor: Option<String>,
    effective_tick: Option<Tick>,
    execution_epoch: Option<u64>,
    expected_revisions: BTreeMap<String, String>,
    parameters: Value,
    correlation_id: Option<String>,
    causation_refs: Vec<String>,
}

fn parse_expected_revisions(raw: Option<&Value>) -> Result<BTreeMap<String, String>> {
    match raw {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(Value::Map(m)) => {
            let mut out = BTreeMap::new();
            for (k, v) in m {
                if k.is_empty() {
                    return Err(bad("expected_revisions keys must be non-empty strings"));
                }
                let rev = v
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| bad(format!("expected_revisions.{k} must be a non-empty string")))?;
                out.insert(k.to_string(), rev.to_string());
            }
            Ok(out)
        }
        Some(_) => Err(bad("expected_revisions must be an object mapping authority ids to revision strings")),
    }
}

/// Strictly parses and validates a host command object before any state (`next_op`, `due_commands`, world) is
/// touched (GEN-05, SYS-R04.T1; NEXUS §9). Never coerces malformed `actor`, `execution_epoch`, `effective_tick`,
/// `expected_revisions`, or `id` to `None`.
fn parse_host_command(command: &Value) -> Result<ParsedCommand> {
    let Some(map) = command.as_map() else {
        return Err(bad("a command must be a JSON object"));
    };
    let ty_a = match map.get("type") {
        None | Some(Value::Null) => None,
        Some(Value::Str(s)) if !s.is_empty() => Some(s.as_str()),
        Some(_) => return Err(bad("command `type` must be a non-empty string")),
    };
    let ty_b = match map.get("action_type") {
        None | Some(Value::Null) => None,
        Some(Value::Str(s)) if !s.is_empty() => Some(s.as_str()),
        Some(_) => return Err(bad("command `action_type` must be a non-empty string")),
    };
    let action_type = match (ty_a, ty_b) {
        (Some(a), Some(b)) if a != b => return Err(bad("command carries conflicting `type` and `action_type`")),
        (Some(a), _) => a.to_string(),
        (None, Some(b)) => b.to_string(),
        (None, None) => return Err(bad("a command needs a non-empty `type`")),
    };
    let id = match map.get("id") {
        None | Some(Value::Null) => None,
        Some(Value::Str(s)) if !s.is_empty() => Some(s.to_string()),
        Some(_) => return Err(bad("command `id` must be a non-empty string")),
    };
    let actor = match map.get("actor") {
        None | Some(Value::Null) => None,
        Some(Value::Str(s)) if !s.is_empty() => Some(s.to_string()),
        Some(_) => return Err(bad("command `actor` must be a non-empty string")),
    };
    let effective_tick = match map.get("effective_tick") {
        None | Some(Value::Null) => None,
        Some(Value::Int(t)) => Some(*t),
        Some(_) => return Err(bad("command `effective_tick` must be an integer")),
    };
    let execution_epoch = match map.get("execution_epoch") {
        None | Some(Value::Null) => None,
        Some(Value::Int(e)) => Some(u64::try_from(*e).map_err(|_| bad("command `execution_epoch` must be a non-negative integer"))?),
        Some(_) => return Err(bad("command `execution_epoch` must be a non-negative integer")),
    };
    let expected_revisions = parse_expected_revisions(map.get("expected_revisions"))?;
    let parameters = match map.get("params").or_else(|| map.get("parameters")) {
        None | Some(Value::Null) => Value::Map(Default::default()),
        Some(Value::Map(m)) => Value::Map(m.clone()),
        Some(_) => return Err(bad("command `params` must be an object")),
    };
    let correlation_id = match map.get("correlation_id") {
        None | Some(Value::Null) => None,
        Some(Value::Str(s)) if !s.is_empty() => Some(s.to_string()),
        Some(_) => return Err(bad("command `correlation_id` must be a non-empty string")),
    };
    let causation_refs = match map.get("causation_refs") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::List(l)) => l
            .iter()
            .map(|x| x.as_str().filter(|s| !s.is_empty()).map(str::to_string).ok_or_else(|| bad("command `causation_refs` must be a list of non-empty strings")))
            .collect::<Result<Vec<_>>>()?,
        Some(_) => return Err(bad("command `causation_refs` must be a list of non-empty strings")),
    };
    Ok(ParsedCommand {
        id,
        action_type,
        actor,
        effective_tick,
        execution_epoch,
        expected_revisions,
        parameters,
        correlation_id,
        causation_refs,
    })
}

/// Strictly parses and validates `save["dispatched"]` before any component is restored (NEXUS §18, NX-03.T3):
/// missing/empty `action_type`, missing/malformed fields, duplicate intent ids, negative epochs, or non-bool
/// `lease_fenced` fail closed atomically with `InvalidSchema` so a save cannot fail open on load or commit an
/// unverified queued operation.
fn parse_dispatched(block: &Value) -> Result<BTreeMap<String, Dispatched>> {
    let Some(raw) = block.get("dispatched") else {
        return Ok(BTreeMap::new());
    };
    let Some(list) = raw.as_list() else {
        return Err(bad("save field `dispatched` must be a list (NEXUS 18)"));
    };
    let mut out = BTreeMap::new();
    for (idx, item) in list.iter().enumerate() {
        let Some(m) = item.as_map() else {
            return Err(bad(format!("save field `dispatched[{idx}]` must be an object (NEXUS 18)")));
        };
        let req_str = |key: &str| -> Result<String> {
            match m.get(key) {
                Some(Value::Str(s)) if !s.is_empty() => Ok(s.to_string()),
                Some(Value::Str(_)) | None | Some(Value::Null) => Err(bad(format!(
                    "INCOMPLETE_SAVE: dispatched[{idx}] lacks non-empty `{key}` (NEXUS 18)"
                ))),
                Some(_) => Err(bad(format!("dispatched[{idx}].{key} must be a string (NEXUS 18)"))),
            }
        };
        let intent = req_str("intent")?;
        let actor = req_str("actor")?;
        let executor = req_str("executor")?;
        let epoch = match m.get("epoch") {
            Some(Value::Int(e)) => u64::try_from(*e)
                .map_err(|_| bad(format!("dispatched[{idx}].epoch must be a non-negative integer (NEXUS 18)")))?,
            _ => return Err(bad(format!("dispatched[{idx}].epoch must be a non-negative integer (NEXUS 18)"))),
        };
        let action_type = req_str("action_type")?;
        let lease_fenced = match m.get("lease_fenced") {
            None => true,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad(format!("dispatched[{idx}].lease_fenced must be a boolean (NEXUS 18)"))),
        };
        if out.contains_key(&intent) {
            return Err(bad(format!("duplicate dispatched entry for intent {intent} (NEXUS 18)")));
        }
        out.insert(intent, Dispatched { actor, executor, epoch, action_type, lease_fenced });
    }
    Ok(out)
}

/// An id with a null value points into the normal delivery queue. Only the answers that outlive
/// that queue need their own checkpoint payload. Validate the index before restoring any slot.
#[cfg(feature = "animus")]
fn parse_forwarded_intents(block: &Value, held: &[Value], commands: &[(String, Value)]) -> Result<Option<BTreeMap<String, Value>>> {
    let Some(raw) = block.get("forwarded_intents") else { return Ok(None) };
    let entries = raw.as_map().ok_or_else(|| bad("save field `forwarded_intents` must be an object"))?;
    let ids = held.iter().filter_map(|h| h.get("id").and_then(Value::as_str)).collect::<std::collections::BTreeSet<_>>();
    let queued = commands.iter().map(|(id, r)| (id.as_str(), r)).collect::<BTreeMap<_, _>>();
    if let Some(id) = queued.keys().find(|&&id| ids.contains(id) && !entries.contains_key(id)) {
        return Err(bad(format!("missing forwarded intent {id} for a queued held command")));
    }
    let mut out = BTreeMap::new();
    for (key, answer) in entries {
        let id = key.as_str();
        if !ids.contains(id) {
            return Err(bad(format!("forwarded intent {id} is not held by the host")));
        }
        let receipt = match answer {
            Value::Null => *queued.get(id).ok_or_else(|| bad(format!("missing queued receipt for forwarded intent {id}")))?,
            _ => answer,
        };
        let parsed = Receipt::from_value(receipt)?;
        let pending = *answer == Value::Null;
        if parsed.operation_id != id || parsed.status.is_terminal() == pending || queued.get(id).is_some_and(|r| *r != receipt) {
            return Err(bad(format!("inconsistent receipt for forwarded intent {id}")));
        }
        out.insert(id.to_string(), receipt.clone());
    }
    Ok(Some(out))
}

/// The engines this library was built with (the cargo features), for a script to show.
pub fn features() -> Vec<&'static str> {
    #[allow(unused_mut)]
    let mut v = Vec::new();
    #[cfg(feature = "edict")]
    v.push("edict");
    #[cfg(feature = "animus")]
    v.push("animus");
    #[cfg(feature = "omen")]
    v.push("omen");
    #[cfg(feature = "oracle")]
    v.push("oracle");
    v
}

// ------------------------------------------------------------------------------------------------------- the slots

pub(crate) enum WorldKind {
    #[cfg(feature = "edict")]
    Edict(edict::World),
    Host(Box<dyn HostWorld>),
}

/// What the host's own world must be to fill the world slot: the contract's `Provider` with `Advance` and
/// `Checkpoint` (NEXUS §6, §11, §18), so the composition drives it like any engine. The Godot host's `HostWorld`
/// (a GDScript node) is one; a game's own Rust world may be another.
pub trait HostWorld: Provider + nexus::Advance + Checkpoint {}

/// The world slot. The composition's read cursor is its own, and since nexus 5d8ed8d it is in the composition's
/// checkpoint (NEXUS §18), a component of the save (`Composition::checkpoint`). The session keeps its own count of
/// the cursor the agency has been shown up to (`world_cursor`, from the events delivered at B4): for a legacy save
/// made before the coordinator component stood, `resume` advances the fresh composition's reads from that cursor until
/// the first coordinated tick after the restore has run (when the coordinator component is restored, `resume` stays
/// `None` so slower multi-rate consumers such as OMEN can still read from their own earlier cursor). The host's own
/// `events()` reads are never resumed.
pub(crate) struct WorldSlot {
    kind: WorldKind,
    resume: std::cell::Cell<Option<u64>>,
    timeout: std::rc::Rc<std::cell::Cell<Option<std::time::Duration>>>,
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_string()
    }
}

fn isolate_host_call<T>(op: &str, timeout: Option<std::time::Duration>, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let started = timeout.map(|_| std::time::Instant::now());
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Err(payload) => Err(NexusError::new(
            ErrorCode::ProviderUnavailable,
            format!("host world panicked in {op}: {}", panic_message(payload)),
        )),
        Ok(res) => {
            if let (Some(limit), Some(started)) = (timeout, started) {
                let elapsed = started.elapsed();
                if elapsed > limit {
                    return Err(NexusError::new(
                        ErrorCode::ProviderUnavailable,
                        format!("host world timed out in {op} after {}ms (limit {}ms)", elapsed.as_millis(), limit.as_millis()),
                    ));
                }
            }
            res
        }
    }
}

impl Provider for WorldSlot {
    fn join_wire(&mut self, wire: &nexus::Wire) {
        match &mut self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::join_wire(w, wire),
            // A game's own world is told too; one that keeps no labels leaves the default, which does nothing.
            WorldKind::Host(w) => {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Provider::join_wire(&mut **w, wire)));
            }
        }
    }
    fn describe(&self) -> ServiceDescriptor {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::describe(w),
            WorldKind::Host(w) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Provider::describe(&**w)))
                .unwrap_or_else(|_| ServiceDescriptor::new("host:panicked", "host_world", "0.0.0")),
        }
    }
    fn get_frontier(&self, scope: &str) -> Result<nexus::Frontier> {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::get_frontier(w, scope),
            WorldKind::Host(w) => isolate_host_call("get_frontier", self.timeout.get(), || Provider::get_frontier(&**w, scope)),
        }
    }
    fn query_at(&self, frontier: Option<&nexus::Frontier>, query: &Value, observer: &Observer) -> Result<nexus::provider::ProjectionPage> {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::query_at(w, frontier, query, observer),
            WorldKind::Host(w) => isolate_host_call("query_at", self.timeout.get(), || Provider::query_at(&**w, frontier, query, observer)),
        }
    }
    fn read_events(&self, scope: &str, after: nexus::Cursor, through: Option<nexus::Cursor>, filter: &nexus::EventFilter, observer: &Observer, limit: usize) -> Result<nexus::provider::EventPage> {
        let after = self.resume.get().map_or(after, |r| r.max(after));
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::read_events(w, scope, after, through, filter, observer, limit),
            WorldKind::Host(w) => isolate_host_call("read_events", self.timeout.get(), || Provider::read_events(&**w, scope, after, through, filter, observer, limit)),
        }
    }
    fn entity_hooks(&self, after: Option<nexus::HookCursor>, at: Option<&nexus::Frontier>, observer: &Observer, labels: &nexus::Labels) -> Option<nexus::EntityHooks> {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => w.entity_hooks(after, at, observer, labels),
            WorldKind::Host(w) => isolate_host_call("entity_hooks", self.timeout.get(), || Ok(w.entity_hooks(after, at, observer, labels))).ok().flatten(),
        }
    }
    fn relation_hooks(&self, after: Option<nexus::HookCursor>, at: Option<&nexus::Frontier>, observer: &Observer, labels: &nexus::Labels) -> Option<nexus::RelationHooks> {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => w.relation_hooks(after, at, observer, labels),
            WorldKind::Host(w) => isolate_host_call("relation_hooks", self.timeout.get(), || Ok(w.relation_hooks(after, at, observer, labels))).ok().flatten(),
        }
    }
    fn entity_is(&self, entity_id: &str, entity_type: &str, at: Option<&nexus::Frontier>, observer: &Observer) -> Option<bool> {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => w.entity_is(entity_id, entity_type, at, observer),
            WorldKind::Host(w) => isolate_host_call("entity_is", self.timeout.get(), || Ok(w.entity_is(entity_id, entity_type, at, observer))).ok().flatten(),
        }
    }
    fn read_typed(&self, scope: &str, after: nexus::Cursor, through: Option<nexus::Cursor>, filter: &nexus::EventFilter, observer: &Observer, limit: usize, wire: &nexus::Wire) -> Result<nexus::provider::TypedPage> {
        let after = self.resume.get().map_or(after, |r| r.max(after));
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => w.read_typed(scope, after, through, filter, observer, limit, wire),
            WorldKind::Host(w) => isolate_host_call("read_events", self.timeout.get(), || w.read_typed(scope, after, through, filter, observer, limit, wire)),
        }
    }
    fn submit_typed(&mut self, intent: &nexus::TypedIntent, wire: &nexus::Wire) -> Result<Receipt> {
        let timeout = self.timeout.get();
        match &mut self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => w.submit_typed(intent, wire),
            WorldKind::Host(w) => isolate_host_call("submit", timeout, || w.submit_typed(intent, wire)),
        }
    }
    fn validate(&self, intent: &nexus::Intent) -> Result<nexus::provider::ValidationResult> {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::validate(w, intent),
            WorldKind::Host(w) => isolate_host_call("validate", self.timeout.get(), || Provider::validate(&**w, intent)),
        }
    }
    fn submit(&mut self, intent: &nexus::Intent) -> Result<Receipt> {
        let timeout = self.timeout.get();
        match &mut self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::submit(w, intent),
            WorldKind::Host(w) => isolate_host_call("submit", timeout, || Provider::submit(&mut **w, intent)),
        }
    }
    fn status(&self, operation_id: &str) -> Result<Receipt> {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::status(w, operation_id),
            WorldKind::Host(w) => isolate_host_call("status", self.timeout.get(), || Provider::status(&**w, operation_id)),
        }
    }
    fn cancel(&mut self, operation_id: &str, reason: &str) -> Result<Receipt> {
        let timeout = self.timeout.get();
        match &mut self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Provider::cancel(w, operation_id, reason),
            WorldKind::Host(w) => isolate_host_call("cancel", timeout, || Provider::cancel(&mut **w, operation_id, reason)),
        }
    }
}

impl nexus::Advance for WorldSlot {
    fn advance_to(&mut self, target: Tick, budget: usize) -> Result<nexus::Frontier> {
        let timeout = self.timeout.get();
        match &mut self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => nexus::Advance::advance_to(w, target, budget),
            WorldKind::Host(w) => isolate_host_call("advance_to", timeout, || nexus::Advance::advance_to(&mut **w, target, budget)),
        }
    }
}

impl Checkpoint for WorldSlot {
    fn state_hash(&self) -> String {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Checkpoint::state_hash(w),
            WorldKind::Host(w) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Checkpoint::state_hash(&**w))).unwrap_or_default(),
        }
    }
    fn export_checkpoint(&self) -> Result<Value> {
        match &self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Checkpoint::export_checkpoint(w),
            WorldKind::Host(w) => isolate_host_call("export_checkpoint", self.timeout.get(), || Checkpoint::export_checkpoint(&**w)),
        }
    }
    fn restore_checkpoint(&mut self, checkpoint: &Value) -> Result<()> {
        let timeout = self.timeout.get();
        match &mut self.kind {
            #[cfg(feature = "edict")]
            WorldKind::Edict(w) => Checkpoint::restore_checkpoint(w, checkpoint),
            WorldKind::Host(w) => isolate_host_call("restore_checkpoint", timeout, || Checkpoint::restore_checkpoint(&mut **w, checkpoint)),
        }
    }
}

/// How an actor's action reaches the world: as the action symbol itself (`actor`, the default: a host world may
/// take it, and EDICT refuses it), or as the world action its definition names (`performs`, D6).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActionRoute {
    Actor,
    Performs,
}

impl ActionRoute {
    fn as_str(self) -> &'static str {
        match self {
            ActionRoute::Actor => "actor",
            ActionRoute::Performs => "performs",
        }
    }
}

/// An actor action's `performs` as its definition in the symbol file carries it (D6): the world command, and (since
/// SCRIBE cf3e71f) the parameter mapping to fill (`{command, params}`, with a `placeholders` legend). A definition
/// written before that names the command alone (a string): the action is routed under that name with the intent's
/// parameters and actor as they are, and `params` is `None`.
#[derive(Clone, Debug)]
pub(crate) struct Performs {
    pub command: String,
    pub params: Option<Value>,
}


/// The agency slot: ANIMUS's kernel as the composition's decision collector, with what it last put to the world,
/// the decision requests a host chooser answered, the actors the host carries (claims), and the promotion question.
#[cfg(feature = "animus")]
pub(crate) struct Agency {
    pub kernel: animus::AnimusKernel,
    /// The intents the kernel returned at the last B2 that went to the world, in the order the composition
    /// submitted them at B3.
    pub last_intents: Vec<nexus::Intent>,
    /// Every decision request a host chooser has answered, as data, oldest first.
    pub decisions: std::rc::Rc<std::cell::RefCell<Vec<Value>>>,
    /// The route an actor's action takes to the world, and the symbol file's `performs` (action -> world command and
    /// its parameter mapping).
    pub route: ActionRoute,
    pub performs: BTreeMap<String, Performs>,
    /// The need each action lowers when it is carried out, and by how much (action -> need, amount).
    pub satisfies: BTreeMap<String, (String, i64)>,
    /// The intents of the last B2 the session refused (its action's mapping could not be filled), with the receipt the
    /// agency got as the outcome after the tick. None of them reaches the world.
    pub refused: Vec<Refused>,
    /// Actors whose actions the host carries out (actor -> executor). Their intents are held back from the world.
    pub claimed: BTreeMap<String, String>,
    /// Held intents not yet reported (intent id -> data for the host).
    pub host_intents: BTreeMap<nexus::Text, Value>,
    /// `(actor, routed_action_type)` pairs for which the actor's claiming host executor is authorised by
    /// `Composition::authorise_execution`, refreshed before each tick's B2 in `Session::step_tick_inner`.
    pub allowed_host_ops: std::collections::BTreeSet<(String, String)>,
    /// Snapshot of `host_intents` captured before B2 inserts provisional held intents so `abort_decisions` rolls back
    /// provisional held intents atomically if B3 fails (NEXUS §11, I-08).
    pub pending_host_intents: Option<BTreeMap<nexus::Text, Value>>,
    /// The promotion question's callback, with the event types it is asked about and every question asked.
    pub promotion: Option<Promotion>,
    /// Actors promoted at the last B4: (actor, individual, event id). The session registers them after the tick.
    pub promoted: Vec<(String, String, String)>,
    /// `core:set_belief` commands for what the actors promoted by the declarations start knowing; the session submits
    /// them right after the tick (the world owns beliefs).
    pub promotion_beliefs: Vec<Value>,
    /// The epoch of each actor's decision lease as the world granted it at the registration (ED-A020), keyed by actor:
    /// the fence the world puts on the actor's intents.
    pub decision_epochs: BTreeMap<String, u64>,
    /// The decision providers the host registered with the kernel through the session, by name, with their kind:
    /// `oracle` (the host library's ORACLE adapter, registered again on a load) or `host` (the host's own code,
    /// which the host registers again). The kernel does not save a provider.
    pub decision_providers: BTreeMap<String, String>,
    /// Whether the composition asked the agency at this tick's B2: it is not asked while its scope is suspended
    /// (NEXUS §20; I-23) or its schedule says it is not due (NEXUS §11). Set by `collect_decisions`.
    pub collected: bool,
    /// The sequences of the world events the composition handed the agency at this tick's B4, in order.
    pub shown: Vec<u64>,
}

/// The kind of a decision provider the session can build itself: the ORACLE adapter.
pub const PROVIDER_KIND_ORACLE: &str = "oracle";
/// The kind of a decision provider that is the host's own code.
pub const PROVIDER_KIND_HOST: &str = "host";

/// An intent the session refused at B2: its action's mapping named a parameter the intent lacks.
#[cfg(feature = "animus")]
#[derive(Clone)]
pub(crate) struct Refused {
    pub intent: nexus::Intent,
    /// The world command the action's definition names.
    pub performs: String,
    /// What the agency got as the outcome: FAILED, INVALID_SCHEMA, the parameter named in the message.
    pub receipt: Receipt,
    /// Whether the agency took the receipt.
    pub applied: bool,
}

#[cfg(feature = "animus")]
impl Refused {
    fn to_value(&self) -> Value {
        Value::map([
            ("intent", self.intent.to_value()),
            ("performs", self.performs.as_str().into()),
            ("receipt", self.receipt.to_value()),
            ("applied", self.applied.into()),
        ])
    }

    fn from_value(v: &Value) -> Result<Self> {
        let m = v.as_map().ok_or_else(|| bad("save field `agency_refused` entry must be an object (NEXUS 18)"))?;
        let intent = nexus::Intent::from_value(m.get("intent").ok_or_else(|| bad("agency_refused entry lacks `intent` (NEXUS 18)"))?)?;
        let performs = m
            .get("performs")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| bad("agency_refused entry lacks non-empty string `performs` (NEXUS 18)"))?
            .to_string();
        let receipt = Receipt::from_value(m.get("receipt").ok_or_else(|| bad("agency_refused entry lacks `receipt` (NEXUS 18)"))?)?;
        let applied = m
            .get("applied")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad("agency_refused entry lacks boolean `applied` (NEXUS 18)"))?;
        Ok(Refused { intent, performs, receipt, applied })
    }
}

/// What a promotion declaration does when it already keeps its cap of actors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenFull {
    /// The individual stays an ordinary world individual.
    Refuse,
    /// The declaration's longest-standing actor is retired to make room: the host's own to answer.
    RetireOldest,
}

impl WhenFull {
    pub fn parse(s: &str) -> Option<WhenFull> {
        match s {
            "refuse" => Some(WhenFull::Refuse),
            "retire_oldest" => Some(WhenFull::RetireOldest),
            _ => None,
        }
    }
}

/// A project's promotion declaration, as data: on `event_type`, the individuals named by `individual` (`$subject`, the
/// event's first subject; `$actor`; `$witnesses`, everyone the world recorded as present; or a payload path holding an
/// individual's id or a list of them) become actors of `archetype`, their ids `<agent_prefix>:<local id>`, at most
/// `cap` at once. The declaration says what exists and what may change; who applies it is the host: the session answers
/// its own question from the declarations in fixed order when the host sets no callback (Bill's ruling of 2026-12-04:
/// promotion is a host question with a fixed-order default).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromotionRule {
    pub id: String,
    pub event_type: String,
    pub individual: String,
    pub archetype: String,
    pub agent_prefix: Option<String>,
    pub capabilities: std::collections::BTreeSet<String>,
    /// The starting levels of the new actor's needs.
    pub needs: BTreeMap<String, i64>,
    /// Event visibility policies the new actor may read.
    pub policies: std::collections::BTreeSet<String>,
    /// What the actor starts knowing: `(subject, predicate, value)`, with `{individual}` the individual's id and
    /// `{name}` a field of the event's payload.
    pub beliefs: Vec<(String, String, Value)>,
    /// Most actors this declaration keeps at once; 0 is no limit.
    pub cap: usize,
    pub when_full: WhenFull,
}

impl PromotionRule {
    /// Reads a declaration as a project writes it. Names the declaration in every refusal.
    pub fn from_value(v: &Value) -> Result<PromotionRule> {
        let bad = |m: String| NexusError::new(ErrorCode::InvalidSchema, m);
        let text = |k: &str| v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string);
        let id = text("id").ok_or_else(|| bad("a promotion needs an id".into()))?;
        let set = |k: &str| -> std::collections::BTreeSet<String> { v.get(k).and_then(Value::as_list).map(|l| l.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default() };
        let beliefs = v
            .get("beliefs")
            .and_then(Value::as_list)
            .unwrap_or(&[])
            .iter()
            .map(|b| {
                let part = |k: &str| b.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string).ok_or_else(|| bad(format!("promotion {id}: a belief needs a {k}")));
                Ok((part("subject")?, part("predicate")?, b.get("value").cloned().unwrap_or(Value::Bool(true))))
            })
            .collect::<Result<_>>()?;
        let event_type = text("event_type").ok_or_else(|| bad(format!("promotion {id} names no event type")))?;
        let archetype = text("archetype").ok_or_else(|| bad(format!("promotion {id} names no archetype")))?;
        let when_full = match v.get("when_full") {
            None | Some(Value::Null) => WhenFull::Refuse,
            Some(Value::Str(s)) => WhenFull::parse(s).ok_or_else(|| bad(format!("promotion {id}: when_full is refuse or retire_oldest, not {s:?}")))?,
            Some(_) => return Err(bad(format!("promotion {id}: when_full is refuse or retire_oldest"))),
        };
        Ok(PromotionRule {
            id,
            event_type,
            individual: text("individual").unwrap_or_else(|| "$subject".into()),
            archetype,
            agent_prefix: text("agent_prefix"),
            capabilities: set("capabilities"),
            needs: v.get("needs").and_then(Value::as_map).map(|m| m.iter().filter_map(|(k, x)| x.as_int().map(|i| (k.into(), i))).collect()).unwrap_or_default(),
            policies: set("policies"),
            beliefs,
            cap: v.get("cap").and_then(Value::as_int).unwrap_or(0).max(0) as usize,
            when_full,
        })
    }

    /// The actor's id for a world individual: the individual's id, or that id with its namespace replaced by the prefix
    /// (`individual:x` with prefix `agent` becomes `agent:x`).
    pub fn agent_id(&self, world_id: &str) -> String {
        match &self.agent_prefix {
            Some(p) => format!("{p}:{}", world_id.split_once(':').map_or(world_id, |(_, rest)| rest)),
            None => world_id.to_string(),
        }
    }

    /// The individuals the event names, in the order it names them.
    pub fn candidates(&self, e: &nexus::Event) -> Vec<String> {
        let ids = |v: Option<&Value>| -> Vec<String> {
            match v {
                Some(Value::Str(s)) => vec![s.to_string()],
                Some(Value::List(l)) => l.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                _ => Vec::new(),
            }
        };
        match self.individual.as_str() {
            "$subject" => e.subject_ids.first().cloned().into_iter().collect(),
            "$actor" => e.actor_id.clone().into_iter().collect(),
            "$witnesses" => ids(e.payload.get("witnesses")),
            path => ids(path.split('.').try_fold(&e.payload, |v, k| v.get(k))),
        }
    }
}

/// `{individual}` in a declaration's text is the individual's id and `{name}` a text field of the event's payload;
/// other text is kept as written.
fn fill_text(template: &str, individual: &str, payload: &Value) -> String {
    let mut out = template.replace("{individual}", individual);
    if let Value::Map(m) = payload {
        for (k, v) in m {
            if let Some(t) = v.as_str() {
                out = out.replace(&format!("{{{k}}}"), t);
            }
        }
    }
    out
}

#[cfg(feature = "animus")]
pub(crate) struct Promotion {
    /// The host's answer: an Array of `{individual, archetype?, agent_id?}` (or of individuals), or null for nobody.
    /// `None`: the declarations answer in fixed order (`rules`).
    pub answer: Option<Box<dyn FnMut(&Value) -> Result<Value>>>,
    /// The project's declarations, applied when the host sets no callback.
    pub rules: Vec<PromotionRule>,
    /// The actors each declaration keeps, oldest first (its cap).
    pub promoted_by: BTreeMap<String, Vec<String>>,
    pub event_types: std::collections::BTreeSet<String>,
    pub asked: std::rc::Rc<std::cell::RefCell<Vec<Value>>>,
    /// The declarations as the project wrote them (a recording keeps them: a save does not).
    pub declared: Vec<Value>,
    pub timeout: std::rc::Rc<std::cell::Cell<Option<std::time::Duration>>>,
}

#[cfg(feature = "animus")]
impl Agency {
    /// What a committed outcome of the intent `id` does to its actor: the need its action satisfies falls
    /// (`AnimusKernel` reads `satisfy_need` and `amount`). Nothing for an action that satisfies none. Every outcome the
    /// session gives the kernel takes its effects from here, so one that is delivered twice is the same both times.
    fn outcome_effects(&self, id: &str, committed: bool) -> Value {
        let satisfied = self.kernel.intents.get(id).filter(|_| committed).and_then(|i| self.satisfies.get(&i.action_type));
        match satisfied {
            Some((need, amount)) => Value::map([("satisfy_need", need.as_str().into()), ("amount", (*amount).into())]),
            None => Value::Map(BTreeMap::new().into()),
        }
    }

    /// The data the host gets for a held intent: the actor's action and its own parameters, the world command its
    /// definition names with the mapping filled (`params`; null when the definition names none), the actor's world
    /// entity, and the execution lease it is held under: the executor that carries it out and the lease's epoch,
    /// which the executor names when it carries the intent out and reports its outcome (NEXUS §13: "Include ...
    /// lease epoch"). After a hand-over they are the new executor's.
    #[allow(clippy::too_many_arguments)]
    fn host_intent_value(i: &nexus::Intent, actor: &str, actor_action: &str, performs: Option<&Performs>, params: &Value, own: &Value, entity: &str, executor: &str, epoch: u64, progress: i64) -> Value {
        Value::map([
            ("id", i.operation_id.as_str().into()),
            ("actor", actor.into()),
            ("action", actor_action.into()),
            ("performs", performs.map_or(Value::Null, |p| p.command.as_str().into())),
            ("params", params.clone()),
            ("entity", entity.into()),
            ("parameters", own.clone()),
            ("executor", executor.into()),
            ("epoch", (epoch as i64).into()),
            ("progress", progress.into()),
            // The lease the intent was given to the host under, which a hand-over does not change: an outcome reported
            // with no executor named (`report_outcome`) is taken only while the intent is still held under it.
            ("given_under", Value::map([("executor", executor.into()), ("epoch", (epoch as i64).into())])),
            ("state", "running".into()),
            ("requested_tick", i.effective_tick.unwrap_or(0).into()),
        ])
    }

    /// The acting actor's world entity, or the actor id itself when it has none.
    /// After a hand-over the actor's open intents are the new lease's (NEXUS §13: "Preserve entity identity,
    /// progress, resource claims, and operation ID"; the kernel moves them with the actor): what the host is shown of
    /// each held one names the executor and the epoch it is now held under.
    fn restamp_held(&mut self, actor: &str) {
        for (id, held) in self.host_intents.iter_mut() {
            if held.get("actor").and_then(Value::as_str) != Some(actor) {
                continue;
            }
            if let (Some(i), Value::Map(m)) = (self.kernel.intents.get(id.as_str()), held) {
                m.insert("executor".into(), i.executor_id.as_str().into());
                m.insert("epoch".into(), (i.execution_epoch as i64).into());
                m.insert("progress".into(), i.progress.into());
            }
        }
    }

    fn entity_of(&self, actor: &str) -> String {
        self.kernel.agents.get(actor).map_or_else(|| actor.to_string(), animus::AgentRecord::entity_id)
    }

    fn world_entity(world: &str, entity: &str) -> Result<nexus::RecordRef> {
        let id = nexus::QualifiedId::parse(entity)?;
        nexus::RecordRef::new(world, id.namespace(), id.local())
    }

    /// The default answer when the host sets no callback: the project's declarations, applied in fixed order. For each
    /// declaration on this event type, every individual it names becomes an actor of the declared archetype under
    /// `<prefix>:<local id>`, with the declared needs, until the declaration's cap is reached (`refuse`: the rest stay
    /// individuals; `retire_oldest` is the host's own to answer: the default stops there and says so). An individual
    /// that is already an actor, or whose actor id exists, is left alone. What the actor starts knowing is put to the
    /// world as its beliefs (the world owns them; nothing is copied into the kernel) by the session right after the
    /// tick, through `core:set_belief`. Whether an individual is active is the world's to say, and the world is not
    /// reachable while the agency is shown the tick's events: a host that needs that check answers the question itself.
    fn promote_by_rules(p: &mut Promotion, kernel: &mut animus::AnimusKernel, e: &nexus::Event, promoted: &mut Vec<(String, String, String)>, beliefs: &mut Vec<Value>) -> Result<()> {
        let rules: Vec<PromotionRule> = p.rules.iter().filter(|r| r.event_type == e.event_type).cloned().collect();
        if rules.is_empty() {
            return Ok(());
        }
        let candidates: Vec<Value> = rules.iter().flat_map(|r| r.candidates(e)).map(Value::from).collect();
        let mut created: Vec<Value> = Vec::new();
        let mut refused: Vec<Value> = Vec::new();
        let refusal = |individual: &str, code: &str, message: String| Value::map([("individual", individual.into()), ("code", code.into()), ("message", message.into())]);
        for rule in &rules {
            for individual in rule.candidates(e) {
                let entity = match Agency::world_entity(&e.source, &individual) {
                    Ok(x) => x,
                    Err(err) => {
                        refused.push(refusal(&individual, err.code.as_str(), err.message.clone()));
                        continue;
                    }
                };
                if kernel.agents.values().any(|a| a.world_entity.as_ref() == Some(&entity)) {
                    refused.push(refusal(&individual, "DUPLICATE_CONFLICT", "already an actor".into()));
                    continue;
                }
                let agent_id = rule.agent_id(&individual);
                if kernel.agents.contains_key(&agent_id) {
                    refused.push(refusal(&individual, "DUPLICATE_CONFLICT", "an actor with this id exists (a retired id is never reused)".into()));
                    continue;
                }
                if rule.cap > 0 && p.promoted_by.entry(rule.id.clone()).or_default().len() >= rule.cap {
                    match rule.when_full {
                        WhenFull::Refuse => refused.push(refusal(&individual, "CAP_REACHED", format!("{} keeps at most {} actors", rule.id, rule.cap))),
                        WhenFull::RetireOldest => {
                            refused.push(Value::map([("rule", rule.id.as_str().into()), ("code", "UNSUPPORTED".into()), ("message", "retire_oldest is the host's own to answer: no callback is set".into())]));
                            break;
                        }
                    }
                    continue;
                }
                let intent = nexus::Intent {
                    operation_id: format!("host:promote:{}:{agent_id}", e.event_id),
                    issuer_id: HOST_ISSUER.into(),
                    actor_ref: None,
                    action_type: animus::vocabulary::message::AGENT_CREATE.into(),
                    schema_version: 1,
                    effective_tick: None,
                    expected_revisions: Default::default(),
                    execution_epoch: None,
                    parameters: Value::map([
                        ("agent_id", agent_id.as_str().into()),
                        ("archetype", rule.archetype.as_str().into()),
                        ("needs", Value::Map(rule.needs.iter().map(|(k, v)| (k.into(), (*v as i64).into())).collect())),
                    ]),
                };
                match Provider::submit(kernel, &intent) {
                    Ok(r) if r.status == Status::Completed => {
                        kernel.agent_mut(&agent_id).expect("a completed agent.create registered the actor").world_entity = Some(entity.clone());
                        let holder = format!("{}:{}", entity.namespace, entity.local_id);
                        for (subject, predicate, value) in &rule.beliefs {
                            let value = match value {
                                Value::Str(t) => fill_text(t, &individual, &e.payload).into(),
                                other => other.clone(),
                            };
                            beliefs.push(Value::map([
                                ("id", format!("host:promote:{}:{agent_id}:{subject}.{predicate}", e.event_id).as_str().into()),
                                ("type", "core:set_belief".into()),
                                ("params", Value::map([
                                    ("holder", holder.as_str().into()),
                                    ("proposition", Value::map([("subject", fill_text(subject, &individual, &e.payload).as_str().into()), ("predicate", predicate.as_str().into()), ("value", value)])),
                                    ("confidence", 1000.into()),
                                    ("source", format!("promotion:{}", rule.id).as_str().into()),
                                    ("channel", "promotion".into()),
                                ])),
                            ]));
                        }
                        p.promoted_by.entry(rule.id.clone()).or_default().push(agent_id.clone());
                        promoted.push((agent_id.clone(), individual.clone(), e.event_id.clone()));
                        created.push(agent_id.as_str().into());
                    }
                    Ok(r) => refused.push(Value::map([("individual", individual.as_str().into()), ("agent_id", agent_id.as_str().into()), ("code", r.code.map_or(Value::Null, |c| c.as_str().into())), ("message", r.message.as_str().into())])),
                    Err(err) => refused.push(Value::map([("individual", individual.as_str().into()), ("agent_id", agent_id.as_str().into()), ("code", err.code.as_str().into()), ("message", err.message.as_str().into())])),
                }
            }
        }
        p.asked.borrow_mut().push(Value::map([
            ("event", e.to_value()),
            ("candidates", Value::List(candidates)),
            ("rules", Value::List(rules.iter().map(|r| r.id.as_str().into()).collect())),
            ("created", Value::List(created)),
            ("refused", Value::List(refused)),
        ]));
        Ok(())
    }

    /// Puts the promotion question for `e` to the callback and creates each actor it names through the contract.
    fn ask_promotion(p: &mut Promotion, kernel: &mut animus::AnimusKernel, e: &nexus::Event, promoted: &mut Vec<(String, String, String)>) -> Result<()> {
        let candidates: Vec<Value> = e
            .payload
            .get("witnesses")
            .and_then(Value::as_list)
            .map(|l| l.iter().filter_map(|w| w.as_str().map(Value::from)).collect())
            .unwrap_or_else(|| e.subject_ids.iter().map(|s| Value::from(s.as_str())).collect());
        let question = Value::map([
            ("event", e.to_value()),
            ("candidates", Value::List(candidates)),
        ]);
        let limit = p.timeout.get();
        let started = limit.map(|_| std::time::Instant::now());
        let called = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (p.answer.as_mut().expect("ask_promotion is called only when a callback is set"))(&question)
        }));
        let fault_entry = |fault: &str, msg: String| {
            let mut m = match question.clone() {
                Value::Map(m) => m,
                _ => unreachable!(),
            };
            m.insert("answer".into(), Value::Null);
            m.insert("created".into(), Value::List(Vec::new()));
            m.insert("refused".into(), Value::List(vec![Value::map([("code", "PROVIDER_UNAVAILABLE".into()), ("message", msg.into())])]));
            m.insert("fault".into(), fault.into());
            Value::Map(m)
        };
        let answer = match called {
            Err(payload) => {
                p.asked.borrow_mut().push(fault_entry("panic", format!("promotion callback panicked: {}", panic_message(payload))));
                return Ok(());
            }
            Ok(res) => {
                if let (Some(limit), Some(started)) = (limit, started) {
                    let elapsed = started.elapsed();
                    if elapsed > limit {
                        p.asked.borrow_mut().push(fault_entry(
                            "timeout",
                            format!("promotion callback timed out after {}ms (limit {}ms)", elapsed.as_millis(), limit.as_millis()),
                        ));
                        return Ok(());
                    }
                }
                res?
            }
        };
        let list = match &answer {
            Value::Null => Vec::new(),
            Value::List(l) => l.clone(),
            _ => return Err(bad("_who_becomes_an_actor answers an Array of {individual, archetype?, agent_id?}")),
        };
        let mut m = match question {
            Value::Map(m) => m,
            _ => unreachable!(),
        };
        let mut created: Vec<Value> = Vec::new();
        let mut refused = Vec::new();
        for who in list {
            let (individual, archetype, agent_id) = match &who {
                Value::Str(s) => (s.to_string(), "default".to_string(), default_agent_id(s)),
                Value::Map(d) => {
                    let Some(ind) = d.get("individual").and_then(Value::as_str) else {
                        refused.push(Value::map([("answer", who.clone()), ("code", "INVALID_SCHEMA".into()), ("message", "no individual".into())]));
                        continue;
                    };
                    (ind.to_string(), d.get("archetype").and_then(Value::as_str).unwrap_or("default").to_string(), d.get("agent_id").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| default_agent_id(ind)))
                }
                _ => {
                    refused.push(Value::map([("answer", who.clone()), ("code", "INVALID_SCHEMA".into()), ("message", "not an individual".into())]));
                    continue;
                }
            };
            let entity = match Self::world_entity(&e.source, &individual) {
                Ok(entity) => entity,
                Err(err) => {
                    refused.push(Value::map([("individual", individual.as_str().into()), ("code", err.code.as_str().into()), ("message", err.message.into())]));
                    continue;
                }
            };
            if kernel.agents.values().any(|actor| actor.world_entity.as_ref() == Some(&entity)) {
                refused.push(Value::map([("individual", individual.as_str().into()), ("code", "DUPLICATE_CONFLICT".into()), ("message", "already an actor".into())]));
                continue;
            }
            let intent = nexus::Intent {
                operation_id: format!("host:promote:{}:{agent_id}", e.event_id),
                issuer_id: HOST_ISSUER.into(),
                actor_ref: None,
                action_type: animus::vocabulary::message::AGENT_CREATE.into(),
                schema_version: 1,
                effective_tick: None,
                expected_revisions: Default::default(),
                execution_epoch: None,
                parameters: Value::map([("agent_id", agent_id.as_str().into()), ("archetype", archetype.as_str().into())]),
            };
            match Provider::submit(kernel, &intent) {
                Ok(r) if r.status == Status::Completed => {
                    created.push(agent_id.as_str().into());
                    promoted.push((agent_id.clone(), individual.clone(), e.event_id.clone()));
                    kernel.agent_mut(&agent_id).expect("completed agent.create registered the actor").world_entity = Some(entity);
                }
                Ok(r) => refused.push(Value::map([("individual", individual.as_str().into()), ("agent_id", agent_id.as_str().into()), ("code", r.code.map_or(Value::Null, |c| c.as_str().into())), ("message", r.message.as_str().into())])),
                Err(err) => refused.push(Value::map([("individual", individual.as_str().into()), ("agent_id", agent_id.as_str().into()), ("code", err.code.as_str().into()), ("message", err.message.as_str().into())])),
            }
        }
        m.insert("answer".into(), answer);
        m.insert("created".into(), Value::List(created));
        m.insert("refused".into(), Value::List(refused));
        p.asked.borrow_mut().push(Value::Map(m));
        Ok(())
    }
}

/// The actor id for a world individual when the host names none: `agent:<local id>`.
#[cfg(feature = "animus")]
fn default_agent_id(individual: &str) -> String {
    format!("agent:{}", individual.rsplit(':').next().unwrap_or(individual))
}

/// The choosing slot filled by the host (AGENTS.md rule 3; ANIMUS addendum AN-A002): the kernel's decision request
/// goes to the host's point as data, and its answer comes back: an index into the request's candidates, or a
/// decline. The host gets the candidates (in the reference order, with what the actor believes and remembers behind
/// each); it is given no formula. Every request and its answer are logged for the host to read (`decisions()`).
#[cfg(feature = "animus")]
struct LoggingPoint {
    inner: Box<dyn animus::decision::DecisionPoint>,
    log: std::rc::Rc<std::cell::RefCell<Vec<Value>>>,
    timeout: std::rc::Rc<std::cell::Cell<Option<std::time::Duration>>>,
}

#[cfg(feature = "animus")]
impl animus::decision::DecisionPoint for LoggingPoint {
    fn decide(&mut self, request: &animus::decision::DecisionRequest) -> animus::decision::DecisionAnswer {
        let data = request.to_value();
        let limit = self.timeout.get();
        let started = limit.map(|_| std::time::Instant::now());
        let fallback = || match request {
            animus::decision::DecisionRequest::Narrative { .. } => animus::decision::DecisionAnswer::Decline,
            other => other.default_answer(),
        };
        let (answer, fault): (animus::decision::DecisionAnswer, Option<(&'static str, String)>) =
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.inner.decide(request))) {
                Err(payload) => (fallback(), Some(("panic", format!("decision point panicked: {}", panic_message(payload))))),
                Ok(ans) => {
                    if let (Some(limit), Some(started)) = (limit, started) {
                        let elapsed = started.elapsed();
                        if elapsed > limit {
                            (
                                fallback(),
                                Some((
                                    "timeout",
                                    format!("decision point timed out after {}ms (limit {}ms)", elapsed.as_millis(), limit.as_millis()),
                                )),
                            )
                        } else {
                            (ans, None)
                        }
                    } else {
                        (ans, None)
                    }
                }
            };
        let mut entry = data.clone();
        if let Value::Map(m) = &mut entry {
            m.insert("answer".into(), match answer {
                animus::decision::DecisionAnswer::Choose(i) => (i as i64).into(),
                animus::decision::DecisionAnswer::Decline => Value::Int(-1),
            });
            if let Some((kind, msg)) = fault {
                m.insert("fault".into(), kind.into());
                m.insert("error".into(), msg.into());
            }
        }
        self.log.borrow_mut().push(entry);
        answer
    }
}

#[cfg(feature = "animus")]
impl Agency {
    fn promote_events(&mut self, events: &[nexus::Shared<nexus::Event>]) -> Result<()> {
        let mut promoted = std::mem::take(&mut self.promoted);
        if let Some(p) = self.promotion.as_mut() {
            let types = p.event_types.clone();
            let callback = p.answer.is_some();
            for e in events.iter().filter(|e| types.contains(&e.event_type)) {
                if callback {
                    Self::ask_promotion(p, &mut self.kernel, e, &mut promoted)?;
                } else {
                    Self::promote_by_rules(p, &mut self.kernel, e, &mut promoted, &mut self.promotion_beliefs)?;
                }
            }
        }
        self.promoted = promoted;
        Ok(())
    }
}

#[cfg(feature = "animus")]
impl DecisionCollector for Agency {
    fn observe_typed(&mut self, events: &[nexus::Shared<nexus::TypedEvent>], wire: &nexus::Wire) -> Result<()> {
        if self.promotion.is_some() {
            let text: Vec<_> = events.iter().map(|e| nexus::Shared::new(wire.text_event(e))).collect();
            self.promote_events(&text)?;
        }
        self.shown.extend(events.iter().map(|e| e.sequence));
        self.kernel.observe_typed(events, wire)
    }

    /// B2: each intent the kernel took is routed. Under `performs`, an action whose definition names a world command
    /// goes to the world as that command, its parameters the definition's mapping filled with the intent's parameters
    /// and the actor's world entity, under that entity as `actor_ref`. A mapping that names
    /// a parameter the intent lacks refuses the intent: a FAILED / INVALID_SCHEMA receipt is its
    /// outcome, applied to the agency after the tick, and nothing goes to the world. A claimed actor's action is held
    /// for the host only when `Composition::authorise_execution` authorises the claiming executor for
    /// `(actor, action_type)` (refreshed in `allowed_host_ops` before B2); otherwise it is forwarded to `to_world` so
    /// B3 commits an explicit agency-executor carve-out or refuses another holder's operation `NOT_AUTHORISED` with a
    /// receipt applied back to ANIMUS. `host_intents` is snapshotted into `pending_host_intents` before B2 inserts
    /// provisional held intents, cleared on `commit_decisions`, and restored on `abort_decisions` if B3 fails (NEXUS
    /// §11, I-08). The kernel's own requests to
    /// the world on the actor's behalf (its beliefs, goals, memberships and relationships: world commands, not one of
    /// the package's actions) are not held by the session: they go to the composition, and B3 decides. At B3 NEXUS lets
    /// a write through whoever carries the actor out when the vocabulary declares that its operation type writes only
    /// an agent's beliefs or goals (an action symbol's `authority`, declared to the composition at open; NEXUS 7:
    /// "Persistent beliefs and goals: PWSE, with authorized A-Life updates"). EDICT declares `core:set_belief` and
    /// `core:set_beliefs` as writing `agent.beliefs` and `core:set_goal` as writing `agent.goals` (edict 0186fd7), so a
    /// claimed actor's belief and goal writes are committed. The kernel's membership and relationship requests write
    /// `world.memberships` and `world.relationships`, which NEXUS does not count as the agency's decision state
    /// (`family::AGENCY_UPDATES` names beliefs and goals only). So, for an actor claimed by another executor, B3 judges
    /// them as actions and refuses them `NOT_AUTHORISED`, and the refusal is their outcome, applied to the agency. The
    /// same holds for any operation type the vocabulary gives no family (NEXUS fails closed). For an actor the agency
    /// carries out, they are committed as before. Each intent carries the epoch of the actor's decision lease at the
    /// world, which the world fences by.
    fn collect_decisions(&mut self, tx_id: &str, tick: Tick, world: &dyn Provider, observer: &Observer, budget: usize) -> Result<Vec<nexus::Intent>> {
        // Any B2 performs-refused intent from an earlier committed tick whose `commit_decisions` ran via
        // `owed_commits` at the start of this tick takes its FAILED outcome once before the new cycle clears `refused`.
        for r in std::mem::take(&mut self.refused) {
            if !r.applied {
                let _ = DecisionCollector::apply_outcome(&mut self.kernel, &r.receipt);
            }
        }
        let intents = animus::AnimusKernel::collect_decisions(&mut self.kernel, tx_id, tick, world, observer, budget)?;
        let mut to_world = Vec::new();
        self.collected = true;
        self.pending_host_intents = Some(self.host_intents.clone());
        for mut i in intents {
            let actor_action = i.action_type.clone();
            // Preserve tracing metadata (correlation_id and causation_refs from ANIMUS decision journal + basis beliefs)
            // across `performs` parameter rewriting so NEXUS records them on coordinator events and receipts while
            // stripping them via `without_tracing()` before submitting to the world (NEXUS §5, §10; NX-R01.T3).
            let trace_corr = i.correlation_id().ok().flatten().map(str::to_string).unwrap_or_else(|| i.operation_id.clone());
            let mut trace_causes = i.causation_refs().unwrap_or_default();
            if trace_causes.is_empty() {
                trace_causes = self.kernel.intent_cause_event_ids(&i.operation_id);
            }
            // The actor's own domain parameters (without reserved tracing keys), as the kernel dispatched them.
            let own = i.domain_parameters();
            let actor = i.actor_ref.clone().unwrap_or_default();
            let entity = self.entity_of(&actor);
            let mut performs: Option<&Performs> = None;
            let mut params = Value::Null;
            if self.route == ActionRoute::Performs {
                if let Some(p) = self.performs.get(&actor_action) {
                    let filled = match &p.params {
                        None => Ok(own.clone()),
                        Some(t) => fill(t, &own, &entity),
                    };
                    match filled {
                        Ok(f) => {
                            if p.params.is_some() {
                                i.parameters = f.clone();
                            } else {
                                i.parameters = own.clone();
                            }
                            i.action_type = p.command.clone();
                            i.actor_ref = Some(entity.clone());
                            params = f;
                            performs = Some(p);
                        }
                        Err(e) => {
                            let mut receipt = Receipt::new(&i.operation_id, Status::Failed);
                            receipt.code = Some(ErrorCode::InvalidSchema);
                            receipt.message = e.message.clone();
                            self.refused.push(Refused { intent: i, performs: p.command.clone(), receipt, applied: false });
                            continue;
                        }
                    }
                }
            }
            // The world fences an actor's intents by its decision lease (ED-A020: the issuer, and the epoch it granted at
            // the registration), not by the kernel's own execution epochs, which move with fidelity changes and
            // hand-overs: an intent to the world carries the registered epoch where the world issued one.
            if let Some(epoch) = self.decision_epochs.get(&actor) {
                i.execution_epoch = Some(*epoch);
            }
            let is_action = self.kernel.actions.iter().any(|a| a.id == actor_action);
            match self.claimed.get(&actor) {
                Some(executor) if is_action && self.allowed_host_ops.contains(&(actor.clone(), i.action_type.clone())) => {
                    // The lease the kernel dispatched it under: the claiming executor's, at its epoch.
                    let (epoch, progress) = self.kernel.intents.get(&i.operation_id).map_or((0, 0), |k| (k.execution_epoch, k.progress));
                    let v = Self::host_intent_value(&i, &actor, &actor_action, performs, &params, &own, &entity, executor, epoch, progress);
                    self.host_intents.insert(i.operation_id.into(), v);
                }
                _ => {
                    i = i.with_correlation(trace_corr);
                    if !trace_causes.is_empty() {
                        i = i.with_causation(trace_causes);
                    }
                    to_world.push(i);
                }
            }
        }
        self.last_intents = to_world.clone();
        Ok(to_world)
    }
    fn commit_decisions(&mut self, tx_id: &str) -> Result<()> {
        let r = animus::AnimusKernel::commit_decisions(&mut self.kernel, tx_id);
        if r.is_ok() {
            self.pending_host_intents = None;
        }
        r
    }
    /// B4 recovery on a true world `HISTORY_GAP` or `STALE_CURSOR` (NEXUS §10; I-15; INT-03.T4): forwards to
    /// `AnimusKernel::resynchronize` so the kernel rebuilds its cursor, beliefs, and plans from an observer-scoped
    /// world snapshot at `frontier` without disclosing hidden facts.
    fn resynchronize(&mut self, world: &dyn Provider, observer: &Observer, frontier: &Frontier) -> Result<()> {
        DecisionCollector::resynchronize(&mut self.kernel, world, observer, frontier)
    }
    fn abort_decisions(&mut self, tx_id: &str) -> Result<()> {
        let r = animus::AnimusKernel::abort_decisions(&mut self.kernel, tx_id);
        if let Some(prev) = self.pending_host_intents.take() {
            self.host_intents = prev;
        }
        self.refused.clear();
        self.last_intents.clear();
        r
    }
    /// B4: the promotion question first (so a new actor is shown the event that promoted it), then the events.
    fn observe_events(&mut self, events: &[nexus::Shared<nexus::Event>]) -> Result<()> {
        self.promote_events(events)?;
        self.shown.extend(events.iter().map(|e| e.sequence));
        animus::AnimusKernel::observe_events(&mut self.kernel, events)
    }
    fn apply_outcome(&mut self, receipt: &Receipt) -> Result<()> {
        let effects = self.outcome_effects(&receipt.operation_id, receipt.status == Status::Completed);
        let Some(intent) = self.kernel.intents.get(&receipt.operation_id).filter(|_| effects != Value::Map(BTreeMap::new().into())) else {
            return DecisionCollector::apply_outcome(&mut self.kernel, receipt);
        };
        let (executor, epoch) = (intent.executor_id.clone(), intent.execution_epoch);
        let outcome = animus::ActionOutcome {
            intent_id: receipt.operation_id.clone(),
            outcome_id: format!("{}:outcome", receipt.operation_id),
            status: animus::IntentStatus::Committed,
            completion_tick: 0,
            effects,
            event_refs: receipt.event_refs.clone(),
            reason_code: receipt.code.map(|c| c.as_str().to_string()).unwrap_or_default(),
        };
        self.kernel.apply_outcome_from(outcome, &executor, epoch).map(|_| ())
    }
    /// B6: a narrative motivation request naming an actor with no execution assignment goes to the actor's decision
    /// authority (NEXUS §14, AUTH-003, AUTH-004; ANIMUS addendum A3). Delegates to `AnimusKernel::narrative_request`,
    /// which puts `DecisionRequest::Narrative` to the host's decision point when installed (`Choose` accepts, `Decline`
    /// refuses `DECLINED`, unregistered actor refuses `UNKNOWN_ACTOR`) and refuses `NO_DECISION_HANDLER` otherwise.
    fn narrative_request(&mut self, req: &nexus::NarrativeRequest) -> Result<nexus::InterventionDecision> {
        DecisionCollector::narrative_request(&mut self.kernel, req)
    }
    /// World decision-lease authorization `(issuer_id, execution_epoch)` held by the agency for `actor_id` (named by
    /// agent id or registered world entity) when it accepts a narrative motivation request (NEXUS §9, §14; EDICT
    /// Addendum 01 ED-A020; OM-04.T2). Returns `None` for actors the world did not lease to the agency (e.g. unleased
    /// host worlds or unregistered names), failing closed on leased worlds.
    fn decision_authorization(&mut self, actor_id: &str) -> Option<(String, u64)> {
        let agent_id = self
            .kernel
            .agents
            .values()
            .find(|a| a.agent_id == actor_id || a.entity_id() == actor_id)
            .map(|a| a.agent_id.as_str())?;
        let epoch = *self.decision_epochs.get(agent_id)?;
        Some((Provider::describe(&self.kernel).instance_id, epoch))
    }
    /// The scoped observer the agency reads the world under at B2, B4 and resynchronisation (NEXUS 8: "Use an
    /// observer capability token for all scoped reads"; "The coordinator shall not pass an unrestricted provider
    /// projection to a decision module"; I-06): the kernel's own declaration when it makes one, else one under the
    /// kernel's instance id reading for each of its actors (its id and its world entity, so that what the world
    /// recorded one of them as witnessing reaches it) and holding each actor's observer policies (its own belief
    /// policy and the policies the host granted it), and nothing else. It is asked each tick, so an actor promoted at
    /// a B4 is read for from the next tick on. What none of the actors may read never reaches the kernel: the
    /// composition reads the journal under this observer, and the session hands the kernel only the page it is given.
    /// The kernel's canonical state hash (NEXUS 19: "Use canonical per-engine hashes"): a recorded step keeps it, and a
    /// replay, which runs the agency again, compares it.
    fn state_hash(&self) -> Option<String> {
        Some(Checkpoint::state_hash(&self.kernel))
    }

    fn observer(&self) -> Option<Observer> {
        if let Some(declared) = DecisionCollector::observer(&self.kernel) {
            return Some(declared);
        }
        let mut policies = std::collections::BTreeSet::new();
        let mut subjects = std::collections::BTreeSet::new();
        for (id, actor) in &self.kernel.agents {
            let entity = actor.entity_id();
            policies.insert(animus::vocabulary::world::belief_policy(&entity));
            policies.extend(actor.observer_policies.iter().cloned());
            subjects.insert(id.clone());
            subjects.insert(entity);
        }
        Some(Observer { id: Provider::describe(&self.kernel).instance_id, unrestricted: false, policies, subjects })
    }
}

// ------------------------------------------------------------------------------------------------------- the session

/// A host-dispatched world operation still pending commit at the world, kept with its lease and world `action_type`
/// so [`Session::fence_dispatched`] can revalidate both at every commit boundary (NEXUS §9, §14; I-14) and
/// [`Session::safe_point`] can refuse hand-overs while it is in flight (NEXUS §13).
struct Dispatched {
    actor: String,
    executor: String,
    epoch: u64,
    action_type: String,
    /// Whether commit-boundary fencing also requires an active agency execution lease (`(actor, executor, epoch)`):
    /// `true` for whole-actor host-claimed dispatches and held intents, `false` for explicit operation execution
    /// assignments carried out without a whole-actor claim and for non-agency / no-agency actor commands.
    lease_fenced: bool,
}

/// Canonical host-outcome ledger entry persisted across `save`/`load` so duplicate identical deliveries are
/// idempotent no-ops and conflicting payloads fail closed with `DUPLICATE_CONFLICT` (NEXUS §9, I-12; INT-02.T2).
#[derive(Clone, Debug, PartialEq)]
struct ReportedOutcome {
    payload_hash: String,
    response: Value,
    executor: Option<String>,
    epoch: Option<u64>,
}

impl ReportedOutcome {
    fn to_value(&self) -> Value {
        let mut m = BTreeMap::from([
            ("payload_hash".into(), self.payload_hash.as_str().into()),
            ("response".into(), self.response.clone()),
        ]);
        if let Some(exec) = &self.executor {
            m.insert("executor".into(), exec.as_str().into());
        }
        if let Some(ep) = self.epoch {
            m.insert("epoch".into(), (ep as i64).into());
        }
        Value::Map(m.into())
    }

    fn from_value(v: &Value) -> Result<Self> {
        let m = v.as_map().ok_or_else(|| bad("reported_outcomes entry must be an object (NEXUS 18)"))?;
        let payload_hash = m
            .get("payload_hash")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| bad("reported_outcomes entry lacks non-empty string `payload_hash` (NEXUS 18)"))?
            .to_string();
        let response = m
            .get("response")
            .cloned()
            .ok_or_else(|| bad("reported_outcomes entry lacks `response` (NEXUS 18)"))?;
        let executor = match m.get("executor") {
            None | Some(Value::Null) => None,
            Some(Value::Str(s)) if !s.is_empty() => Some(s.to_string()),
            Some(_) => return Err(bad("reported_outcomes entry `executor` must be a non-empty string (NEXUS 18)")),
        };
        let epoch = match m.get("epoch") {
            None | Some(Value::Null) => None,
            Some(Value::Int(e)) => Some(u64::try_from(*e).map_err(|_| bad("reported_outcomes entry `epoch` must be a non-negative integer (NEXUS 18)"))?),
            Some(_) => return Err(bad("reported_outcomes entry `epoch` must be a non-negative integer (NEXUS 18)")),
        };
        Ok(ReportedOutcome { payload_hash, response, executor, epoch })
    }
}

fn host_outcome_hash(id: &str, ok: bool, code: &str, measures: &Value) -> String {
    nexus::json::hash(&Value::map([
        ("id", id.into()),
        ("ok", ok.into()),
        ("code", code.into()),
        ("measures", measures.clone()),
    ]))
}

pub struct Session {
    pub session_id: String,
    composition: nexus::Composition,
    /// Host override for the two NEXUS journals. During a step this slot
    /// remembers the requested cap until every host consumer has read it.
    coordinator_events: Option<usize>,
    agency_receipts: Option<usize>,
    world: WorldSlot,
    #[cfg(feature = "animus")]
    pub agency: Option<Agency>,
    #[cfg(feature = "omen")]
    narrative: Option<omen::OmenDomain>,
    observer: Observer,
    symbols: Value,
    slots: Slots,
    next_op: u64,
    /// Host-outcome idempotency and conflict-detection ledger (intent/request id -> canonical payload hash +
    /// original response), persisted across `save`/`load` (NEXUS §9, I-12; INT-02.T2).
    reported_outcomes: BTreeMap<String, ReportedOutcome>,
    #[cfg(feature = "animus")]
    actors: Vec<String>,
    /// Whether the host has filled the agency's choosing stage with a decision point (`set_decision_point`): what a
    /// recording's setup names for a replay to fill again. The agency stays the actors' decision controller.
    #[cfg(feature = "animus")]
    host_chooser: bool,
    /// What the session was opened with, and the hash of the export (a save is refused on another export).
    seed: u64,
    graphs: Vec<String>,
    export_hash: String,
    /// Each present slot's content (its package file) by instance id, for the checkpoint's content-hash lock.
    content_hashes: BTreeMap<String, String>,
    /// The cursor the agency has been shown up to: the composition's own read cursor is private.
    world_cursor: u64,
    /// The cursor the host has been shown up to in the tick reports (`world_events`). It is the agency's cursor
    /// while the agency takes part in every tick; while the agency waits (suspended, or not due) the world's events
    /// are still reported to the host at the tick that commits them, once.
    reported_cursor: u64,
    /// Host commands the world has taken since the last tick, each with the receipt it gave at submit: the world
    /// (EDICT) queues a command and answers it in its tick, so the final answer is read after the tick.
    host_commands: Vec<(String, Value)>,
    /// The receipts of the host's commands as they stood after the last tick (`host_receipts` in the report).
    host_receipts: Vec<Value>,
    /// One receipt per held intent submitted by its executor, until the executor reports the outcome.
    /// Receipt maps are shared with the delivery queue. A terminal answer survives that queue being drained.
    forwarded_intents: BTreeMap<String, Value>,
    /// Every action outcome the host reported, whoever carried the action out (NEXUS §19; ANIMUS 14.4 calibration).
    outcomes: outcomes::OutcomeLog,
    /// Narrative requests routed to the world and not yet answered, as the tick reports showed them (a record: the
    /// composition's own list is private).
    outstanding: Vec<Value>,
    route: ActionRoute,
    /// The parts the host holds out of the ticks after a failure (`suspend_part`), by name. The agency's suspended
    /// scope is enough for the composition to ask it nothing; a suspended narrative is still asked its epoch (that
    /// is how one suspended for a gap resynchronizes), so one the host holds out is not handed to the composition.
    held_parts: std::collections::BTreeSet<String>,
    /// The interval each optional part takes part at, by part name (NEXUS §11; `set_schedule`). A part with none
    /// takes part in every tick. Kept beside the composition's own copy, which its checkpoint does not carry.
    schedules: BTreeMap<String, nexus::PartSchedule>,
    /// The wake policy: for each part, the types of committed world event that require its evaluation at the next
    /// tick, ahead of its interval.
    wake_policy: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// The wakes the last tick spent (the report's `woken_by`), by part, as the composition journaled them
    /// (`coordinator.part_woken`). The wakes owed are the composition's alone (`Composition::wake`): it keeps them
    /// through a tick that fails and in its checkpoint, so the session keeps no copy of them (rule 2).
    woken: BTreeMap<String, Vec<String>>,
    /// Host commands due at a logical tick (`submit_at`), in the order given: handed to the world when the clock
    /// authorizes that tick, and not before (B0: "Authorize target tick and freeze due inputs").
    due_commands: BTreeMap<Tick, Vec<Value>>,
    /// The decision authorities the session registered with the world since the last tick began (ED-A020), each
    /// with the world's receipt: for an actor promoted in the tick, shown in that tick's report
    /// (`decision_authorities`); for a load, in the load's result. They are the session's own registrations and never
    /// among the host's commands.
    authority_receipts: Vec<Value>,
    /// The held intents and host-claimed actor commands the session handed the world for an executor and the world has
    /// not finally answered: intent id -> the actor, the executor, the epoch of the lease it was carried out under,
    /// and the world operation type (`action_type`). The world commits a queued operation in a later advance, so both
    /// the lease and execution authority over `(actor, action_type)` are validated again before each advance (NEXUS §9:
    /// "Validate an execution epoch at the actual commit boundary, not only at dispatch"; I-14), and an actor with one
    /// of these is not at a safe point for a hand-over (NEXUS §13). In the save.
    dispatched: BTreeMap<String, Dispatched>,
    /// World entity -> actor id mirroring `Composition::identities` (updated on every successful `register_identity`
    /// and on `Composition::restore`), so `fence_dispatched`, `authorise_non_agency_execution`, `fence_actor_command`,
    /// and `safe_point` resolve an actor across both its agent id and its world entity (NEXUS §13, AUTH-005).
    identities: BTreeMap<String, String>,
    /// Operation types whose declared vocabulary `authority` writes only `family::AGENCY_UPDATES` (`agent.beliefs` /
    /// `agent.goals`), mirroring `Composition::writes_decision_state` (NEXUS §7, §15). Populated from the session
    /// vocabulary at open and synced from the restored coordinator checkpoint's `operation_scopes` on load.
    #[cfg(feature = "animus")]
    decision_state_ops: std::collections::BTreeSet<String>,
    /// The changes of representation (`contract_cohort`, `expand_cohort`) the world has yet to answer, by the id of
    /// the world operation that moves their quantities; the account each contracted cohort holds its quantities in;
    /// and what became of the changes settled at the current committed tick (`representation` in its report, cleared
    /// once reported and kept in `save()` when settled on a post-B3 error path so a recovery tick reports them).
    transitions: BTreeMap<String, representation::Transition>,
    transitions_done: BTreeMap<String, String>,
    transition_answers: Vec<Value>,
    /// The registrations of the actors promoted in the last tick that were refused (`promotion_problems` in its report).
    promotion_problems: Vec<Value>,
    /// Promoted actors (or entity-bound actors missing from a restored `decision_epochs`) whose world decision-authority
    /// registration (`register_decision_authority`, ED-A020) is deferred — for example after a transient
    /// `ProviderUnavailable` during a persistent B6 world outage — restored on `load` without mutating the world and
    /// registered once at the start of the next `step_tick` before B2. Omitted from `save()` when empty.
    #[cfg(feature = "animus")]
    pending_decision_authorities: Vec<String>,
    /// The record of the run being recorded (NEXUS §19; `start_recording`), and how deep in a recorded call the
    /// session is: only what the host itself calls is a host input.
    recorder: Option<recording::Recorder>,
    rec_depth: u32,
    /// The last tick whose step completed (B0 to B7). The world's own tick is ahead of it after a tick that failed
    /// once the world had committed, and `advance_to` goes on from here.
    stepped_tick: Tick,
    /// Operational queue and telemetry retention budgets for this session (NEXUS §20; SYS-R04.T4, SYS-R02.T5).
    limits: SessionLimits,
    /// Optional wall-clock timeout enforced across external `HostWorld`, `DecisionPoint`, and `promotion_callback`
    /// boundaries (SYS-R04.T3; NEXUS §9, §20).
    provider_timeout: std::rc::Rc<std::cell::Cell<Option<std::time::Duration>>>,
}

/// Updates `out` with every `action` symbol in `vocabulary` whose declared `authority` writes only
/// `nexus::ownership::family::AGENCY_UPDATES` (`agent.beliefs` / `agent.goals`), matching NEXUS's
/// `Composition::declare_operations` + `Composition::writes_decision_state` (NEXUS §7, §15).
#[cfg(feature = "animus")]
fn collect_decision_state_ops(vocabulary: &nexus::vocabulary::Vocabulary, out: &mut std::collections::BTreeSet<String>) {
    for symbol in vocabulary.of_kind(nexus::vocabulary::SymbolKind::Action) {
        let scopes: Vec<&str> = match symbol.definition.get("authority") {
            None | Some(Value::Null) => continue,
            Some(Value::Str(s)) if !s.is_empty() => vec![s.as_str()],
            Some(Value::List(l)) => l.iter().filter_map(Value::as_str).collect(),
            Some(_) => continue,
        };
        if !scopes.is_empty() && scopes.iter().all(|s| nexus::ownership::family::AGENCY_UPDATES.contains(s)) {
            out.insert(symbol.id.clone());
        } else {
            out.remove(&symbol.id);
        }
    }
}

/// Refreshes `out` from a restored coordinator checkpoint's `operation_scopes` map (same rule as
/// `Composition::writes_decision_state`).
#[cfg(feature = "animus")]
fn collect_decision_state_ops_from_map(scopes: &BTreeMap<nexus::Text, Value>, out: &mut std::collections::BTreeSet<String>) {
    out.clear();
    for (op, v) in scopes {
        let is_ds = v
            .as_list()
            .is_some_and(|l| !l.is_empty() && l.iter().all(|f| f.as_str().is_some_and(|s| nexus::ownership::family::AGENCY_UPDATES.contains(&s))));
        if is_ds {
            out.insert(op.to_string());
        }
    }
}

fn read_json(path: &str) -> Result<Value> {
    let text = std::fs::read_to_string(path).map_err(|_| NexusError::new(ErrorCode::UnknownReference, format!("cannot read {path}")))?;
    text_to_value(&text, path)
}

fn text_to_value(text: &str, path: &str) -> Result<Value> {
    nexus::json::parse(text).map_err(|e| NexusError::new(e.code, format!("{path}: {}", e.message)))
}

/// Whether a host command's name is one of the shared contract's own (`core:*`: the commands EDICT publishes in the
/// shared vocabulary, which a host's own world may implement as well, Rule 1).
fn is_contract_command(name: &str) -> bool {
    name.starts_with("core:")
}

/// An agency intent as the host reads it: its `parameters` are the domain's own (the two reserved tracing keys left
/// out, [`nexus::Intent::domain_parameters`]), and its trace is shown beside them under the envelope's names
/// (`correlation_id`, `causation_refs`; NEXUS §5, §10). The report's `parameters` keeps the shape every host read
/// before intents carried a trace (NX-R01.T3).
#[cfg(feature = "animus")]
fn intent_shown(i: &nexus::Intent) -> Value {
    let correlation = i.correlation_id().ok().flatten().map(str::to_string);
    let causes = i.causation_refs().unwrap_or_default();
    // The intent as the domain reads it, made without copying the message: its trace beside it.
    let mut v = i.to_domain_value();
    if let Value::Map(m) = &mut v {
        if let Some(c) = correlation {
            m.insert("correlation_id".into(), c.into());
        }
        if !causes.is_empty() {
            m.insert("causation_refs".into(), Value::List(causes.into_iter().map(Value::from).collect()));
        }
    }
    v
}

/// Validates exported symbol definitions, internal references (`Vocabulary::unresolved_in_definitions`), and
/// symbol signatures (`action` parameters and `performs` targets, `predicate`, `entity_type`, `resource`,
/// `observer_policy`, and `bindings`) against the merged vocabulary and loaded runtime provider contracts
/// (NEXUS §15; ARC-02; Rule 2). Symbols explicitly carrying `"host_deferred": true` opt out of world-provider
/// target presence checks while still validating their schema and references.
fn validate_exported_vocabulary(
    vocabulary: &nexus::vocabulary::Vocabulary,
    symbols_file: &Value,
    world: &WorldSlot,
) -> Result<()> {
    // 1. Every reference inside any symbol definition (attribute.of, predicate.subject, resource.unit,
    //    action.actor/result/authority/capabilities, authority_scope.operations, transition.of, typed field
    //    entity_type/unit) must resolve in the merged vocabulary.
    let unresolved = vocabulary.unresolved_in_definitions();
    if !unresolved.is_empty() {
        let summary: Vec<String> = unresolved
            .iter()
            .map(|r| format!("{} `{}` at {}", r.kind.as_str(), r.id, r.at))
            .collect();
        return Err(NexusError::new(
            ErrorCode::UnknownReference,
            format!("exported symbols contain unresolved references: {} (NEXUS 15, ARC-02)", summary.join(", ")),
        ));
    }

    // 2. Validate exported identity bindings format (`bindings`: actor -> qualified world entity id).
    if let Some(raw_bindings) = symbols_file.get("bindings").filter(|b| **b != Value::Null) {
        let map = raw_bindings
            .as_map()
            .ok_or_else(|| bad("exported symbols `bindings` must be an object (NEXUS 15, ARC-02)"))?;
        for (actor, entity) in map {
            if actor.is_empty() {
                return Err(bad("exported symbols `bindings` has an empty actor key"));
            }
            let eid = entity
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| bad(format!("exported symbols `bindings.{actor}` must be a non-empty string")))?;
            nexus::QualifiedId::parse(eid)?;
        }
    }

    let world_desc = Provider::describe(world);
    let world_schemas: std::collections::BTreeSet<&str> = world_desc.schemas.iter().map(String::as_str).collect();
    // Which action schemas the world slot accepts is a closed, published contract only for EDICT, whose descriptor
    // names exactly what its `submit` takes (spec 14.2): an exported action it does not register is a broken export.
    // A host's own world is the host's contract (AGENTS.md rule 1: a host fills the slot with its own code): its
    // descriptor names the shared schemas it answers, not every action it takes, so only the shared vocabulary is
    // checked against it and what it registers is the host's own to say (`host_deferred` names that explicitly).
    #[cfg(feature = "edict")]
    let world_is_edict = matches!(world.kind, WorldKind::Edict(_));
    #[cfg(not(feature = "edict"))]
    let world_is_edict = false;
    let closed_world_schemas = world_is_edict && !world_schemas.is_empty();

    // 3. Validate each exported symbol's signature against the merged vocabulary and loaded runtime contracts.
    for raw in symbols_file.get("symbols").and_then(Value::as_list).unwrap_or(&[]) {
        let sym = nexus::vocabulary::Symbol::from_value(raw)?;
        let def = &sym.definition;
        let host_deferred = match def.get("host_deferred") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad(format!("{} {}: `host_deferred` must be a boolean", sym.kind.as_str(), sym.id))),
        };
        match sym.kind {
            nexus::vocabulary::SymbolKind::Action => {
                if let Some(params) = def.get("parameters").filter(|p| **p != Value::Null) {
                    let list = params
                        .as_list()
                        .ok_or_else(|| bad(format!("action {}: `parameters` must be a list", sym.id)))?;
                    let mut names = std::collections::BTreeSet::new();
                    for (idx, p) in list.iter().enumerate() {
                        let name = p
                            .get("name")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| bad(format!("action {}: parameters[{idx}] lacks non-empty string `name`", sym.id)))?;
                        if !names.insert(name.to_string()) {
                            return Err(bad(format!("action {}: duplicate parameter name `{name}`", sym.id)));
                        }
                    }
                }
                if let Some(cmd) = def.get("command").filter(|c| **c != Value::Null) {
                    let cmd_name = cmd
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| bad(format!("action {}: `command` must be a non-empty string", sym.id)))?;
                    if !host_deferred {
                        let contract_command = !world_is_edict && is_contract_command(cmd_name);
                        if !contract_command && !vocabulary.contains(nexus::vocabulary::SymbolKind::Action, cmd_name) {
                            return Err(NexusError::new(
                                ErrorCode::UnknownReference,
                                format!("action {} targets unknown command `{cmd_name}` (NEXUS 15, ARC-02)", sym.id),
                            ));
                        }
                        if closed_world_schemas && !world_schemas.contains(sym.id.as_str()) {
                            return Err(NexusError::new(
                                ErrorCode::UnknownReference,
                                format!("exported world action `{}` is not registered by loaded world {} (NEXUS 15, ARC-02)", sym.id, world_desc.instance_id),
                            ));
                        }
                    }
                }
                if let Some(perf) = def.get("performs").filter(|p| **p != Value::Null) {
                    let target_cmd = match perf {
                        Value::Str(s) if !s.is_empty() => s.as_str(),
                        Value::Map(m) => {
                            let c = m
                                .get("command")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| bad(format!("action {}: `performs.command` must be a non-empty string", sym.id)))?;
                            if let Some(p) = m.get("params").filter(|p| **p != Value::Null) {
                                if p.as_map().is_none() {
                                    return Err(bad(format!("action {}: `performs.params` must be an object", sym.id)));
                                }
                            }
                            c
                        }
                        _ => return Err(bad(format!("action {}: `performs` must be a command name or {{command, params}} object", sym.id))),
                    };
                    if !host_deferred {
                        let contract_command = !world_is_edict && is_contract_command(target_cmd);
                        if !contract_command && !vocabulary.contains(nexus::vocabulary::SymbolKind::Action, target_cmd) {
                            return Err(NexusError::new(
                                ErrorCode::UnknownReference,
                                format!("action {} `performs` unknown target action `{target_cmd}` (NEXUS 15, ARC-02)", sym.id),
                            ));
                        }
                        if closed_world_schemas && !world_schemas.contains(target_cmd) {
                            return Err(NexusError::new(
                                ErrorCode::UnknownReference,
                                format!("action {} `performs` `{target_cmd}`, which loaded world {} does not register (NEXUS 15, ARC-02)", sym.id, world_desc.instance_id),
                            ));
                        }
                    }
                }
            }
            nexus::vocabulary::SymbolKind::EntityType => {
                if let Some(hr) = def.get("holds_resources").filter(|v| **v != Value::Null) {
                    if hr.as_bool().is_none() {
                        return Err(bad(format!("entity_type {}: `holds_resources` must be a boolean", sym.id)));
                    }
                }
            }
            nexus::vocabulary::SymbolKind::Resource => {
                for bfield in ["conserved", "allow_debt"] {
                    if let Some(v) = def.get(bfield).filter(|v| **v != Value::Null) {
                        if v.as_bool().is_none() {
                            return Err(bad(format!("resource {}: `{bfield}` must be a boolean", sym.id)));
                        }
                    }
                }
                if let Some(prec) = def.get("precision").filter(|v| **v != Value::Null) {
                    if !matches!(prec, Value::Int(n) if *n > 0) {
                        return Err(bad(format!("resource {}: `precision` must be a positive integer", sym.id)));
                    }
                }
                if let Some(max_p) = def.get("max_per_account").filter(|v| **v != Value::Null) {
                    if !matches!(max_p, Value::Int(n) if *n >= 0) {
                        return Err(bad(format!("resource {}: `max_per_account` must be a non-negative integer", sym.id)));
                    }
                }
                #[cfg(feature = "edict")]
                if !host_deferred {
                    if let WorldKind::Edict(w) = &world.kind {
                        if !w.content().resources.contains(&sym.id) {
                            return Err(NexusError::new(
                                ErrorCode::UnknownReference,
                                format!("exported resource `{}` is not registered by loaded EDICT world (NEXUS 15, ARC-02)", sym.id),
                            ));
                        }
                        if let Some(rdef) = w.content().resource_defs.get(&sym.id) {
                            if let Some(c) = def.get("conserved").and_then(Value::as_bool) {
                                if c != rdef.conserved {
                                    return Err(NexusError::new(
                                        ErrorCode::IncompatibleVersion,
                                        format!("resource `{}` conserved={} mismatches loaded world conserved={} (NEXUS 15, ARC-02)", sym.id, c, rdef.conserved),
                                    ));
                                }
                            }
                            if let Some(d) = def.get("allow_debt").and_then(Value::as_bool) {
                                if d != rdef.allow_debt {
                                    return Err(NexusError::new(
                                        ErrorCode::IncompatibleVersion,
                                        format!("resource `{}` allow_debt={} mismatches loaded world allow_debt={} (NEXUS 15, ARC-02)", sym.id, d, rdef.allow_debt),
                                    ));
                                }
                            }
                            if let Some(p) = def.get("precision").and_then(Value::as_int) {
                                if p != rdef.precision {
                                    return Err(NexusError::new(
                                        ErrorCode::IncompatibleVersion,
                                        format!("resource `{}` precision={p} mismatches loaded world precision={} (NEXUS 15, ARC-02)", sym.id, rdef.precision),
                                    ));
                                }
                            }
                            if let Some(max_p) = def.get("max_per_account").and_then(Value::as_int) {
                                if Some(max_p) != rdef.max_per_account {
                                    return Err(NexusError::new(
                                        ErrorCode::IncompatibleVersion,
                                        format!("resource `{}` max_per_account={max_p} mismatches loaded world {:?} (NEXUS 15, ARC-02)", sym.id, rdef.max_per_account),
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            nexus::vocabulary::SymbolKind::ObserverPolicy => {
                for key in ["includes", "policies"] {
                    if let Some(list) = def.get(key).filter(|v| **v != Value::Null) {
                        let items = list
                            .as_list()
                            .ok_or_else(|| bad(format!("observer_policy {}: `{key}` must be a list of policy names", sym.id)))?;
                        for item in items {
                            let target = item
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| bad(format!("observer_policy {}: `{key}` entries must be non-empty strings", sym.id)))?;
                            if !vocabulary.contains(nexus::vocabulary::SymbolKind::ObserverPolicy, target) {
                                return Err(NexusError::new(
                                    ErrorCode::UnknownReference,
                                    format!("observer_policy {} `{key}` references unknown policy `{target}` (NEXUS 15, ARC-02)", sym.id),
                                ));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The action definitions in a `blackaxiom.symbols` file that name the world action carrying them out: the world
/// command, and the parameter mapping to fill when the definition carries one (`performs {command, params}`, SCRIBE
/// cf3e71f). A definition that names the command alone (a string, a file written before cf3e71f) is accepted with no
/// mapping: the action is routed under that name with the intent's parameters as they are.
fn performs_of(symbols: &Value) -> BTreeMap<String, Performs> {
    let mut out = BTreeMap::new();
    for s in symbols.get("symbols").and_then(Value::as_list).unwrap_or(&[]) {
        if s.get("kind").and_then(Value::as_str) != Some("action") {
            continue;
        }
        let Some(id) = s.get("id").and_then(Value::as_str) else { continue };
        let Some(p) = s.get("definition").and_then(|d| d.get("performs")) else { continue };
        let performs = match p {
            Value::Str(command) => Performs { command: command.to_string(), params: None },
            Value::Map(_) => {
                let Some(command) = p.get("command").and_then(Value::as_str).filter(|c| !c.is_empty()) else { continue };
                Performs { command: command.to_string(), params: Some(p.get("params").cloned().unwrap_or_else(|| Value::Map(Default::default()))) }
            }
            _ => continue,
        };
        out.insert(id.to_string(), performs);
    }
    out
}

/// The identity map in a `blackaxiom.symbols` file (`bindings`, SCRIBE cf3e71f): each actor's world entity. Empty for
/// a file written before it.
fn bindings_of(symbols: &Value) -> BTreeMap<String, String> {
    symbols
        .get("bindings")
        .and_then(Value::as_map)
        .map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|e| (k.into(), e.to_string()))).collect())
        .unwrap_or_default()
}

/// What a host does with an export's actor bindings for ANIMUS (`<world>.actorbindings.json`, `scribe.actor_bindings`;
/// the kernel takes both only from a host, its package has a field for neither): each actor listed there is granted
/// the visibility policies it names (`actors.<id>.policies`, the actor's authored `sees`) through
/// `AnimusKernel::set_agent_observer_policies` (I-06: what the host granted it), and each goal listed there is given
/// its execution window (`goals.<id>`: `earliest_tick`, `deadline_tick`) through `AnimusKernel::set_goal_temporal`
/// (ANIMUS AN-06.T1). An actor the package does not hold, a policy that is not text and a tick that is not a whole
/// number of 0 or more are refused (`UNKNOWN_REFERENCE`, `INVALID_SCHEMA`): the session is not opened on bindings it
/// cannot apply. What the file repeats of the symbol file (each action's `performs`, each actor's `entity`) is read
/// from the symbol file, its one place.
#[cfg(feature = "animus")]
fn apply_actor_bindings(kernel: &mut animus::AnimusKernel, b: &Value) -> Result<()> {
    for (actor, entry) in b.get("actors").and_then(Value::as_map).into_iter().flatten() {
        let Some(listed) = entry.get("policies") else { continue };
        let list = listed.as_list().ok_or_else(|| bad(format!("actor bindings: {actor}'s policies are a list")))?;
        let policies = list.iter().map(|p| p.as_str().map(str::to_string).ok_or_else(|| bad(format!("actor bindings: {actor}'s policies are text")))).collect::<Result<std::collections::BTreeSet<String>>>()?;
        if !kernel.agents.contains_key(actor.as_str()) {
            return Err(NexusError::new(ErrorCode::UnknownReference, format!("actor bindings: {actor} is not an actor of the agent package")));
        }
        kernel.set_agent_observer_policies(actor, policies)?;
    }
    for (goal, window) in b.get("goals").and_then(Value::as_map).into_iter().flatten() {
        let tick = |key: &str| -> Result<Option<Tick>> {
            match window.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Int(t)) if *t >= 0 => Ok(Some(*t)),
                Some(other) => Err(bad(format!("actor bindings: goal {goal}'s {key} is a whole tick of 0 or more, not {}", nexus::json::encode(other)))),
            }
        };
        kernel.set_goal_temporal(goal, animus::motivation::TemporalConstraint { earliest_tick: tick("earliest_tick")?, deadline_tick: tick("deadline_tick")? });
    }
    Ok(())
}

/// The need each action lowers when it is carried out, from the export's actor bindings (`actions.<id>.satisfies`:
/// `{need, amount}`, SCRIBE's words; the amount is 500 where none is written, as in SCRIBE's own runs). An entry that is
/// not that is refused (`INVALID_SCHEMA`).
#[cfg(feature = "animus")]
fn satisfies_of(b: &Value) -> Result<BTreeMap<String, (String, i64)>> {
    let mut out = BTreeMap::new();
    for (action, entry) in b.get("actions").and_then(Value::as_map).into_iter().flatten() {
        let Some(s) = entry.get("satisfies").filter(|s| **s != Value::Null) else { continue };
        let need = s.get("need").and_then(Value::as_str).ok_or_else(|| bad(format!("actor bindings: {action}'s `satisfies` names a need")))?;
        let amount = match s.get("amount") {
            None | Some(Value::Null) => 500,
            Some(Value::Int(n)) => *n,
            Some(other) => return Err(bad(format!("actor bindings: {action}'s `satisfies.amount` is a whole number, not {}", nexus::json::encode(other)))),
        };
        if !need.is_empty() {
            out.insert(action.to_string(), (need.to_string(), amount));
        }
    }
    Ok(out)
}

/// Fills a `performs.params` mapping as its legend says (the authored form): a whole
/// `{name}` is the intent's parameter `name` (its value); `{name}` inside text is that parameter as a string; a whole
/// `$actor` or `{actor}` is the acting actor's world entity; a whole `$account` is `account:` and that entity; any other
/// text (another `$word` too, and a number) is kept as written. A `{name}` the intent lacks, or one left in text
/// (a parameter that is not a string), fails the intent: nothing is guessed.
#[cfg(any(feature = "animus", test))]
fn fill(template: &Value, params: &Value, actor: &str) -> Result<Value> {
    Ok(match template {
        Value::Str(s) if s == "$actor" => actor.into(),
        Value::Str(s) if s == "$account" => format!("account:{actor}").into(),
        Value::Str(s) if s.contains('{') => {
            let whole = s.strip_prefix('{').and_then(|r| r.strip_suffix('}')).filter(|n| !n.contains('{'));
            match whole {
                Some("actor") => actor.into(),
                Some(name) => params.get(name).cloned().ok_or_else(|| NexusError::new(ErrorCode::InvalidSchema, format!("the intent has no parameter {name}")))?,
                None => {
                    let mut out = s.replace("{actor}", actor);
                    if let Some(m) = params.as_map() {
                        for (k, v) in m {
                            if let Some(t) = v.as_str() {
                                out = out.replace(&format!("{{{k}}}"), t);
                            }
                        }
                    }
                    if out.contains('{') {
                        return Err(NexusError::new(ErrorCode::InvalidSchema, format!("unfilled parameter in {s}")));
                    }
                    out.into()
                }
            }
        }
        Value::Map(m) => Value::Map(m.iter().map(|(k, v)| Ok((k.clone(), fill(v, params, actor)?))).collect::<Result<_>>()?),
        Value::List(l) => Value::List(l.iter().map(|v| fill(v, params, actor)).collect::<Result<_>>()?),
        other => other.clone(),
    })
}

impl Session {
    /// Opens a session from an export folder: `<dir>/<world_id>.symbols.json` and the packages of the engines
    /// present. The world slot is the host's own world when one is given, else EDICT when compiled in.
    #[allow(clippy::too_many_arguments)]
    pub fn open(dir: &str, world_id: &str, seed: u64, host_world: Option<Box<dyn HostWorld>>, graphs: &[String]) -> Result<Session> {
        Self::open_routed(dir, world_id, seed, host_world, graphs, ActionRoute::Actor, nexus::Profile::default(), None)
    }

    /// Opens a session under an explicit NEXUS deployment [`Profile`](nexus::Profile) (NEXUS §3; NX-R01.T2,
    /// NX-R01.T5): activates required capabilities and schemas against the filled slots, refuses unsupported
    /// deployment modes (`ProfileKind::Remote` -> `Unsupported`), and enforces read-only (`Observation`) and
    /// isolated (`Analysis`, I-19) profiles across all session writes and advances.
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_profile(dir: &str, world_id: &str, seed: u64, host_world: Option<Box<dyn HostWorld>>, graphs: &[String], profile: nexus::Profile) -> Result<Session> {
        Self::open_routed(dir, world_id, seed, host_world, graphs, ActionRoute::Actor, profile, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn open_routed(dir: &str, world_id: &str, seed: u64, host_world: Option<Box<dyn HostWorld>>, graphs: &[String], route: ActionRoute, profile: nexus::Profile, migration: Option<&migration::Migration<'_>>) -> Result<Session> {
        let session_id = format!("host:{world_id}");
        let symbols = read_json(&format!("{dir}/{world_id}.symbols.json"))?;
        if symbols.get("format").and_then(Value::as_str) != Some("blackaxiom.symbols") {
            return Err(bad(format!("{dir}/{world_id}.symbols.json is not a blackaxiom.symbols file")));
        }
        if let Some(m) = migration {
            m.check_part("symbols", &symbols)?;
        }
        let performs = performs_of(&symbols);
        let bindings = bindings_of(&symbols);
        let mut export_parts: BTreeMap<nexus::Text, Value> = BTreeMap::new();
        export_parts.insert("symbols".into(), symbols.clone());
        // What the agency takes only from a host (SCRIBE's `<world>.actorbindings.json`): each actor's visibility
        // policies and each goal's execution window. Part of the export: a save is refused on other bindings.
        let actor_bindings = match std::fs::metadata(format!("{dir}/{world_id}.actorbindings.json")) {
            Ok(_) => Some(read_json(&format!("{dir}/{world_id}.actorbindings.json"))?),
            Err(_) => None,
        };
        if let Some(b) = &actor_bindings {
            if b.get("format").and_then(Value::as_str) != Some("scribe.actor_bindings") {
                return Err(bad(format!("{dir}/{world_id}.actorbindings.json is not a scribe.actor_bindings file")));
            }
            export_parts.insert("actor_bindings".into(), b.clone());
        }
        let mut content_hashes = BTreeMap::new();

        // The world.
        let provider_timeout: std::rc::Rc<std::cell::Cell<Option<std::time::Duration>>> = Default::default();
        let (mut world, world_content): (WorldSlot, Option<Value>) = match host_world {
            Some(w) => (WorldSlot { kind: WorldKind::Host(w), resume: Default::default(), timeout: provider_timeout.clone() }, None),
            None => {
                #[cfg(feature = "edict")]
                {
                    let path = format!("{dir}/{world_id}.edictpack.json");
                    let v = read_json(&path).map_err(|e| NexusError::new(e.code, format!("{} (no host world was given)", e.message)))?;
                    if let Some(m) = migration {
                        m.check_part("world", &v)?;
                    }
                    let mut pkg = edict::WorldPackage::from_value(&v)?;
                    pkg.seed = seed;
                    (WorldSlot { kind: WorldKind::Edict(pkg.instantiate(false)?), resume: Default::default(), timeout: provider_timeout.clone() }, Some(v))
                }
                #[cfg(not(feature = "edict"))]
                {
                    let _ = (dir, world_id, seed);
                    return Err(NexusError::new(ErrorCode::MissingCapability, "no world: this library was built without the edict feature, and no host world node was given"));
                }
            }
        };
        let world_instance = Provider::describe(&world).instance_id;
        if let Some(v) = world_content {
            export_parts.insert("world".into(), v.clone());
            content_hashes.insert(world_instance.clone(), nexus::json::hash(&v));
        }

        // The agency.
        #[cfg(feature = "animus")]
        #[allow(unused_mut)]
        let (mut agency, agency_content) = match read_json(&format!("{dir}/{world_id}.animuspack.json")) {
            Ok(v) => {
                if let Some(m) = migration {
                    m.check_part("agency", &v)?;
                }
                let mut kernel = animus::content::AgentPackage::from_value(&v)?.instantiate()?;
                // The session writes an actor only through the kernel's wake-aware doors (agent_mut and its kin),
                // so actors at rest stay at rest between steps (ANIMUS-WP2 3.5 point 4): the flag is kernel
                // configuration the save holds none of, and both an open and a load build the kernel here.
                kernel.cfg.host_writes_state_directly = false;
                for (actor, entity) in &bindings {
                    if let Some(record) = kernel.agent_mut(actor) {
                        record.world_entity = Some(Agency::world_entity(&world_instance, entity)?);
                    }
                }
                if let Some(b) = &actor_bindings {
                    apply_actor_bindings(&mut kernel, b)?;
                }
                (Some(Agency { kernel, last_intents: Vec::new(), decisions: Default::default(), route, performs: performs.clone(), satisfies: actor_bindings.as_ref().map(satisfies_of).transpose()?.unwrap_or_default(), refused: Vec::new(), claimed: BTreeMap::new(), host_intents: BTreeMap::new(), allowed_host_ops: Default::default(), pending_host_intents: None, promotion: None, promoted: Vec::new(), promotion_beliefs: Vec::new(), decision_epochs: BTreeMap::new(), decision_providers: BTreeMap::new(), collected: false, shown: Vec::new() }), Some(v))
            }
            Err(_) => (None, None),
        };
        #[cfg(not(feature = "animus"))]
        let agency: Option<()> = None;
        #[cfg(feature = "animus")]
        if let (Some(a), Some(v)) = (&agency, agency_content) {
            export_parts.insert("agency".into(), v.clone());
            content_hashes.insert(Provider::describe(&a.kernel).instance_id, nexus::json::hash(&v));
        }

        // The narrative.
        #[cfg(feature = "omen")]
        let (mut narrative, narrative_content) = match read_json(&format!("{dir}/{world_id}.cngpack.json")) {
            Ok(v) => {
                let pack = omen::load::content_pack(&v)?;
                let wd = Provider::describe(&world);
                // What the narrative may ask of this composition: the world's capabilities and the host's. A
                // disclosure (OMEN request_disclosure, capability presentation.disclose) is not the world's: the
                // composition routes it to the host, and the session hands it over in host_requests() and answers it
                // through report_outcome(), so the session advertises it (AT-46), for the
                // game. Nothing else stands behind it.
                let mut caps = wd.capabilities.clone();
                caps.insert(nexus::cap::PRESENTATION_DISCLOSE.to_string());
                // The tick's own budget bounds an epoch. A lower limit here leaves work at a frontier the world has passed,
                // and finishing it makes the world rebuild that frontier.
                let mut cfg = omen::DomainConfig::new(world_id, &wd.instance_id, seed);
                cfg.max_occurrences_per_epoch = usize::MAX;
                if let Some(m) = migration {
                    cfg.archived_references = m.policy.clone();
                }
                let mut dom = omen::OmenDomain::create_domain(cfg, pack, &caps)?;
                for (i, g) in graphs.iter().enumerate() {
                    dom.instantiate_graph(g, std::collections::BTreeMap::new(), &format!("host:{i}"))?;
                }
                (Some(dom), Some(v))
            }
            Err(_) => (None, None),
        };
        #[cfg(not(feature = "omen"))]
        let narrative: Option<()> = None;
        #[cfg(feature = "omen")]
        if let (Some(n), Some(v)) = (&narrative, narrative_content) {
            export_parts.insert("narrative".into(), v.clone());
            content_hashes.insert(Provider::describe(n).instance_id, nexus::json::hash(&v));
        }

        if let Some(m) = migration {
            m.check_export(&export_parts)?;
        }

        // Who fills which slot, and the ownership map the composition builds from it (NEXUS §7).
        #[cfg(feature = "animus")]
        let actors: Vec<String> = agency.iter().flat_map(|a| a.kernel.agents.keys().cloned().collect::<Vec<_>>()).collect();
        #[cfg(not(feature = "animus"))]
        let actors: Vec<String> = Vec::new();
        // A build without a slot never reads these; the cfg arms above still bind them.
        #[cfg(not(feature = "animus"))]
        let _ = (&performs, &bindings, &agency, &actors);
        #[cfg(not(feature = "omen"))]
        let _ = &narrative;
        let slots = Slots {
            clock: CLOCK.into(),
            world: Some(world_instance),
            #[cfg(feature = "animus")]
            agency: agency.as_ref().map(|a| Provider::describe(&a.kernel).instance_id),
            #[cfg(not(feature = "animus"))]
            agency: None,
            #[cfg(feature = "omen")]
            narrative: narrative.as_ref().map(|n| Provider::describe(n).instance_id),
            #[cfg(not(feature = "omen"))]
            narrative: None,
            host: Some(HOST_ISSUER.into()),
            physical: None,
            coordinator: Some(session_id.clone()),
        };
        #[allow(unused_mut)]
        let mut providers: Vec<&dyn Provider> = vec![&world];
        #[cfg(feature = "animus")]
        if let Some(a) = &agency {
            providers.push(&a.kernel);
        }
        #[cfg(feature = "omen")]
        if let Some(n) = &narrative {
            providers.push(n);
        }
        #[allow(unused_mut)]
        let mut composition = nexus::Composition::with_profile(&session_id, &slots, &providers, profile)?;
        // The host owns logical time unless the world owns its own clock (`ClockMode::OwnClock`, NEXUS §11).
        if composition.coordinator.clock_owner().is_none() {
            composition.coordinator.register_clock(slots.clock.clone());
        }
        // Where the tick reports start showing the world's journal: with an agency, the world's frontier (below).
        #[allow(unused_mut)]
        let mut start_cursor: u64 = 0;
        // What B3 fences an intent by (NEXUS 7: "Register ownership of each mutable field family and operation type"):
        // the state families each operation type writes, as the vocabulary declares them in its action symbols'
        // `authority` (NEXUS 15), the export's and, when EDICT fills the world slot, EDICT's own commands' (edict:core);
        // NEXUS reads a write of only an agent's beliefs or goals as the agency's decision state, which needs decision
        // authority only, and every other operation naming an actor as an action an executor carries out.
        //
        // The same declaration registers the execution authority the content assigns (NEXUS 14: "Direct execution
        // requires assigned authority and an executor"): an `authority_scope` symbol of the export that names a
        // `holder` (a graph) and the operations it carries out directly, for an actor or for any (nexus f059d0d). Its
        // operations are resolved in the session's whole vocabulary, so the export is declared together with the
        // world's own commands: a graph may be assigned a command the world defines (edict:core's `core:set_attr`) as
        // well as one the export defines. A name the export pins at another definition keeps the export's here, and
        // the world's own declaration of what its commands write then replaces it by name, as before. An assignment
        // the vocabulary cannot resolve refuses the session (`UNKNOWN_REFERENCE`): content that cannot run as written
        // does not open.
        #[cfg(feature = "animus")]
        let mut decision_state_ops: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        {
            let mut vocabulary = nexus::vocabulary::builtin_vocabulary();
            #[cfg(feature = "edict")]
            let world_vocabulary = (matches!(world.kind, WorldKind::Edict(_)) || Provider::describe(&world).engine_type == "edict")
                .then(edict::vocabulary::builtin_vocabulary);
            #[cfg(not(feature = "edict"))]
            let world_vocabulary: Option<nexus::vocabulary::Vocabulary> = None;
            let merge_builtins = |vocab: &mut nexus::vocabulary::Vocabulary, builtins: &nexus::vocabulary::Vocabulary| -> Result<()> {
                let missing: Vec<_> = builtins.symbols().filter(|s| !vocab.contains(s.kind, &s.id)).cloned().collect();
                for symbol in missing {
                    vocab.define(symbol)?;
                }
                Ok(())
            };
            if let Some(own) = &world_vocabulary {
                merge_builtins(&mut vocabulary, own)?;
            }
            #[cfg(feature = "animus")]
            if agency.is_some() {
                merge_builtins(&mut vocabulary, &animus::vocabulary::builtin_vocabulary())?;
            }
            #[cfg(feature = "omen")]
            if narrative.is_some() {
                merge_builtins(&mut vocabulary, &omen::vocabulary::builtin_vocabulary())?;
            }
            // A non-EDICT `HostWorld` running beside an agency writes persistent beliefs and goals through the same
            // shared contract operations (`core:set_belief`, `core:set_beliefs`, `core:set_goal`; NEXUS §7, D6).
            // Declare their `AGENCY_UPDATES` authority families if the export did not already define them so
            // `Composition::authorise_execution` and `Session::writes_decision_state` protect decision-state writes
            // identically on every `HostWorld` (Rule 1).
            #[cfg(feature = "animus")]
            if world_vocabulary.is_none() && agency.is_some() {
                for (op, fam) in [
                    (animus::vocabulary::world::SET_BELIEF, nexus::ownership::family::BELIEFS),
                    (animus::vocabulary::world::SET_BELIEFS, nexus::ownership::family::BELIEFS),
                    (animus::vocabulary::world::SET_GOAL, nexus::ownership::family::GOALS),
                ] {
                    if !vocabulary.contains(nexus::vocabulary::SymbolKind::Action, op) {
                        let sym = nexus::vocabulary::Symbol::new(
                            nexus::vocabulary::SymbolKind::Action,
                            op,
                            "edict:core",
                            "0.1.0",
                            Value::map([("authority", Value::List(vec![Value::from(fam)]))]),
                        )?;
                        vocabulary.define(sym)?;
                    }
                }
            }
            // Add exported symbols against the loaded builtins: competing redefinitions of a builtin with a different
            // owner or hash are rejected `DuplicateConflict` (ARC-02, Rule 2).
            vocabulary.add_file(&symbols)?;
            // Validate every definition reference (`unresolved_in_definitions`) and exported symbol signature against
            // loaded runtime provider contracts, failing closed at open (NEXUS §15; ARC-02).
            validate_exported_vocabulary(&vocabulary, &symbols, &world)?;
            composition.declare_operations(&vocabulary)?;
            #[cfg(feature = "animus")]
            collect_decision_state_ops(&vocabulary, &mut decision_state_ops);
            if let Some(own) = &world_vocabulary {
                composition.declare_operations(own)?;
                #[cfg(feature = "animus")]
                collect_decision_state_ops(own, &mut decision_state_ops);
            }
            // One label space and one set of message layouts for the session (ARCHITECTURE, "How it is built"): each
            // part is told of it once, here, through its own contract, so a declared name is the same number in every
            // part. A part that keeps no labels (a game's own world, say) ignores it and goes on speaking text.
            let wire = nexus::Wire::from_vocabulary(&vocabulary);
            composition.join_wire(&wire);
            Provider::join_wire(&mut world, &wire);
            #[cfg(feature = "animus")]
            if let Some(a) = agency.as_mut() {
                DecisionCollector::join_wire(&mut a.kernel, &wire);
            }
            #[cfg(feature = "omen")]
            if let Some(n) = narrative.as_mut() {
                NarrativeRunner::join_wire(n, &wire);
            }
        }
        // AUTH-005: one decision controller per actor, the agency, also when the host fills its choosing stage (a decision
        // point is a stage inside the agency, ANIMUS AN-A002). B3 knows each actor by its world entity as well as by its
        // id (the symbol file's `bindings`; NEXUS 13: "Preserve entity identity"), and knows ANIMUS's default executor
        // (`executor:default`) as an agency executor before any `claim` or pre-`agency_executors` restore so explicit
        // agency-executor carve-outs in content are not fenced as external holders.
        let mut identities: BTreeMap<String, String> = BTreeMap::new();
        #[cfg(feature = "animus")]
        let has_agency = agency.is_some();
        #[cfg(not(feature = "animus"))]
        let has_agency = false;
        #[cfg(feature = "animus")]
        if let Some(a) = agency.as_mut() {
            composition.register_agency_executor(animus::DEFAULT_EXECUTOR);
            let controller = Provider::describe(&a.kernel).instance_id;
            for actor in &actors {
                composition.register_decision_controller(actor, &controller)?;
                let entity = a.entity_of(actor);
                if entity != *actor {
                    composition.register_identity(actor, &entity)?;
                    identities.insert(entity, actor.clone());
                }
            }
            // And with the world itself (ED-A020): its reference decision module stands down for each actor's individual,
            // or it decides for it as for its own agent whenever the world holds a goal for it. The epoch the world
            // grants is the one it will fence the actor's intents by. Under Observation and Analysis profiles (NEXUS §3,
            // I-19), never submit live writes to the world.
            if !matches!(composition.profile().kind, nexus::provider::ProfileKind::Observation | nexus::provider::ProfileKind::Analysis) {
                for (actor, intent) in decision_registrations(a, &actors, &controller) {
                    if let Ok(r) = Provider::submit(&mut world, &intent) {
                        if let Some(epoch) = nexus::contract::lease_epoch(&r) {
                            a.decision_epochs.insert(actor, epoch);
                        }
                    }
                }
            }
            // A session joining a world that has run its setup reads the world's journal from its frontier (spec 6.3):
            // the first tick delivers what that tick commits, not the setup. `perceive_setup` rewinds both.
            let head = Provider::get_frontier(&world, nexus::journal::WORLD).map(|f| f.cursor).unwrap_or(0);
            composition.set_world_cursor(head)?;
            a.kernel.rewind_contract_events(head);
            start_cursor = head;
        }
        if !has_agency {
            for (actor, entity) in &bindings {
                if entity != actor {
                    composition.register_identity(actor, entity)?;
                    identities.insert(entity.clone(), actor.clone());
                }
            }
        }

        let stepped_tick = Provider::get_frontier(&world, "world").map(|f| f.tick).unwrap_or(0);
        Ok(Session {
            coordinator_events: None,
            agency_receipts: None,
            session_id,
            composition,
            world,
            #[cfg(feature = "animus")]
            agency,
            #[cfg(feature = "omen")]
            narrative,
            observer: Observer::unrestricted(HOST_ISSUER),
            symbols,
            slots,
            next_op: 0,
            reported_outcomes: BTreeMap::new(),
            #[cfg(feature = "animus")]
            actors,
            #[cfg(feature = "animus")]
            host_chooser: false,
            seed,
            graphs: graphs.to_vec(),
            export_hash: nexus::json::hash(&Value::Map(export_parts.into())),
            content_hashes,
            world_cursor: 0,
            reported_cursor: start_cursor,
            host_commands: Vec::new(),
            host_receipts: Vec::new(),
            forwarded_intents: BTreeMap::new(),
            outcomes: outcomes::OutcomeLog::default(),
            outstanding: Vec::new(),
            route,
            held_parts: Default::default(),
            schedules: BTreeMap::new(),
            wake_policy: BTreeMap::new(),
            woken: BTreeMap::new(),
            due_commands: BTreeMap::new(),
            authority_receipts: Vec::new(),
            dispatched: BTreeMap::new(),
            identities,
            #[cfg(feature = "animus")]
            decision_state_ops,
            transitions: BTreeMap::new(),
            transitions_done: BTreeMap::new(),
            transition_answers: Vec::new(),
            promotion_problems: Vec::new(),
            #[cfg(feature = "animus")]
            pending_decision_authorities: Vec::new(),
            recorder: None,
            rec_depth: 0,
            stepped_tick,
            limits: SessionLimits::default(),
            provider_timeout,
        })
    }

    /// The configured session queue and telemetry retention budgets (NEXUS §20; SYS-R04.T4, SYS-R02.T5).
    pub fn limits(&self) -> SessionLimits {
        self.limits
    }

    /// Configures the session's queue and telemetry retention budgets (NEXUS §20; SYS-R04.T4, SYS-R02.T5).
    /// All limits must be positive; excess queued inputs are rejected with `WORK_LIMIT_REACHED` without silent drop,
    /// and retained telemetry is trimmed to the newest `max_retained_outcomes` records.
    pub fn set_limits(&mut self, limits: SessionLimits) -> Result<Value> {
        self.rec_input("set_limits", || Value::map([("limits", limits.to_value())]), |s| s.set_limits_inner(limits))
    }

    fn set_limits_inner(&mut self, limits: SessionLimits) -> Result<Value> {
        limits.validate()?;
        self.limits = limits;
        self.outcomes.trim(self.limits.max_retained_outcomes);
        Ok(self.limits.to_value())
    }

    /// The underlying NEXUS coordinator limits (`max_in_flight`, `max_queue_depth`).
    pub fn coordinator_limits(&self) -> nexus::CoordinatorLimits {
        self.composition.coordinator.limits.clone()
    }

    /// Configures the underlying NEXUS coordinator limits (`max_in_flight`, `max_queue_depth`; NEXUS §20, INT-03.T5,
    /// SYS-R02.T5). Both values must be positive.
    pub fn set_coordinator_limits(&mut self, max_in_flight: usize, max_queue_depth: usize) -> Result<Value> {
        self.rec_input(
            "set_coordinator_limits",
            || Value::map([("max_in_flight", (max_in_flight as i64).into()), ("max_queue_depth", (max_queue_depth as i64).into())]),
            |s| s.set_coordinator_limits_inner(max_in_flight, max_queue_depth),
        )
    }

    fn set_coordinator_limits_inner(&mut self, max_in_flight: usize, max_queue_depth: usize) -> Result<Value> {
        if max_in_flight == 0 || max_queue_depth == 0 {
            return Err(bad("coordinator limits max_in_flight and max_queue_depth must be positive"));
        }
        self.composition.coordinator.limits.max_in_flight = max_in_flight;
        self.composition.coordinator.limits.max_queue_depth = max_queue_depth;
        Ok(Value::map([("max_in_flight", (max_in_flight as i64).into()), ("max_queue_depth", (max_queue_depth as i64).into())]))
    }

    /// Configures the agency kernel's bounded observation/deferred queue depth (`AnimusKernel::cfg.max_queue_depth`,
    /// NEXUS §20; INT-03.T5). Must be positive. It becomes what a tick perceives: one pass of that many, the rest
    /// carried to the next (`cfg.catch_up` off). Without it the actors perceive, each tick, all the world did.
    pub fn set_agency_queue_depth(&mut self, max_queue_depth: usize) -> Result<Value> {
        self.rec_input(
            "set_agency_queue_depth",
            || Value::map([("max_queue_depth", (max_queue_depth as i64).into())]),
            |s| s.set_agency_queue_depth_inner(max_queue_depth),
        )
    }

    fn set_agency_queue_depth_inner(&mut self, max_queue_depth: usize) -> Result<Value> {
        if max_queue_depth == 0 {
            return Err(bad("agency max_queue_depth must be positive"));
        }
        #[cfg(feature = "animus")]
        {
            let a = self.agency.as_mut().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session"))?;
            a.kernel.cfg.max_queue_depth = max_queue_depth;
            a.kernel.cfg.catch_up = false;
            return Ok(Value::map([("max_queue_depth", (max_queue_depth as i64).into())]));
        }
        #[cfg(not(feature = "animus"))]
        Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature"))
    }

    /// Configures an optional wall-clock timeout applied to external `HostWorld`, `DecisionPoint`, and
    /// `promotion_callback` invocations (SYS-R04.T3; NEXUS §9, §20). A provider call that panics or exceeds the
    /// timeout is isolated according to contract barrier rules without unwinding.
    pub fn set_provider_timeout(&mut self, timeout: Option<std::time::Duration>) {
        self.provider_timeout.set(timeout);
    }

    /// The configured external provider timeout, if any.
    pub fn provider_timeout(&self) -> Option<std::time::Duration> {
        self.provider_timeout.get()
    }

    /// The active NEXUS deployment profile of this session (NEXUS §3; NX-R01.T2).
    pub fn profile(&self) -> &nexus::Profile {
        self.composition.profile()
    }

    /// Refuses live world-changing submissions under `Observation` and `Analysis` profiles (NEXUS §3, I-19).
    fn check_profile_writable(&self) -> Result<()> {
        match self.composition.profile().kind {
            nexus::provider::ProfileKind::Observation => Err(NexusError::new(
                ErrorCode::NotAuthorised,
                "an Observation profile is read-only and shall not issue world-changing requests (NEXUS 3)",
            )),
            nexus::provider::ProfileKind::Analysis => Err(NexusError::new(
                ErrorCode::NotAuthorised,
                "an Analysis profile is isolated and shall not route requests to live services (NEXUS 3, I-19)",
            )),
            _ => Ok(()),
        }
    }

    pub fn tick(&self) -> Tick {
        Provider::get_frontier(&self.world, "world").map(|f| f.tick).unwrap_or(0)
    }

    /// The registered clock owner authorizing ticks on this session (NEXUS §11; SYS-R02.T3).
    pub fn clock_owner(&self) -> Option<&str> {
        self.composition.coordinator.clock_owner()
    }

    /// Registers a non-empty clock owner for this session (NEXUS §11; SYS-R02.T3). Persisted inside the coordinator
    /// checkpoint and preserved across `save()`/`load()` and replay.
    pub fn set_clock_owner(&mut self, owner: &str) -> Result<Value> {
        self.rec_input("set_clock_owner", || Value::map([("owner", owner.into())]), |s| s.set_clock_owner_inner(owner))
    }

    fn set_clock_owner_inner(&mut self, owner: &str) -> Result<Value> {
        if owner.is_empty() {
            return Err(bad("clock owner must be a non-empty string"));
        }
        self.slots.clock = owner.to_string();
        self.composition.coordinator.register_clock(owner);
        Ok(Value::map([("clock_owner", owner.into())]))
    }

    /// One coordinated tick (B0 to B7), authorized by the session's clock owner.
    /// Use `advance_to` to run more than one tick and receive every intermediate report.
    pub fn step_tick(&mut self, target: Tick, budget: usize) -> Result<Value> {
        let clock = self.slots.clock.clone();
        self.step_tick_as(&clock, target, budget)
    }

    /// Every logical tick from the last one stepped up to `target`, one coordinated tick each, whatever number of
    /// them the host's frame covers: the list of their reports, in order (NEXUS §11: "Support discrete turns, fixed
    /// steps, event time, and externally driven clocks"). A host that covers one tick a frame and one that covers
    /// five get the same ticks, so the same authoritative results; what the host wants done at a given tick it gives
    /// with `submit_at`. After a tick that failed once the world had committed it, the next tick is that same tick;
    /// where the world stands beyond the last tick stepped, the next tick that can commit is the world's own. A tick
    /// that fails ends the call with its error, the reports of the ticks before it under `reports` in the details.
    pub fn advance_to(&mut self, target: Tick, budget: usize) -> Result<Value> {
        let mut reports = Vec::new();
        loop {
            let next = (self.stepped_tick + 1).max(self.tick());
            if next > target {
                return Ok(Value::List(reports));
            }
            match self.step_tick(next, budget) {
                Ok(r) => reports.push(r),
                Err(e) => {
                    let mut details = match e.details {
                        Value::Map(m) => m,
                        Value::Null => BTreeMap::new().into(),
                        native => BTreeMap::from([("native".into(), native)]).into(),
                    };
                    details.insert("failed_tick".into(), next.into());
                    details.insert("reports".into(), Value::List(reports));
                    return Err(NexusError { details: Value::Map(details), ..e });
                }
            }
        }
    }

    /// One coordinated tick called for in `caller`'s name. Only the clock owner authorizes a tick (NEXUS §11: "The
    /// clock owner shall authorize each target logical tick. Other services shall not advance it independently"):
    /// any other caller is refused (`NOT_AUTHORISED`) before anything is handed to the world.
    pub fn step_tick_as(&mut self, caller: &str, target: Tick, budget: usize) -> Result<Value> {
        // What the step itself hands the world (the commands due, a promoted actor's beliefs) is the tick's own, not
        // a host input of the record.
        self.rec_depth += 1;
        let r = self.step_tick_inner(caller, target, budget, None);
        self.rec_depth -= 1;
        r
    }

    /// One tick, B0 to B7 with the session's own work around the composition's step. While the session records, the
    /// composition's step is `step_tick_recorded` and the host's own observations of it go into the record beside it;
    /// in a replay (`replay`), the step is NEXUS's `Replay::step` and its divergence is handed back.
    fn step_tick_inner(&mut self, caller: &str, target: Tick, budget: usize, replay: Option<(&mut nexus::Replay<'_>, &mut Option<nexus::record::Divergence>)>) -> Result<Value> {
        // The host reads wakes, the commit marker and receipts after B3, even
        // on an error. Keep the entire step visible until those reads finish.
        let Some(keep) = self.coordinator_events else {
            return self.step_with_journals(caller, target, budget, replay);
        };
        self.composition.set_journal_retention(i64::MAX as usize)?;
        let result = self.step_with_journals(caller, target, budget, replay);
        self.composition.set_journal_retention(keep)?;
        result
    }

    fn step_with_journals(&mut self, caller: &str, target: Tick, budget: usize, replay: Option<(&mut nexus::Replay<'_>, &mut Option<nexus::record::Divergence>)>) -> Result<Value> {
        if let Some(owner) = self.composition.coordinator.clock_owner() {
            if owner != caller {
                return Err(NexusError::new(ErrorCode::NotAuthorised, format!("only clock owner {owner} may authorize ticks, not {caller}")));
            }
        }
        if target < self.composition.coordinator.tick() {
            return Err(NexusError::new(ErrorCode::PreconditionFailed, "target tick is in the past"));
        }
        // Do not skip schedule boundaries, wakes, deadlines or decisions. Refuse before B0 consumes input.
        // A world already ahead after a partial commit must still be allowed to finish its own tick.
        if target > self.stepped_tick.saturating_add(1) && target > self.tick() {
            return Err(NexusError::new(ErrorCode::PreconditionFailed, "step_tick cannot skip logical ticks; use advance_to"));
        }
        self.pin_story_frontier()?;
        // The commit boundary of what an executor dispatched (NEXUS §9, §14; I-14): before the world advances, an
        // operation whose lease or execution authority no longer stands is withdrawn from it, with or without an agency.
        self.fence_dispatched()?;
        // B0: the commands due by this tick are handed to the world now that the tick is authorized, in tick order
        // and in the order they were given. One the world will not take is answered with its refusal.
        let later = self.due_commands.split_off(&(target + 1));
        for c in std::mem::replace(&mut self.due_commands, later).into_values().flatten() {
            if let Err(e) = self.submit(&c) {
                let id = c.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                self.host_commands.push((id.clone(), Receipt::rejected(&id, &e).to_value()));
            }
        }
        // Clear prior tick's authority receipts before retrying any deferred decision-authority registrations so a
        // recovery tick reports the registrations it makes once (and subsequent ticks report none).
        self.authority_receipts.clear();
        // Retry any world decision-authority registrations or rule promotion beliefs deferred by a prior transient
        // world outage (or restored from a checkpoint without mutating the world on load; NEXUS §18, §19).
        #[cfg(feature = "animus")]
        self.retry_pending_promotions();
        // Where the coordinator's journal and world tick stand: the wakes this tick spends (and whether B3 committed
        // this step) are journaled after `coordinator_from`, and `was_retry` distinguishes a retry of an already-
        // committed tick from a fresh advance.
        let coordinator_from = Provider::get_frontier(&self.composition, nexus::journal::COORDINATOR).map(|f| f.cursor).unwrap_or(0);
        let was_retry = self.tick() == target;
        #[cfg(feature = "animus")]
        if let Some(a) = self.agency.as_mut() {
            a.collected = false;
            a.shown.clear();
            a.allowed_host_ops.clear();
            // Many actions perform one command: whether an actor may have it carried out is asked once a command.
            let ops: std::collections::BTreeSet<&str> = if a.claimed.is_empty() {
                Default::default()
            } else {
                a.kernel
                    .actions
                    .iter()
                    .map(|act| if a.route == ActionRoute::Performs { a.performs.get(&act.id).map_or(act.id.as_str(), |p| p.command.as_str()) } else { act.id.as_str() })
                    .collect()
            };
            for (actor, executor) in &a.claimed {
                for &op in &ops {
                    if self.composition.authorise_execution(executor, Some(actor), op).is_ok() {
                        a.allowed_host_ops.insert((actor.clone(), op.to_string()));
                    }
                }
            }
        }
        #[cfg(feature = "animus")]
        let agency: Option<&mut dyn DecisionCollector> = self.agency.as_mut().map(|a| a as &mut dyn DecisionCollector);
        #[cfg(not(feature = "animus"))]
        let agency: Option<&mut dyn DecisionCollector> = None;
        // A narrative the host holds out after a failure is not handed to the composition: no result is returned to
        // it at B4, no epoch is asked of it at B5 and nothing is routed for it at B6; what it is owed waits.
        #[cfg(feature = "omen")]
        let narrative_held = self.held_parts.contains(nexus::ScheduledPart::Narrative.as_str());
        #[cfg(feature = "omen")]
        let narrative: Option<&mut dyn NarrativeRunner> = self.narrative.as_mut().filter(|_| !narrative_held).map(|n| n as &mut dyn NarrativeRunner);
        #[cfg(not(feature = "omen"))]
        let narrative: Option<&mut dyn NarrativeRunner> = None;
        let steps_before = self.recorder.as_ref().map(|r| r.run.entries.len());
        let stepped = if let Some((replay, divergence)) = replay {
            let r = replay.step(&mut self.composition, &mut self.world, agency, narrative, None)?;
            *divergence = r.divergence;
            r.result
        } else if let Some(rec) = self.recorder.as_mut() {
            self.composition.step_tick_recorded(Some(caller), &mut self.world, agency, narrative, &self.observer, target, budget, &mut rec.run)
        } else {
            self.composition.step_tick_as(caller, &mut self.world, agency, narrative, &self.observer, target, budget)
        };
        // The entry of the run the composition recorded this step at, where it recorded one.
        let recorded_at = steps_before.zip(self.recorder.as_ref().map(|r| r.run.entries.len())).filter(|(was, now)| now > was).map(|(_, now)| now - 1);
        let mut report = match stepped {
            Ok(r) => r,
            Err(e) => {
                // Determine authoritatively from the coordinator journal whether B3 committed THIS step (valid both on
                // initial ticks and on retry ticks where `self.tick()` was already at `target`).
                let b3_committed = Provider::read_events(
                    &self.composition,
                    nexus::journal::COORDINATOR,
                    coordinator_from,
                    None,
                    &nexus::EventFilter::of_type(nexus::coordinator::event::TICK_COMMITTED),
                    &self.observer,
                    1,
                )
                .map(|p| !p.events.is_empty())
                .unwrap_or(false);
                if !b3_committed {
                    // B3 did not commit: roll back any provisional held intents that escaped before commit as well
                    // (NEXUS §11, I-08) and drop uncommitted B2 state.
                    #[cfg(feature = "animus")]
                    if let Some(a) = self.agency.as_mut() {
                        if let Some(prev) = a.pending_host_intents.take() {
                            a.host_intents = prev;
                        }
                        a.refused.clear();
                        a.last_intents.clear();
                    }
                } else {
                    // B3 committed before B4, B5, or B6 failed: apply every post-B3 reconciliation `after_tick`
                    // applies, once (SYS-08, NEXUS §11, §12.2, §13, §18, ED-A020).
                    self.settle_transitions();
                    #[cfg(feature = "animus")]
                    {
                        self.reconcile_refused_intents();
                        self.reconcile_committed_intents(coordinator_from);
                        self.reconcile_promotion_beliefs();
                        let _ = self.reconcile_promotions(false);
                    }
                }
                // Reconcile `dispatched` against the world's receipts: if B3 committed before B4, B5, or B6 failed, any
                // operation the world has already answered is retired here as in `after_tick`, so it neither persists
                // in `save()` nor deadlocks `fence_dispatched` on subsequent ticks (SYS-08, NEXUS §11, §18).
                self.reconcile_dispatched();
                if let Some(entry) = recorded_at {
                    self.record_host_step(entry, None);
                }
                // The wakes this tick was for are still owed: the composition takes a wake only when the tick commits.
                return Err(e);
            }
        };
        self.stepped_tick = target;
        self.woken = self.wakes_spent(coordinator_from);
        // An agency the composition did not ask at this tick (its scope suspended, or not due) returned and refused
        // nothing: what it last returned was the last tick's.
        #[cfg(feature = "animus")]
        if let Some(a) = self.agency.as_mut() {
            if !a.collected {
                a.refused.clear();
                a.last_intents.clear();
            }
        }
        // Capture B4 deliveries before after_tick fills in status for display.
        #[cfg(all(feature = "edict", feature = "animus"))]
        self.acknowledge_agency(&report)?;
        let promoted = self.after_tick(&mut report, budget, was_retry);
        let value = self.report_value(&report, &promoted);
        self.transition_answers.clear();
        if let Some(entry) = recorded_at {
            self.record_host_step(entry, Some(&value));
        }
        self.raise_wakes(&report);
        self.pin_story_frontier()?;
        Ok(value)
    }

    /// Whether an optional part took part in the tick just stepped: the agency was asked at B2; the narrative's
    /// epoch ran at B5.
    fn took_part(&self, part: &str, report: &TickReport) -> bool {
        match nexus::ScheduledPart::parse(part) {
            #[cfg(feature = "animus")]
            Some(nexus::ScheduledPart::Agency) => self.agency.as_ref().map_or(false, |a| a.collected),
            Some(nexus::ScheduledPart::Narrative) => report.narrative_epoch.is_some(),
            _ => false,
        }
    }

    /// A wake owed to a part for the next tick: the composition's (`Composition::wake`), which keeps it until a tick
    /// that commits takes it, in its checkpoint too, and does not owe one reason twice.
    fn owe_wake(&mut self, part: &str, reason: String) {
        if let Some(p) = nexus::ScheduledPart::parse(part) {
            self.composition.wake(p, reason);
        }
    }

    /// The wakes the tick just stepped spent, by part: what the composition journaled as `coordinator.part_woken`
    /// after `from` on its own journal.
    fn wakes_spent(&self, from: u64) -> BTreeMap<String, Vec<String>> {
        let filter = nexus::EventFilter::of_type(nexus::coordinator::event::PART_WOKEN);
        let page = Provider::read_events(&self.composition, nexus::journal::COORDINATOR, from, None, &filter, &self.observer, usize::MAX).map(|p| p.events).unwrap_or_default();
        let mut woken: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for e in page {
            let Some(part) = e.payload.get("part").and_then(Value::as_str) else { continue };
            let reasons = e.payload.get("reasons").and_then(Value::as_list).unwrap_or(&[]).iter().filter_map(Value::as_str).map(str::to_string);
            woken.entry(part.to_string()).or_default().extend(reasons);
        }
        woken
    }

    /// After a tick: the wakes the next tick is owed. Each world event the tick committed whose type the wake policy
    /// names for a part wakes that part for the next tick (NX-02: "A change that requires an earlier evaluation wakes
    /// the affected component according to the policy"). The agency decides before the world commits, so a change
    /// committed in a tick is always the next tick's to decide on; the narrative evaluates after the commit, so a
    /// narrative that took part in the tick has evaluated the change already and is not woken for it. A wake owed to a
    /// part the tick did not pass (one held out after a failure) is the composition's to keep until a tick the part
    /// takes part in (nexus 59c4dc8), so the session owes nothing again.
    fn raise_wakes(&mut self, report: &TickReport) {
        let policy = self.wake_policy.clone();
        for e in &report.world_events {
            for (part, types) in &policy {
                if !types.contains(&e.event_type) {
                    continue;
                }
                if part == nexus::ScheduledPart::Narrative.as_str() && self.took_part(part, report) {
                    continue;
                }
                self.owe_wake(part, format!("{} {}", e.event_type, e.event_id));
            }
        }
    }

    /// Applies any unapplied B2 `performs`-refused intent receipts (`Agency::refused`) to ANIMUS once (marking each
    /// `applied = true`). Shared by [`after_tick`](Self::after_tick) and `step_tick_inner`'s post-B3 error path so a
    /// tick that committed at B3 and then failed at B4, B5, or B6 never leaves a refused intent stranded open in
    /// ANIMUS or wipes it on the retry tick's B2 (SYS-08, NEXUS §11, §18).
    #[cfg(feature = "animus")]
    fn reconcile_refused_intents(&mut self) {
        let Some(a) = self.agency.as_mut() else { return };
        if a.pending_host_intents.is_some() {
            // `commit_decisions` has not yet committed this tick's provisional intents; keep `refused` until it does.
            return;
        }
        let refused = a.refused.clone();
        for r in &refused {
            if r.applied {
                continue;
            }
            let applied = DecisionCollector::apply_outcome(a, &r.receipt).is_ok();
            if let Some(x) = a.refused.iter_mut().find(|x| x.intent.operation_id == r.intent.operation_id) {
                x.applied = applied;
            }
        }
    }

    /// Reconciles terminal outcome receipts for B2->B3 agency intents (`Agency::last_intents`) on `step_tick_inner`'s
    /// post-B3 error path (SYS-08, NEXUS §11, §12.2, §19):
    /// - When B4 event delivery has already run (`barrier > B4DeliverEvents`, or `a.shown` is non-empty), applies any
    ///   terminal world receipts to ANIMUS (idempotent with NEXUS's B4 `pending_outcomes`) and records their telemetry
    ///   in `self.outcomes` once (including any intent rejected locally by NEXUS at B3 via
    ///   `coordinator.receipt_delivered`).
    /// - When B4 failed before `observe_events` ran (`barrier == B4DeliverEvents` and `a.shown` is empty), intents
    ///   queued in NEXUS's `pending_outcomes` stay there so recovery delivers committed world events before outcomes
    ///   in the exact uninterrupted `observation_queue` order (with `after_tick` recording their `final_receipts` into
    ///   `self.outcomes` once), while any intent already closed synchronously at B3 still gets its telemetry recorded
    ///   here once.
    #[cfg(feature = "animus")]
    fn reconcile_committed_intents(&mut self, coordinator_from: u64) {
        let now = self.tick();
        let b4_events_delivered = self.composition.coordinator.barrier() as u8 > nexus::Barrier::B4DeliverEvents as u8
            || self.agency.as_ref().is_some_and(|a| !a.shown.is_empty());
        let intents = match self.agency.as_mut() {
            Some(a) if a.pending_host_intents.is_none() => std::mem::take(&mut a.last_intents),
            _ => return,
        };
        if intents.is_empty() {
            return;
        }
        let coord_receipts: BTreeMap<String, (Status, Option<ErrorCode>)> = Provider::read_events(
            &self.composition,
            nexus::journal::COORDINATOR,
            coordinator_from,
            None,
            &nexus::EventFilter::of_type(nexus::coordinator::event::RECEIPT_DELIVERED),
            &self.observer,
            usize::MAX,
        )
        .map(|p| {
            p.events
                .into_iter()
                .filter_map(|e| {
                    let op = e.payload.get("operation_id").and_then(Value::as_str)?.to_string();
                    let status = Status::parse(e.payload.get("status").and_then(Value::as_str)?)?;
                    let code = e.payload.get("code").and_then(Value::as_str).and_then(ErrorCode::parse);
                    Some((op, (status, code)))
                })
                .collect()
        })
        .unwrap_or_default();

        for intent in intents {
            let already_terminal_in_kernel = self
                .agency
                .as_ref()
                .and_then(|a| a.kernel.intents.get(&intent.operation_id))
                .is_some_and(|i| i.status.is_terminal());
            if !b4_events_delivered && !already_terminal_in_kernel {
                // Still awaiting B4 `observe_events` -> NEXUS `pending_outcomes` delivery on recovery.
                continue;
            }
            let answer = match Provider::status(&self.world, &intent.operation_id) {
                Ok(r) if r.status.is_terminal() => Some(r),
                _ => coord_receipts.get(&intent.operation_id).and_then(|(status, code)| {
                    if !status.is_terminal() {
                        return None;
                    }
                    let mut r = Receipt::new(&intent.operation_id, *status);
                    r.code = *code;
                    Some(r)
                }),
            };
            let Some(answer) = answer else { continue };
            let Some(a) = self.agency.as_mut() else { break };
            if b4_events_delivered {
                let _ = DecisionCollector::apply_outcome(a, &answer);
            }
            if let Some(record) = outcome_record(&a.kernel, &answer, now, Value::Null) {
                self.outcomes.push(record, self.limits.max_retained_outcomes);
            }
        }
    }

    /// Submits rule-declared promotion beliefs queued during B4 (`Agency::promotion_beliefs`). Commands whose
    /// submission fails transiently with `ProviderUnavailable` are retained in `promotion_beliefs` (restored on `load`
    /// without mutating the world) for retry at the start of the next `step_tick` before B2.
    #[cfg(feature = "animus")]
    fn reconcile_promotion_beliefs(&mut self) {
        let commands = self.agency.as_mut().map(|a| std::mem::take(&mut a.promotion_beliefs)).unwrap_or_default();
        let mut retry = Vec::new();
        for c in commands {
            if let Err(e) = self.submit(&c) {
                if e.code == ErrorCode::ProviderUnavailable {
                    retry.push(c);
                }
            }
        }
        if !retry.is_empty() {
            if let Some(a) = self.agency.as_mut() {
                a.promotion_beliefs.extend(retry);
            }
        }
    }

    /// Registers actors promoted during B4 (`Agency::promoted`) with `self.actors`, `Composition`
    /// (`register_decision_controller`, `register_identity`), `self.identities`, and the world
    /// (`register_decision_authority`, ED-A020). Shared by [`after_tick`](Self::after_tick) and `step_tick_inner`'s
    /// post-B3 error path so a B5 or B6 failure after B4 promotion never leaves promoted actors unregistered live or
    /// across `save()`/`load()` (SYS-08, NEXUS §7, §13, §18). Any `register_decision_authority` call that fails
    /// transiently with `ProviderUnavailable` is queued in `pending_decision_authorities` (restored on `load` without
    /// mutating the world) for retry at the start of the next `step_tick` before B2.
    #[cfg(feature = "animus")]
    fn reconcile_promotions(&mut self, clear_problems: bool) -> Vec<(String, String, String)> {
        let mut promoted = Vec::new();
        let mut with_world: Vec<(String, String)> = Vec::new();
        // A registration of a promoted actor that is refused is reported in the tick's report
        // (`promotion_problems`), never dropped: an identity the composition refuses would leave B3 unable to know
        // the actor by its world entity (NEXUS 13: "Preserve entity identity"; NEXUS 7: one controller per actor).
        let problem = |actor: &str, entity: &str, call: &str, e: &NexusError| {
            Value::map([("actor", actor.into()), ("entity", entity.into()), ("call", call.into()), ("code", e.code.as_str().into()), ("message", e.message.as_str().into())])
        };
        if clear_problems {
            self.promotion_problems.clear();
        }
        if let Some(a) = self.agency.as_mut() {
            promoted = std::mem::take(&mut a.promoted);
            if !promoted.is_empty() && !clear_problems {
                self.promotion_problems.clear();
            }
            let controller = Provider::describe(&a.kernel).instance_id;
            for (actor, _, _) in &promoted {
                if !self.actors.contains(actor) {
                    self.actors.push(actor.clone());
                    let entity = a.entity_of(actor);
                    if let Err(e) = self.composition.register_decision_controller(actor, &controller) {
                        self.promotion_problems.push(problem(actor, &entity, "register_decision_controller", &e));
                    }
                    if entity != *actor {
                        match self.composition.register_identity(actor, &entity) {
                            Ok(()) => {
                                self.identities.insert(entity.clone(), actor.clone());
                            }
                            Err(e) => self.promotion_problems.push(problem(actor, &entity, "register_identity", &e)),
                        }
                    }
                    with_world.push((actor.clone(), controller.clone()));
                }
            }
        }
        // A new actor's decision authority goes to the world too (ED-A020).
        for (actor, controller) in with_world {
            if let Err(e) = self.register_decision_authority(&actor, &controller) {
                let entity = self.agency.as_ref().map_or_else(|| actor.clone(), |a| a.entity_of(&actor));
                self.promotion_problems.push(problem(&actor, &entity, "register_decision_authority", &e));
                if e.code == ErrorCode::ProviderUnavailable && !self.pending_decision_authorities.contains(&actor) {
                    self.pending_decision_authorities.push(actor);
                }
            }
        }
        promoted
    }

    /// Retries any promoted actors' world decision-authority registrations or rule promotion beliefs that were
    /// deferred by a transient `ProviderUnavailable` error during a prior post-B3 failure.
    #[cfg(feature = "animus")]
    fn retry_pending_promotions(&mut self) {
        if !self.pending_decision_authorities.is_empty() {
            let controller = self.agency.as_ref().map(|a| Provider::describe(&a.kernel).instance_id);
            if let Some(controller) = controller {
                let pending = std::mem::take(&mut self.pending_decision_authorities);
                let mut still_pending = Vec::new();
                for actor in pending {
                    if self.agency.as_ref().is_some_and(|a| a.decision_epochs.contains_key(&actor)) {
                        continue;
                    }
                    if let Err(e) = self.register_decision_authority(&actor, &controller) {
                        if e.code == ErrorCode::ProviderUnavailable {
                            still_pending.push(actor);
                        }
                    }
                }
                self.pending_decision_authorities = still_pending;
            }
        }
        if self.agency.as_ref().is_some_and(|a| !a.promotion_beliefs.is_empty()) {
            self.reconcile_promotion_beliefs();
        }
    }

    /// What the composition leaves to the host after a tick: the world's final answer to a queued intent as the
    /// agency's outcome (NEXUS §12.2), the cursor the agency was shown up to, the open narrative requests, the
    /// actors promoted at B4, and the end of the read resumption after a restore.
    fn after_tick(&mut self, report: &mut TickReport, budget: usize, was_retry: bool) -> Vec<(String, String, String)> {
        // What the actors promoted by the declarations start knowing goes to the world as their beliefs, now that the
        // agency has been shown the tick: the world answers in its next tick.
        #[cfg(feature = "animus")]
        self.reconcile_promotion_beliefs();
        // The world's answer to each command the host submitted since the last tick: the one it gave at submit when
        // that was final, else what the world says now (a command still queued is asked again after the next tick).
        self.host_receipts.clear();
        for (id, at_submit) in std::mem::take(&mut self.host_commands) {
            let last = self.forwarded_intents.get_mut(&id);
            let status = if receipt_terminal(&at_submit) { None } else { Some(Provider::status(&self.world, &id)) };
            let (answer, pending) = match status {
                Some(Ok(r)) => (r.to_value(), !r.status.is_terminal()),
                // Losing contact after submission says nothing about the outcome (NEXUS §9, I-13).
                Some(Err(e)) if last.is_some() => (reconciling(&id, e).to_value(), true),
                _ => (at_submit, false),
            };
            if let Some(last) = last {
                *last = answer.clone();
            }
            if pending {
                self.host_commands.push((id, answer));
            } else {
                self.dispatched.remove(&id);
                self.host_receipts.push(answer);
            }
        }
        // A change of representation the world has now answered is finished, or undone, in the agency at this same
        // committed boundary (NEXUS §13).
        self.settle_transitions();
        #[cfg(feature = "animus")]
        self.reconcile_refused_intents();
        #[cfg(feature = "animus")]
        let now = self.tick();
        #[cfg(feature = "animus")]
        if let Some(a) = self.agency.as_mut() {
            // The telemetry holds every action outcome, whoever carried the action out (NEXUS §19): the world's answers
            // to the agency's actions are recorded as they become final, in the schema the host's reports use.
            let max_retained = self.limits.max_retained_outcomes;
            for r in report.submitted_receipts.iter_mut() {
                if r.status.is_terminal() {
                    if let Some(record) = outcome_record(&a.kernel, r, now, Value::Null) {
                        self.outcomes.push(record, max_retained);
                    }
                    continue;
                }
                if let Ok(answer) = Provider::status(&self.world, &r.operation_id) {
                    if answer.status.is_terminal() {
                        let _ = DecisionCollector::apply_outcome(a, &answer);
                        if let Some(record) = outcome_record(&a.kernel, &answer, now, Value::Null) {
                            self.outcomes.push(record, max_retained);
                        }
                        *r = answer;
                    }
                }
            }
            for r in &report.final_receipts {
                if r.status.is_terminal() {
                    if let Some(record) = outcome_record(&a.kernel, r, now, Value::Null) {
                        self.outcomes.push(record, max_retained);
                    }
                }
            }
        }
        // The coordinated tick has already run, so clear any restore-time read clamp before reading host-facing
        // committed events below.
        self.world.resume.set(None);
        // The cursor the agency was shown up to moves with what it was shown; an agency that waited was shown nothing,
        // and the composition's own cursor waits for it (NEXUS §10: "Apply each event once per consumer scope").
        #[cfg(feature = "animus")]
        let agency_waited = self.agency.as_ref().map_or(false, |a| !a.collected);
        #[cfg(not(feature = "animus"))]
        let agency_waited = false;
        let composition_world_cursor = |composition: &nexus::Composition| -> u64 {
            composition
                .checkpoint()
                .get("payload")
                .and_then(|p| p.get("world_cursor"))
                .and_then(Value::as_int)
                .and_then(|c| u64::try_from(c).ok())
                .unwrap_or(0)
        };
        if agency_waited {
            // The composition read the journal again from the waiting cursor; the host is shown what this tick
            // committed, read from where its own reports stopped.
            report.world_events = Provider::read_events(&self.world, nexus::journal::WORLD, self.reported_cursor, None, &nexus::EventFilter::any(), &self.observer, budget).map(|p| p.events).unwrap_or_default();
            // On a retry tick whose prior attempt ran a woken agency at B4 before failing at B5/B6, keep
            // `self.world_cursor` in sync with the composition's delivered cursor without hashing on normal ticks.
            if was_retry && report.history_gap.is_none() {
                self.world_cursor = self.world_cursor.max(composition_world_cursor(&self.composition));
            }
        } else {
            for e in &report.world_events {
                self.world_cursor = self.world_cursor.max(e.sequence);
            }
            // What the host was shown while the agency waited is not shown to it again when the agency catches up.
            let seen = self.reported_cursor;
            report.world_events.retain(|e| e.sequence > seen);
            // If a prior failed attempt of this tick (B5 or B6 failure after B4 delivered events to an active agency)
            // already advanced `composition.world_cursor` past `self.reported_cursor`, B4 on the retry read an empty
            // (or partial) tail. Recover the unreported committed events in `(seen, delivered_cursor]` into
            // `report.world_events` so the tick report, cursors, and `raise_wakes` match the uninterrupted tick
            // (SYS-08, NEXUS §10, §11).
            let report_max = report.world_events.iter().map(|e| e.sequence).max().unwrap_or(seen);
            let frontier_cursor = report.world_frontier.as_ref().map(|f| f.cursor).unwrap_or(0);
            let missing_prefix = report.world_events.first().is_some_and(|e| e.sequence > seen + 1);
            if report.history_gap.is_none() && (frontier_cursor > report_max || missing_prefix) {
                let delivered_cursor = composition_world_cursor(&self.composition);
                if delivered_cursor > seen {
                    let backfill = Provider::read_events(
                        &self.world,
                        nexus::journal::WORLD,
                        seen,
                        Some(delivered_cursor),
                        &nexus::EventFilter::any(),
                        &self.observer,
                        usize::MAX,
                    )
                    .map(|p| p.events)
                    .unwrap_or_default();
                    if !backfill.is_empty() {
                        let existing: std::collections::BTreeSet<u64> = report.world_events.iter().map(|e| e.sequence).collect();
                        let mut merged: Vec<nexus::Shared<nexus::Event>> = backfill
                            .into_iter()
                            .filter(|e| e.sequence > seen && !existing.contains(&e.sequence))
                            .collect();
                        merged.append(&mut report.world_events);
                        merged.sort_by_key(|e| e.sequence);
                        report.world_events = merged;
                    }
                    self.world_cursor = self.world_cursor.max(delivered_cursor);
                }
            }
        }
        for e in &report.world_events {
            self.reported_cursor = self.reported_cursor.max(e.sequence);
        }
        for r in &report.routed_requests {
            let Some(rid) = r.get("request_id") else { continue };
            if r.get("status").is_some() {
                self.outstanding.retain(|o| o.get("request_id") != Some(rid));
            } else if !self.outstanding.iter().any(|o| o.get("request_id") == Some(rid)) {
                self.outstanding.push(r.clone());
            }
        }
        #[cfg(feature = "animus")]
        let promoted = self.reconcile_promotions(true);
        #[cfg(not(feature = "animus"))]
        let promoted: Vec<(String, String, String)> = Vec::new();
        promoted
    }

    /// The tick report as data, with each intent the agency returned at B2 beside the receipt the world gave it at B3
    /// (or its final answer), the intents held for the host, and the actors promoted at B4. Each intent is shown by
    /// [`intent_shown`]: its own parameters, and its trace beside them.
    fn report_value(&self, report: &TickReport, promoted: &[(String, String, String)]) -> Value {
        let mut submitted = Vec::new();
        #[cfg(feature = "animus")]
        for (i, r) in report.submitted_receipts.iter().enumerate() {
            let intent = self.agency.as_ref().and_then(|a| a.last_intents.get(i)).map(intent_shown).unwrap_or(Value::Null);
            submitted.push(Value::map([("intent", intent), ("receipt", r.to_value())]));
        }
        #[cfg(not(feature = "animus"))]
        for r in &report.submitted_receipts {
            submitted.push(Value::map([("intent", Value::Null), ("receipt", r.to_value())]));
        }
        let promoted = Value::List(promoted.iter().map(|(actor, individual, ev)| Value::map([("actor", actor.as_str().into()), ("individual", individual.as_str().into()), ("event_id", ev.as_str().into())])).collect());
        #[cfg(feature = "animus")]
        let refused = Value::List(self.agency.iter().flat_map(|a| a.refused.iter()).map(|r| Value::map([("intent", intent_shown(&r.intent)), ("performs", r.performs.as_str().into()), ("receipt", r.receipt.to_value()), ("applied", r.applied.into())])).collect());
        #[cfg(not(feature = "animus"))]
        let refused = Value::List(Vec::new());
        let mut v = Value::map([
            ("tick", report.tick.into()),
            ("world_frontier", report.world_frontier.as_ref().map(frontier_value).unwrap_or(Value::Null)),
            ("submitted", Value::List(submitted)),
            ("refused", refused),
            ("world_events", Value::List(report.world_events.iter().map(|e| e.to_value()).collect())),
            ("narrative_epoch", report.narrative_epoch.clone().unwrap_or(Value::Null)),
            ("narrative_requests", Value::List(report.narrative_requests.clone())),
            ("routed_requests", Value::List(report.routed_requests.clone())),
            ("host_intents", self.host_intents()),
            ("host_receipts", Value::List(self.host_receipts.clone())),
            ("promoted", promoted),
            ("decision_authorities", Value::List(self.authority_receipts.clone())),
            ("ran", self.ran_value(report)),
        ]);
        if !self.transition_answers.is_empty() {
            if let Value::Map(m) = &mut v {
                m.insert("representation".into(), Value::List(self.transition_answers.clone()));
            }
        }
        if !self.promotion_problems.is_empty() {
            if let Value::Map(m) = &mut v {
                m.insert("promotion_problems".into(), Value::List(self.promotion_problems.clone()));
            }
        }
        v
    }

    /// Which optional parts took part in the tick (NEXUS §11, §20): `{agency: {ran, shown}, narrative: {ran}}` for
    /// the parts present. The agency ran when the composition asked it at B2; `shown` is the sequences of the world
    /// events it was handed at B4, in order (after a wait, every event it waited for). The narrative ran when its
    /// epoch was processed at B5.
    fn ran_value(&self, report: &TickReport) -> Value {
        #[allow(unused_mut)]
        let mut m: BTreeMap<nexus::Text, Value> = BTreeMap::new();
        // What woke a part that took part: the wakes this tick was stepped with (none when it ran on its interval).
        let woken_by = |part: &str, ran: bool| Value::List(self.woken.get(part).filter(|_| ran).map(|l| l.iter().map(|r| r.as_str().into()).collect()).unwrap_or_default());
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            m.insert("agency".into(), Value::map([("ran", a.collected.into()), ("shown", Value::List(a.shown.iter().map(|s| (*s as i64).into()).collect())), ("woken_by", woken_by("agency", a.collected))]));
        }
        #[cfg(feature = "omen")]
        if self.narrative.is_some() {
            let ran = report.narrative_epoch.is_some();
            m.insert("narrative".into(), Value::map([("ran", ran.into()), ("woken_by", woken_by("narrative", ran))]));
        }
        let _ = (report, &woken_by);
        Value::Map(m.into())
    }

    // ------------------------------------------------------------------------- multi-rate scheduling (NEXUS §11)

    /// The interval an optional part takes part at: every `every_n_ticks` logical ticks, counted from `offset`
    /// (NEXUS §11; `nexus::PartSchedule`). `part` is `agency` or `narrative`; the world advances with every tick the
    /// clock authorizes and has no interval of its own. A part that is not due in a tick is asked nothing in it: the
    /// agency's world events wait for its next tick, where it is handed each once; the narrative's epoch, the results
    /// owed to it and its requests wait for its next. The default, and `set_schedule(part, 1, 0)`, is every tick.
    pub fn set_schedule(&mut self, part: &str, every_n_ticks: u64, offset: Tick) -> Result<Value> {
        self.rec_input("set_schedule", || Value::map([("part", part.into()), ("every_n_ticks", (every_n_ticks as i64).into()), ("offset", offset.into())]), |s| s.set_schedule_inner(part, every_n_ticks, offset))
    }

    fn set_schedule_inner(&mut self, part: &str, every_n_ticks: u64, offset: Tick) -> Result<Value> {
        let p = nexus::ScheduledPart::parse(part).ok_or_else(|| bad(format!("an interval is set for agency or narrative, not {part:?}: the world advances with the clock")))?;
        self.part_scope(part)?;
        let schedule = nexus::PartSchedule::with_offset(every_n_ticks, offset)?;
        self.composition.set_schedule(p, schedule.clone());
        let value = schedule.to_value();
        self.schedules.insert(part.to_string(), schedule);
        Ok(value)
    }

    /// The configured intervals, `{part: {every_n_ticks, offset}}`; a part not named takes part in every tick.
    pub fn schedules(&self) -> Value {
        Value::Map(self.schedules.iter().map(|(part, s)| (part.into(), s.to_value())).collect())
    }

    /// The wake policy of a part: the types of committed world event that require its evaluation ahead of its
    /// interval. When the world commits an event of one of them, the part takes part in the next tick whatever its
    /// interval, and the tick's report names the event under `ran.<part>.woken_by`. No types, no policy.
    pub fn set_wake_policy(&mut self, part: &str, event_types: &[String]) -> Result<Value> {
        self.rec_input("set_wake_policy", || Value::map([("part", part.into()), ("event_types", Value::List(event_types.iter().map(|t| t.as_str().into()).collect()))]), |s| s.set_wake_policy_inner(part, event_types))
    }

    fn set_wake_policy_inner(&mut self, part: &str, event_types: &[String]) -> Result<Value> {
        nexus::ScheduledPart::parse(part).ok_or_else(|| bad(format!("a wake policy is set for agency or narrative, not {part:?}")))?;
        self.part_scope(part)?;
        if event_types.is_empty() {
            self.wake_policy.remove(part);
        } else {
            self.wake_policy.insert(part.to_string(), event_types.iter().cloned().collect());
        }
        Ok(self.wake_policy())
    }

    /// The wake policy, `{part: [event types]}`.
    pub fn wake_policy(&self) -> Value {
        Value::Map(self.wake_policy.iter().map(|(part, types)| (part.into(), Value::List(types.iter().map(|t| t.as_str().into()).collect()))).collect())
    }

    /// The host's own wake: `part` takes part in the next tick whatever its interval (`Composition::wake`), and that
    /// tick's report names `reason`.
    pub fn wake(&mut self, part: &str, reason: &str) -> Result<Value> {
        self.rec_input("wake", || Value::map([("part", part.into()), ("reason", reason.into())]), |s| s.wake_inner(part, reason))
    }

    fn wake_inner(&mut self, part: &str, reason: &str) -> Result<Value> {
        self.part_scope(part)?;
        self.owe_wake(part, reason.to_string());
        Ok(Value::map([("part", part.into()), ("reason", reason.into())]))
    }

    /// A host command due at a logical tick: kept by the session and handed to the world, as `submit` hands one,
    /// when the clock authorizes `tick`, so that it takes effect in that tick however many ticks the host's frames
    /// cover. Its receipt is in that tick's report (`host_receipts`). A command without an id is given one that does
    /// not depend on when it was scheduled. A tick already stepped is refused.
    pub fn submit_at(&mut self, tick: Tick, command: &Value) -> Result<Value> {
        self.rec_input("submit_at", || Value::map([("tick", tick.into()), ("command", command.clone())]), |s| s.submit_at_inner(tick, command))
    }

    fn submit_at_inner(&mut self, tick: Tick, command: &Value) -> Result<Value> {
        self.check_profile_writable()?;
        let parsed = parse_host_command(command)?;
        if tick <= self.stepped_tick.max(self.tick()) {
            return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("tick {tick} is already committed: a command is scheduled for a tick to come")));
        }
        let mut c = command.as_map().cloned().unwrap_or_default();
        let total_due: usize = self.due_commands.values().map(Vec::len).sum();
        if let Some(explicit_id) = parsed.id {
            c.insert("id".into(), explicit_id.as_str().into());
            let candidate = Value::Map(c.into());
            for (&existing_tick, cmds) in &self.due_commands {
                for existing in cmds {
                    if existing.get("id").and_then(Value::as_str) == Some(explicit_id.as_str()) {
                        if existing_tick == tick && *existing == candidate {
                            return Ok(Value::map([("id", explicit_id.as_str().into()), ("due_tick", tick.into())]));
                        }
                        return Err(NexusError::new(
                            ErrorCode::DuplicateConflict,
                            format!("due command id {explicit_id} is already scheduled with a different payload or tick"),
                        ));
                    }
                }
            }
            if total_due >= self.limits.max_due_commands {
                return Err(NexusError::new(
                    ErrorCode::WorkLimitReached,
                    format!("due_commands queue reached max_due_commands ({})", self.limits.max_due_commands),
                ));
            }
            self.due_commands.entry(tick).or_default().push(candidate);
            return Ok(Value::map([("id", explicit_id.as_str().into()), ("due_tick", tick.into())]));
        }
        if total_due >= self.limits.max_due_commands {
            return Err(NexusError::new(
                ErrorCode::WorkLimitReached,
                format!("due_commands queue reached max_due_commands ({})", self.limits.max_due_commands),
            ));
        }
        let due = self.due_commands.entry(tick).or_default();
        let id = format!("host:due:{tick}:{}", due.len() + 1);
        c.insert("id".into(), id.as_str().into());
        due.push(Value::Map(c.into()));
        Ok(Value::map([("id", id.as_str().into()), ("due_tick", tick.into())]))
    }

    /// The commands waiting for their tick, `[{tick, command}]` in the order they will be handed to the world.
    pub fn due_commands(&self) -> Value {
        Value::List(self.due_commands.iter().flat_map(|(tick, l)| l.iter().map(move |c| Value::map([("tick", (*tick).into()), ("command", c.clone())]))).collect())
    }

    // ------------------------------------------------------------------------- failure isolation (NEXUS §20; I-23)

    /// The instance id of an optional part, by the name the composition's schedule gives it (`agency`, `narrative`).
    fn part_scope(&self, part: &str) -> Result<String> {
        let scope = match nexus::ScheduledPart::parse(part) {
            Some(nexus::ScheduledPart::Agency) => self.slots.agency.clone(),
            Some(nexus::ScheduledPart::Narrative) => self.slots.narrative.clone(),
            None => return Err(bad(format!("a part is agency or narrative, not {part:?}"))),
        };
        scope.ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, format!("no {part} in this session")))
    }

    /// The host holds a part that failed out of the ticks (NEXUS §20: "Suspend dependent scopes when providers fail.
    /// Continue independent scopes"; I-23): while it is held the agency is asked nothing and the world events not yet
    /// shown to it wait; the narrative is returned no result, asked no epoch and nothing is routed for it; the other
    /// parts complete their ticks. Nothing of the part's state, of the frontier it had reached or of who owns what
    /// changes. `part` is `agency` or `narrative`. The suspension is in the coordinator's record and the hold in the
    /// save. (A narrative the composition itself suspended for a gap in the world's events, I-15, is not held: it is
    /// asked its epoch at every tick and the first one without a gap resumes it.)
    pub fn suspend_part(&mut self, part: &str) -> Result<Value> {
        self.rec_input("suspend_part", || Value::map([("part", part.into())]), |s| s.suspend_part_inner(part))
    }

    fn suspend_part_inner(&mut self, part: &str) -> Result<Value> {
        let scope = self.part_scope(part)?;
        self.composition.coordinator.suspend_scope(&scope);
        self.held_parts.insert(part.to_string());
        Ok(Value::map([("part", part.into()), ("scope", scope.as_str().into()), ("suspended", true.into())]))
    }

    /// The host lets a suspended part take part again: at the next tick the agency is asked, and is shown every
    /// event it waited for, in order and once; the narrative is told what it is owed and its requests are routed.
    pub fn resume_part(&mut self, part: &str) -> Result<Value> {
        self.rec_input("resume_part", || Value::map([("part", part.into())]), |s| s.resume_part_inner(part))
    }

    fn resume_part_inner(&mut self, part: &str) -> Result<Value> {
        let scope = self.part_scope(part)?;
        self.composition.coordinator.resume_scope(&scope);
        self.held_parts.remove(part);
        Ok(Value::map([("part", part.into()), ("scope", scope.as_str().into()), ("suspended", false.into())]))
    }

    /// The parts whose scope the coordinator holds suspended: by the host, or the narrative by the composition
    /// itself while its epoch reports a gap in the world's event stream (I-15).
    pub fn suspended_parts(&self) -> Vec<String> {
        ["agency", "narrative"].iter().filter(|p| self.part_scope(p).map_or(false, |scope| self.composition.coordinator.is_scope_suspended(&scope))).map(|p| p.to_string()).collect()
    }

    /// A host command to the world, `{id?, type, params, actor?, effective_tick?, execution_epoch?}`: the world (the
    /// owner) validates and commits it; the receipt says what it did. Not `Composition::submit_as`: the host
    /// requests, it does not own. A command naming an actor is fenced by [`fence_actor_command`]
    /// (Self::fence_actor_command) before reaching the world: it authorises first (enforcing explicit
    /// `Composition::execution_assignment`, vocabulary-declared decision-state writes, active execution leases and any
    /// supplied `execution_epoch`, and `Composition::authorise_execution`) and returns the same defined
    /// `NOT_AUTHORISED` refusal with zero world submission whichever actor name (agent id or world entity) was given;
    /// only after authorisation passes is the intent rewritten for the world and validated/submitted there as it will
    /// be sent (NEXUS §7, §9, §13, §14).
    ///
    /// `{intent, executor, epoch, type?, params?}` is a host executor carrying out an intent held for the actor it
    /// claimed, under its lease: see [`submit_held_intent`](Self::submit_held_intent).
    pub fn submit(&mut self, command: &Value) -> Result<Value> {
        self.rec_input("submit", || Value::map([("command", command.clone())]), |s| s.submit_inner(command))
    }

    fn submit_inner(&mut self, command: &Value) -> Result<Value> {
        self.check_profile_writable()?;
        let Some(map) = command.as_map() else {
            return Err(bad("a command must be a JSON object"));
        };
        match map.get("intent") {
            None | Some(Value::Null) => {}
            #[cfg(feature = "animus")]
            Some(Value::Str(id)) if !id.is_empty() => return self.submit_held_intent(id, command),
            #[cfg(not(feature = "animus"))]
            Some(Value::Str(id)) if !id.is_empty() => {
                let _ = id;
                return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session"));
            }
            Some(_) => return Err(bad("command `intent` must be a non-empty string")),
        }
        let parsed = parse_host_command(command)?;
        let used_auto_id = parsed.id.is_none();
        let candidate_next_op = self.next_op + 1;
        let id = parsed.id.unwrap_or_else(|| format!("host:{}:{}", self.tick(), candidate_next_op));
        let mut intent = nexus::Intent {
            operation_id: id.clone(),
            issuer_id: HOST_ISSUER.into(),
            actor_ref: parsed.actor,
            action_type: parsed.action_type,
            schema_version: 1,
            effective_tick: parsed.effective_tick,
            expected_revisions: parsed.expected_revisions,
            execution_epoch: parsed.execution_epoch,
            parameters: parsed.parameters,
        };
        if let Some(corr) = parsed.correlation_id {
            intent = intent.with_correlation(corr);
        }
        if !parsed.causation_refs.is_empty() {
            intent = intent.with_causation(parsed.causation_refs);
        }
        let (intent, lease) = self.fence_actor_command(intent)?;
        let world_id = Provider::describe(&self.world).instance_id;
        if let Some(expected_rev) = intent.expected_revisions.get(&world_id) {
            let actual_rev = Provider::get_frontier(&self.world, nexus::journal::WORLD)?.revision;
            if actual_rev.0 != *expected_rev {
                return Err(NexusError::new(
                    ErrorCode::RevisionConflict,
                    format!("expected world revision {expected_rev}, world {world_id} is at {}", actual_rev.0),
                ));
            }
        }
        if self.host_commands.len() >= self.limits.max_host_commands {
            return Err(NexusError::new(
                ErrorCode::WorkLimitReached,
                format!("host_commands queue reached max_host_commands ({})", self.limits.max_host_commands),
            ));
        }
        let receipt = match Provider::submit(&mut self.world, &intent) {
            Ok(r) => r,
            Err(e) if e.code == ErrorCode::ProviderUnavailable => {
                // Unknown-outcome reconciliation (NEXUS §9, I-13, SYS-R04.T3): before failing a timed-out or
                // unavailable submit, query status to see if the world already accepted/committed the operation.
                match Provider::status(&self.world, &id) {
                    Ok(reconciled) => reconciled,
                    Err(_) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        };
        if used_auto_id {
            self.next_op = candidate_next_op;
        }
        let v = receipt.to_value();
        if let Some(lease) = lease.filter(|_| !receipt.status.is_terminal()) {
            self.dispatched.insert(id.clone(), lease);
        }
        self.host_commands.push((id, v.clone()));
        Ok(v)
    }

    /// Single execution-authority rule shared by [`Agency::collect_decisions`],
    /// [`fence_actor_command`](Self::fence_actor_command), [`submit_held_intent`](Self::submit_held_intent),
    /// [`fence_dispatched`](Self::fence_dispatched), and [`report_host_intent`](Self::report_host_intent) (NEXUS §7,
    /// §9, §14; AUTH-001, AUTH-005; I-14; Rule 2): asks NEXUS's composition (`Composition::authorise_execution`)
    /// whether `executor` may carry out `action_type` for `actor` across all registered actor names and any-actor
    /// assignments. An explicit operation execution assignment over `action_type` supersedes whole-actor
    /// `family::DECISIONS` (refusing any other executor, including a host holding a whole-actor claim), declared
    /// decision-state writes (`agent.beliefs` / `agent.goals`) remain under `Authority::Decision`, and all other
    /// actions fall back to whole-actor `family::DECISIONS` execution authority. Fails closed on empty `actor`,
    /// `executor`, or `action_type`.
    fn authorise_host_execution(&self, actor: &str, executor: &str, action_type: &str) -> Result<()> {
        self.composition.authorise_execution(executor, Some(actor), action_type)
    }

    /// Execution-authority rule for a non-agency entity or a session without an agency (Rule 1; NEXUS §7, §13, §14,
    /// AUTH-001, AUTH-005): resolves `named` through the composition's identities (`actor_names`) and enforces any
    /// explicit `Composition::execution_assignment` over `(named, action_type)` and any `family::DECISIONS` execution
    /// or decision grant standing on any linked name through [`authorise_host_execution`]
    /// (Self::authorise_host_execution), failing closed on empty names, unknown actors mapped in `identities`, or
    /// another holder, and permitting `HOST_ISSUER` only when genuinely unmanaged and unassigned.
    fn authorise_non_agency_execution(&self, named: &str, executor: &str, action_type: &str) -> Result<()> {
        if named.is_empty() || executor.is_empty() || action_type.is_empty() {
            return Err(NexusError::new(
                ErrorCode::NotAuthorised,
                "execution authority requires a non-empty executor, operation type, and actor name",
            ));
        }
        if self.composition.execution_assignment(Some(named), action_type).is_some() {
            return self.authorise_host_execution(named, executor, action_type);
        }
        if executor != HOST_ISSUER {
            return self.authorise_host_execution(named, executor, action_type);
        }
        // If `identities` maps `named` to an actor id unknown to the active agency, refuse rather than assume it is
        // an unmanaged world entity (NEXUS §13, AUTH-005).
        #[cfg(feature = "animus")]
        if self.agency.is_some() && self.identities.contains_key(named) && self.resolve_agency_actor(named).is_none() {
            return Err(NexusError::new(
                ErrorCode::NotAuthorised,
                format!("{named} resolves through identities to an unknown actor: execution by {executor} is refused (NEXUS 13, AUTH-005)"),
            ));
        }
        let (_, names) = self.actor_names(named);
        let has_decisions_grant = names.iter().any(|n| {
            self.composition
                .ownership
                .owner(nexus::ownership::family::DECISIONS, Authority::Execution, Some(n))
                .is_some()
                || self
                    .composition
                    .ownership
                    .owner(nexus::ownership::family::DECISIONS, Authority::Decision, Some(n))
                    .is_some()
        });
        if has_decisions_grant {
            return self.authorise_host_execution(named, executor, action_type);
        }
        // Also consult `authorise_host_execution` in case the composition itself holds an identity link carrying a
        // non-host holder.
        if let Err(e) = self.authorise_host_execution(named, executor, action_type) {
            if e.details.get("holder").is_some() {
                return Err(e);
            }
        }
        Ok(())
    }

    /// Whether `action_type` is declared by the session's vocabulary (`operation_scopes`) as writing only
    /// `nexus::ownership::family::AGENCY_UPDATES` (`agent.beliefs` / `agent.goals`), matching NEXUS's
    /// `Composition::writes_decision_state` (NEXUS §7, §15). Decided strictly from the vocabulary, never from who
    /// would be authorised to carry out the operation.
    #[cfg(feature = "animus")]
    fn writes_decision_state(&self, action_type: &str) -> bool {
        self.decision_state_ops.contains(action_type)
    }

    /// All names `named` goes by through the composition's identities (world entity <-> agent id, matching
    /// `Composition::names_of`; NEXUS §13, AUTH-005): returns `(canonical_actor, names)`.
    fn actor_names(&self, named: &str) -> (String, Vec<String>) {
        let canonical = self.identities.get(named).map_or(named, String::as_str).to_string();
        let mut names = vec![canonical.clone()];
        if let Some((entity, _)) = self.identities.iter().find(|(_, a)| a.as_str() == canonical.as_str()) {
            if !names.contains(entity) {
                names.push(entity.clone());
            }
        }
        #[cfg(feature = "animus")]
        if let Some(a) = self.agency.as_ref() {
            if a.kernel.agents.contains_key(&canonical) {
                let entity = a.entity_of(&canonical);
                if !names.contains(&entity) {
                    names.push(entity);
                }
            } else if let Some((id, r)) = a.kernel.agents.iter().find(|(id, r)| **id == named || r.entity_id() == named) {
                if !names.contains(id) {
                    names.push(id.clone());
                }
                let entity = r.entity_id().to_string();
                if !names.contains(&entity) {
                    names.push(entity);
                }
            }
        }
        if !names.iter().any(|n| n == named) {
            names.push(named.to_string());
        }
        (canonical, names)
    }

    /// Resolves `named` (agent id or world entity) to the active agency actor id through the composition's identities
    /// and the agency's registered agents (NEXUS §13, AUTH-005).
    #[cfg(feature = "animus")]
    fn resolve_agency_actor(&self, named: &str) -> Option<String> {
        let a = self.agency.as_ref()?;
        if let Some(mapped) = self.identities.get(named) {
            if a.kernel.agents.contains_key(mapped) {
                return Some(mapped.clone());
            }
        }
        if a.kernel.agents.contains_key(named) {
            return Some(named.to_string());
        }
        a.kernel
            .agents
            .iter()
            .find(|(_, r)| r.entity_id() == named)
            .map(|(id, _)| id.clone())
    }

    /// Resolves the whole-actor `family::DECISIONS` execution owner for `named` across every linked name in
    /// [`actor_names`](Self::actor_names).
    #[cfg(feature = "animus")]
    fn whole_actor_execution_holder(&self, named: &str) -> Option<&str> {
        let (_, names) = self.actor_names(named);
        names
            .iter()
            .find_map(|n| self.composition.ownership.owner(nexus::ownership::family::DECISIONS, Authority::Execution, Some(n)))
    }

    /// A forwarded held intent needs a terminal answer even if the provider temporarily loses its receipt.
    /// Called on `step_tick_inner`'s error path (so a B4 or B6
    /// failure after B3 committed retires completed ops immediately, matching `after_tick`) and upfront in
    /// [`fence_dispatched`](Self::fence_dispatched).
    fn reconcile_dispatched(&mut self) {
        let retired: Vec<String> = self
            .dispatched
            .keys()
            .filter(|id| match Provider::status(&self.world, id) {
                Ok(r) => r.status.is_terminal(),
                Err(e) => e.code == ErrorCode::UnknownReference && !self.forwarded_intents.contains_key(*id),
            })
            .cloned()
            .collect();
        for id in retired {
            self.dispatched.remove(&id);
        }
    }

    /// A host command that acts as an actor (its `actor` names an agency actor, its world entity, or any actor covered
    /// by an explicit operation execution assignment) (NEXUS 7 AUTH-001, AUTH-005: one controller per actor; NEXUS 9:
    /// "Validate an execution epoch at the actual commit boundary"; NEXUS 14: "Direct execution requires assigned
    /// authority and an executor"; I-14):
    /// - First checks `Composition::execution_assignment(Some(&named), &intent.action_type)` BEFORE any
    ///   `execution_epoch` check, refusing `NOT_AUTHORISED` with nothing sent whenever another holder owns an explicit
    ///   operation assignment over `(named, action_type)` (across all registered names and any-actor assignments, even
    ///   on a `HostWorld`, before B6 registers a partition, or when `execution_epoch` is supplied).
    /// - For an agency actor (resolved across agent id and world entity via [`resolve_agency_actor`]
    ///   (Self::resolve_agency_actor)): authorises FIRST and rewrites/submits to the world LAST (never validating the
    ///   un-rewritten `HOST_ISSUER` intent against the world's decision lease before authorisation). When
    ///   `HOST_ISSUER` holds an explicit operation assignment over `(actor, action_type)` (verified via
    ///   [`authorise_host_execution`](Self::authorise_host_execution)), it may execute without a whole-actor `claim`
    ///   (tracked in `dispatched` with `lease_fenced: false`). Otherwise, whether `action_type` is a decision-state
    ///   write is decided strictly from the vocabulary ([`writes_decision_state`](Self::writes_decision_state)), never
    ///   from who would be authorised to carry it out: `HOST_ISSUER` must hold the actor's active execution lease
    ///   (matching any supplied `execution_epoch`) AND pass
    ///   [`authorise_host_execution`](Self::authorise_host_execution). Any unauthorised command (including stale or
    ///   wrong `execution_epoch`, another lease/execution holder, or any declared decision-state write with or without
    ///   an epoch — unclaimed, claimed, or after `claim`+`release` — on EDICT and any `HostWorld` alike) returns the
    ///   same defined `NOT_AUTHORISED` refusal with structured authority/lease details and zero world submission
    ///   whichever actor name (agent id or world entity) was given. Only authorised commands are rewritten
    ///   (`issuer_id`, `actor_ref`, `execution_epoch`) for validation/submission by the world as they will be sent
    ///   (tracked in `dispatched` with `lease_fenced: true`).
    /// - For a non-agency entity or a session without an agency (Rule 1): verifies
    ///   [`authorise_non_agency_execution`](Self::authorise_non_agency_execution) and tracks the queued operation in
    ///   `dispatched` (`lease_fenced: false`) so [`fence_dispatched`](Self::fence_dispatched) cancels it if a
    ///   superseding assignment or B4 promotion takes over before `world.advance_to`.
    fn fence_actor_command(&self, intent: nexus::Intent) -> Result<(nexus::Intent, Option<Dispatched>)> {
        let Some(named) = intent.actor_ref.clone() else { return Ok((intent, None)) };
        let op_holder = self.composition.execution_assignment(Some(&named), &intent.action_type);
        if let Some(holder) = op_holder.filter(|h| *h != HOST_ISSUER) {
            let (canonical, _) = self.actor_names(&named);
            return Err(NexusError::new(
                ErrorCode::NotAuthorised,
                format!(
                    "{} executes {} as {named}, but execution authority over {} for {named} is assigned to {holder}, not {HOST_ISSUER} (NEXUS 14, AUTH-005); nothing is sent to the world",
                    intent.operation_id, intent.action_type, intent.action_type
                ),
            )
            .with_details(Value::map([
                ("operation_id", intent.operation_id.as_str().into()),
                ("action_type", intent.action_type.as_str().into()),
                ("actor", canonical.as_str().into()),
                ("named", named.as_str().into()),
                ("operation_holder", holder.into()),
            ])));
        }
        #[cfg(feature = "animus")]
        if let Some(actor) = self.resolve_agency_actor(&named) {
            let a = self.agency.as_ref().expect("resolve_agency_actor requires agency");
            if op_holder == Some(HOST_ISSUER) {
                self.authorise_host_execution(&actor, HOST_ISSUER, &intent.action_type)?;
                let action_type = intent.action_type.clone();
                let mut intent = intent;
                intent.issuer_id = Provider::describe(&a.kernel).instance_id;
                intent.actor_ref = Some(a.entity_of(&actor));
                intent.execution_epoch = a.decision_epochs.get(&actor).copied();
                return Ok((intent, Some(Dispatched { actor, executor: HOST_ISSUER.to_string(), epoch: 0, action_type, lease_fenced: false })));
            }
            let lease = a.kernel.fidelity.leases.current(&actor);
            let lease_ok = lease.map_or(false, |l| l.active && l.holder == HOST_ISSUER && intent.execution_epoch.map_or(true, |ep| ep == l.epoch));
            let auth = self.authorise_host_execution(&actor, HOST_ISSUER, &intent.action_type);
            if !lease_ok || auth.is_err() {
                let (_, names) = self.actor_names(&actor);
                let decides = names
                    .iter()
                    .find_map(|n| self.composition.ownership.owner(nexus::ownership::family::DECISIONS, Authority::Decision, Some(n)))
                    .unwrap_or("nobody")
                    .to_string();
                let executes = self.whole_actor_execution_holder(&actor).unwrap_or("nobody").to_string();
                let (holder, epoch) = lease.map_or((String::new(), 0), |l| (l.holder.clone(), l.epoch));
                let mut details = BTreeMap::from([
                    ("operation_id".into(), intent.operation_id.as_str().into()),
                    ("action_type".into(), intent.action_type.as_str().into()),
                    ("actor".into(), actor.as_str().into()),
                    ("named".into(), named.as_str().into()),
                    ("decision_controller".into(), decides.as_str().into()),
                    ("executor".into(), executes.as_str().into()),
                    ("lease_holder".into(), holder.as_str().into()),
                    ("lease_epoch".into(), (epoch as i64).into()),
                ]);
                if let Some(supplied) = intent.execution_epoch {
                    details.insert("execution_epoch".into(), (supplied as i64).into());
                }
                let message = if self.writes_decision_state(&intent.action_type) {
                    let reason = auth.as_ref().err().map_or("decision-state writes belong to the actor's decision controller", |e| e.message.as_str());
                    format!(
                        "{} acts as {actor} ({named}), but {reason} (decisions: {decides}, execution: {executes}, lease: {holder} at epoch {epoch}); nothing is sent to the world",
                        intent.operation_id
                    )
                } else if let Some(supplied) = intent.execution_epoch.filter(|_| !lease_ok) {
                    format!(
                        "{} acts as {actor} ({named}) under stale or revoked lease epoch {supplied} (decisions: {decides}, execution: {executes}, lease: {holder} at epoch {epoch}); nothing is sent to the world",
                        intent.operation_id
                    )
                } else if let Err(err) = auth {
                    format!(
                        "{} acts as {actor} ({named}), but {} (decisions: {decides}, execution: {executes}, lease: {holder} at epoch {epoch}); nothing is sent to the world",
                        intent.operation_id, err.message
                    )
                } else {
                    format!(
                        "{} acts as {actor} ({named}), but the host holds no lease over {actor}: its decisions are {decides}'s, its execution {executes}'s, and its execution lease {holder}'s at epoch {epoch}; nothing is sent to the world",
                        intent.operation_id
                    )
                };
                return Err(NexusError::new(ErrorCode::NotAuthorised, message).with_details(Value::Map(details.into())));
            }
            let epoch = lease.map_or(0, |l| l.epoch);
            let action_type = intent.action_type.clone();
            let mut intent = intent;
            intent.issuer_id = Provider::describe(&a.kernel).instance_id;
            intent.actor_ref = Some(a.entity_of(&actor));
            intent.execution_epoch = a.decision_epochs.get(&actor).copied();
            return Ok((intent, Some(Dispatched { actor, executor: HOST_ISSUER.to_string(), epoch, action_type, lease_fenced: true })));
        }
        self.authorise_non_agency_execution(&named, HOST_ISSUER, &intent.action_type)?;
        let action_type = intent.action_type.clone();
        Ok((intent, Some(Dispatched { actor: named, executor: HOST_ISSUER.to_string(), epoch: 0, action_type, lease_fenced: false })))
    }

    /// A host executor carries out an intent held for the actor it claimed (`host_intents`): the world is handed the
    /// intent as the actor's own, under the intent's own operation id (NEXUS §13: "Preserve entity identity, progress,
    /// resource claims, and operation ID"), issued by the actor's decision authority and carrying the epoch of the
    /// decision lease the world granted, as an intent that was not held would have been; `type` and `params` default
    /// to the world command the action's definition names (`performs`) with its mapping filled. The world's final
    /// answer is in a later tick's `host_receipts`; the outcome is still the executor's to report
    /// (`report_outcome_as`).
    ///
    /// Only the executor whose lease and execution authority stand commits (I-14: "Revoked epoch cannot commit
    /// effects"; NEXUS §7, §14). The command names who carries the intent out and under which lease (`executor`,
    /// `epoch`, as `host_intents` gives them; without them it is refused `INVALID_SCHEMA`): they must be the actor's
    /// active execution lease in the agency and the intent's executor and epoch of record, and
    /// [`authorise_host_execution`](Self::authorise_host_execution) (`Composition::authorise_execution`) must
    /// authorise `executor` over `(actor, action_type)` for the resolved world command `type` (refusing
    /// `NOT_AUTHORISED` when another holder owns an explicit operation execution assignment over `action_type`, even
    /// while `executor` holds the actor's whole-actor claim). Anything else is refused here (`NOT_AUTHORISED`) and
    /// the world is not asked. What the world takes and does not finally answer at once is remembered with its lease
    /// and `action_type`: both are validated again before every advance of the world until the world has answered
    /// ([`fence_dispatched`](Self::fence_dispatched)), and the actor is not handed over meanwhile.
    #[cfg(feature = "animus")]
    fn submit_held_intent(&mut self, id: &str, command: &Value) -> Result<Value> {
        let a = self.agency.as_ref().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session"))?;
        let (Some(held), Some(i)) = (a.host_intents.get(id), a.kernel.intents.get(id)) else {
            return Err(NexusError::new(ErrorCode::UnknownReference, format!("{id} is not an intent held for the host")));
        };
        let (Some(executor), Some(epoch)) = (command.get("executor").and_then(Value::as_str).filter(|e| !e.is_empty()), command.get("epoch").and_then(Value::as_int).and_then(|e| u64::try_from(e).ok())) else {
            return Err(bad(format!("carrying out {id} names the executor and the epoch of its lease (`executor`, `epoch`, as host_intents gives them)")));
        };
        let actor = i.agent_id.clone();
        let lease = a.kernel.fidelity.leases.current(&actor);
        let stands = lease.map_or(false, |l| l.active && l.holder == executor && l.epoch == epoch) && i.executor_id == executor && i.execution_epoch == epoch;
        if !stands {
            let (holder, lease_epoch) = lease.map_or((String::new(), 0), |l| (l.holder.clone(), l.epoch));
            return Err(NexusError::new(ErrorCode::NotAuthorised, format!("STALE_EPOCH: executor {executor} at epoch {epoch} does not hold {actor}'s execution lease, which is {holder}'s at epoch {lease_epoch}: {id} is not carried out")).with_details(Value::map([
                ("reason", "STALE_EPOCH".into()),
                ("intent", id.into()),
                ("actor", actor.as_str().into()),
                ("executor", executor.into()),
                ("epoch", (epoch as i64).into()),
                ("lease_holder", holder.as_str().into()),
                ("lease_epoch", (lease_epoch as i64).into()),
            ])));
        }
        let text = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        let ty = text(command.get("type").or_else(|| command.get("action_type"))).or_else(|| text(held.get("performs"))).ok_or_else(|| bad(format!("{id}'s action names no world command: the command needs a type")))?;
        if let Err(auth_err) = self.authorise_host_execution(&actor, executor, &ty) {
            let (holder, lease_epoch) = lease.map_or((String::new(), 0), |l| (l.holder.clone(), l.epoch));
            let op_holder = self.composition.execution_assignment(Some(&actor), &ty);
            let mut details = BTreeMap::from([
                ("reason".into(), Value::from(if op_holder.is_some() { "EXECUTION_ASSIGNED" } else { "STALE_EPOCH" })),
                ("intent".into(), id.into()),
                ("action_type".into(), ty.as_str().into()),
                ("actor".into(), actor.as_str().into()),
                ("executor".into(), executor.into()),
                ("epoch".into(), (epoch as i64).into()),
                ("lease_holder".into(), holder.as_str().into()),
                ("lease_epoch".into(), (lease_epoch as i64).into()),
            ]);
            if let Some(h) = op_holder {
                details.insert("operation_holder".into(), h.into());
            }
            let msg = if let Some(h) = op_holder {
                format!("{id} executes {ty} for {actor}, but execution authority over {ty} for {actor} is assigned to {h}, not {executor} (NEXUS 14, AUTH-005): {id} is not carried out")
            } else {
                format!("STALE_EPOCH: {} ({id} is not carried out)", auth_err.message)
            };
            return Err(NexusError::new(ErrorCode::NotAuthorised, msg).with_details(Value::Map(details.into())));
        }
        let effective_tick = match command.get("effective_tick") {
            None | Some(Value::Null) => None,
            Some(Value::Int(t)) => Some(*t),
            Some(_) => return Err(bad("command `effective_tick` must be an integer")),
        };
        let expected_revisions = parse_expected_revisions(command.get("expected_revisions"))?;
        let parameters = match command.get("params").or_else(|| command.get("parameters")).or_else(|| held.get("params")) {
            None | Some(Value::Null) => Value::Map(Default::default()),
            Some(Value::Map(m)) => Value::Map(m.clone()),
            Some(_) => return Err(bad("command `params` must be an object")),
        };
        let intent = nexus::Intent {
            operation_id: id.to_string(),
            issuer_id: Provider::describe(&a.kernel).instance_id,
            actor_ref: text(held.get("entity")),
            action_type: ty,
            schema_version: 1,
            effective_tick,
            expected_revisions,
            execution_epoch: a.decision_epochs.get(&actor).copied(),
            parameters,
        };
        let world_id = Provider::describe(&self.world).instance_id;
        if let Some(expected_rev) = intent.expected_revisions.get(&world_id) {
            let actual_rev = Provider::get_frontier(&self.world, nexus::journal::WORLD)?.revision;
            if actual_rev.0 != *expected_rev {
                return Err(NexusError::new(
                    ErrorCode::RevisionConflict,
                    format!("expected world revision {expected_rev}, world {world_id} is at {}", actual_rev.0),
                ));
            }
        }
        if self.host_commands.len() >= self.limits.max_host_commands {
            return Err(NexusError::new(
                ErrorCode::WorkLimitReached,
                format!("host_commands queue reached max_host_commands ({})", self.limits.max_host_commands),
            ));
        }
        let executor = executor.to_string();
        let receipt = match Provider::submit(&mut self.world, &intent) {
            Ok(r) => r,
            Err(e) if e.code == ErrorCode::ProviderUnavailable => match Provider::status(&self.world, id) {
                Ok(reconciled) => reconciled,
                Err(_) => reconciling(id, e),
            },
            Err(e) => return Err(e),
        };
        let v = receipt.to_value();
        if !receipt.status.is_terminal() {
            self.dispatched.insert(id.to_string(), Dispatched { actor, executor, epoch, action_type: intent.action_type, lease_fenced: true });
        }
        // One answer an operation: the same intent handed over again is the same operation at the world.
        self.forwarded_intents.insert(id.to_string(), v.clone());
        self.host_commands.retain(|(known, _)| known != id);
        self.host_commands.push((id.to_string(), v.clone()));
        Ok(v)
    }

    /// The commit boundary of what a host executor dispatched (NEXUS §9: "Validate an execution epoch at the actual
    /// commit boundary, not only at dispatch"; NEXUS §13, §14; I-14: "Revoked epoch cannot commit effects"). Runs
    /// unconditionally before every advance of the world (whether or not an agency is present, Rule 1). First retires
    /// any `dispatched` entry whose `Provider::status` is already terminal (or `UNKNOWN_REFERENCE` outside held work) so a completed
    /// operation left behind by an earlier post-B3 barrier failure or restored checkpoint is retired rather than
    /// passed to `world.cancel`. For each still-pending operation: fails closed if `action_type` is empty; resolves
    /// `d.actor` across both agent id and world entity through the composition's identities
    /// ([`resolve_agency_actor`](Self::resolve_agency_actor)); for an agency actor, validates the active execution
    /// lease (when `lease_fenced` is `true`) or an explicit `Composition::execution_assignment` for `d.executor` (when
    /// `lease_fenced` is `false`) AND [`authorise_host_execution`](Self::authorise_host_execution) over
    /// `(actor, action_type)`; for a non-agency entity or a no-agency session, fails closed if `lease_fenced` is
    /// `true` and otherwise validates [`authorise_non_agency_execution`](Self::authorise_non_agency_execution). Any
    /// pending operation whose lease or execution authority no longer stands is cancelled at the world before
    /// `advance_to`, committing nothing and answering `cancelled` in `host_receipts`. A world that will not cancel it
    /// refuses the tick (`NOT_AUTHORISED`): nothing advances.
    fn fence_dispatched(&mut self) -> Result<()> {
        let mut retired = Vec::new();
        let mut stale = Vec::new();
        for (id, d) in &self.dispatched {
            match Provider::status(&self.world, id) {
                Ok(r) if r.status.is_terminal() => {
                    retired.push(id.clone());
                    continue;
                }
                Err(e) if e.code == ErrorCode::UnknownReference && !self.forwarded_intents.contains_key(id) => {
                    retired.push(id.clone());
                    continue;
                }
                _ => {}
            }
            if d.action_type.is_empty() {
                stale.push((
                    id.clone(),
                    format!("NOT_AUTHORISED: {id} dispatched by executor {} for {} lacks action_type (NEXUS 9, 18)", d.executor, d.actor),
                ));
                continue;
            }
            #[cfg(feature = "animus")]
            if let Some(actor) = self.resolve_agency_actor(&d.actor) {
                let a = self.agency.as_ref().expect("resolve_agency_actor requires agency");
                let auth = self.authorise_host_execution(&actor, &d.executor, &d.action_type);
                if d.lease_fenced {
                    let lease = a.kernel.fidelity.leases.current(&actor);
                    let stands = lease.map_or(false, |l| l.active && l.holder == d.executor && l.epoch == d.epoch);
                    if !stands || auth.is_err() {
                        let reason = if !stands {
                            let (holder, lease_epoch) = lease.map_or((String::new(), 0), |l| (l.holder.clone(), l.epoch));
                            format!("STALE_EPOCH: {id} was dispatched by executor {} at epoch {}; {actor}'s execution lease is {holder}'s at epoch {lease_epoch}", d.executor, d.epoch)
                        } else {
                            let err = auth.unwrap_err();
                            format!("NOT_AUTHORISED: {id} ({}) was dispatched by executor {} at epoch {}, but {}", d.action_type, d.executor, d.epoch, err.message)
                        };
                        stale.push((id.clone(), reason));
                    }
                } else {
                    let assigned = self.composition.execution_assignment(Some(&actor), &d.action_type) == Some(d.executor.as_str());
                    if !assigned || auth.is_err() {
                        let reason = match auth {
                            Err(err) => format!("NOT_AUTHORISED: {id} ({}) was dispatched by executor {} for {} ({actor}), but {}", d.action_type, d.executor, d.actor, err.message),
                            Ok(()) => format!("NOT_AUTHORISED: {id} ({}) was dispatched unfenced by executor {} for {} ({actor}) without an explicit execution assignment", d.action_type, d.executor, d.actor),
                        };
                        stale.push((id.clone(), reason));
                    }
                }
                continue;
            }
            if d.lease_fenced {
                stale.push((
                    id.clone(),
                    format!("STALE_EPOCH: {id} ({}) was dispatched under a lease for {}, which is not an active agency actor", d.action_type, d.actor),
                ));
                continue;
            }
            if let Err(err) = self.authorise_non_agency_execution(&d.actor, &d.executor, &d.action_type) {
                stale.push((
                    id.clone(),
                    format!("NOT_AUTHORISED: {id} ({}) was dispatched by executor {} for {}, but {}", d.action_type, d.executor, d.actor, err.message),
                ));
            }
        }
        for id in retired {
            self.dispatched.remove(&id);
        }
        for (id, reason) in stale {
            let r = Provider::cancel(&mut self.world, &id, &reason).map_err(|e| NexusError::new(ErrorCode::NotAuthorised, format!("{reason}, and the world does not withdraw it ({e}): the tick is refused")))?;
            if !r.status.is_terminal() {
                return Err(NexusError::new(ErrorCode::NotAuthorised, format!("{reason}, and the world still holds it ({}): the tick is refused", r.status.as_str())));
            }
            self.dispatched.remove(&id);
        }
        Ok(())
    }

    /// The safe point of a hand-over or representation change (NEXUS §13: "request a safe point, reconcile committed
    /// effects, record a checkpoint, revoke the old lease"; AUTH-006: "Transfer authority at a barrier, revoke the old
    /// lease, reconcile outstanding work, and grant a new epoch"): an actor with an unanswered operation at the world
    /// (keyed in `dispatched` by either its agent id or its registered world entity) is not at one. The hand-over or
    /// contraction is refused (`PRECONDITION_FAILED`) and nothing changes; after the tick in which the world answers,
    /// the actor can be handed over or contracted.
    #[cfg(feature = "animus")]
    fn safe_point(dispatched: &BTreeMap<String, Dispatched>, forwarded: &BTreeMap<String, Value>, identities: &BTreeMap<String, String>, world: &WorldSlot, actor: &str, entity: &str) -> Result<()> {
        for (id, d) in dispatched {
            let matches_actor = d.actor == actor
                || d.actor == entity
                || identities.get(&d.actor).map(String::as_str) == Some(actor);
            if !matches_actor {
                continue;
            }
            let waits = |what: String| NexusError::new(ErrorCode::PreconditionFailed, format!("{actor} is not at a safe point: {id}, carried out by {} at epoch {}, {what}; hand the actor over after the tick in which the world answers", d.executor, d.epoch));
            match Provider::status(world, id) {
                Ok(r) if r.status.is_terminal() => {}
                Err(e) if e.code == ErrorCode::UnknownReference && !forwarded.contains_key(id) => {}
                Ok(r) => return Err(waits(format!("is {} at the world", r.status.as_str()))),
                Err(e) => return Err(waits(format!("has no answer the world can give ({e})"))),
            }
        }
        Ok(())
    }

    fn provider(&self, target: &str) -> Result<&dyn Provider> {
        match target {
            "world" => Ok(&self.world),
            #[cfg(feature = "animus")]
            "agency" => self.agency.as_ref().map(|a| &a.kernel as &dyn Provider).ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session")),
            #[cfg(feature = "omen")]
            "narrative" => self.narrative.as_ref().map(|n| n as &dyn Provider).ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no narrative in this session")),
            // The coordinator's own journal (NEXUS §10: one of the independent journals; `coordinator.tick_committed`,
            // `receipt_delivered`, `request_routed`, `request_answered`, `part_woken`, `history_gap`), read through the
            // contract like any slot (NX-R01.T3).
            "coordinator" => Ok(&self.composition as &dyn Provider),
            other => Err(NexusError::new(ErrorCode::UnknownReference, format!("no provider {other:?}: world, agency, narrative or coordinator"))),
        }
    }

    fn require_scoped_observer(observer: &Observer) -> Result<()> {
        if observer.unrestricted {
            return Err(NexusError::new(
                ErrorCode::NotAuthorised,
                "observer-scoped queries and journal reads refuse unrestricted observer tokens (NEXUS 8, 17: separate privileged inspection channels from player channels)",
            ));
        }
        if observer.id.is_empty() {
            return Err(NexusError::new(
                ErrorCode::NotAuthorised,
                "observer-scoped queries and journal reads require a non-empty observer id (NEXUS 8)",
            ));
        }
        Ok(())
    }

    /// A privileged host inspection query through the contract: the shared query kinds (`nexus::SharedQuery`) and
    /// whatever else the provider answers, read under the session's unrestricted host inspection observer. For player,
    /// actor, or client channels, use [`query_as`](Self::query_as) with a scoped [`Observer`] (NEXUS §8, §17).
    pub fn query(&self, target: &str, query: &Value) -> Result<Value> {
        let page = self.provider(target)?.query_at(None, query, &self.observer)?;
        Ok(Value::map([("frontier", frontier_value(&page.frontier)), ("items", Value::List(page.items))]))
    }

    /// An observer-scoped query through the contract (NEXUS §8, §17; I-06; SYS-R04.T2): refuses unrestricted or
    /// anonymous observers (`NOT_AUTHORISED`) and returns only what `observer` is permitted to see from `target`
    /// (`world`, `agency`, or `narrative`).
    pub fn query_as(&self, target: &str, query: &Value, observer: &Observer) -> Result<Value> {
        Self::require_scoped_observer(observer)?;
        let page = self.provider(target)?.query_at(None, query, observer)?;
        Ok(Value::map([("frontier", frontier_value(&page.frontier)), ("items", Value::List(page.items))]))
    }

    /// Privileged host inspection read of the world journal. For player or client channels, use
    /// [`events_as`](Self::events_as) with a scoped [`Observer`] (NEXUS §8, §17).
    pub fn events(&self, after: nexus::Cursor, limit: usize) -> Result<Value> {
        self.provider_events("world", after, limit)
    }

    /// Observer-scoped read of the world journal (NEXUS §8, §10, §17; I-06, I-16; SYS-R04.T2): refuses unrestricted
    /// or anonymous observers (`NOT_AUTHORISED`) and filters events according to `observer` while advancing
    /// `next_cursor` across invisible events without false gaps.
    pub fn events_as(&self, after: nexus::Cursor, limit: usize, observer: &Observer) -> Result<Value> {
        self.provider_events_as("world", after, limit, observer)
    }

    /// A slot's journal after cursor `after`, through the contract: `{events, next_cursor, frontier}`. `target` is
    /// `world` (as `events`), `agency` (ANIMUS's own record of what its actors chose and why: goal selections,
    /// plans, dispatches, refusals) or `narrative`. This uses the privileged host inspection observer; for player or
    /// client channels, use [`provider_events_as`](Self::provider_events_as) with a scoped [`Observer`] (NEXUS §8, §17).
    pub fn provider_events(&self, target: &str, after: nexus::Cursor, limit: usize) -> Result<Value> {
        self.provider_events_with_observer(target, after, limit, &self.observer)
    }

    /// Observer-scoped read of a slot's journal (`world`, `agency`, or `narrative`) after `after` (NEXUS §8, §10, §17;
    /// I-06; SYS-R04.T2): refuses unrestricted or anonymous observers (`NOT_AUTHORISED`) and exposes only events
    /// permitted to `observer`.
    pub fn provider_events_as(&self, target: &str, after: nexus::Cursor, limit: usize, observer: &Observer) -> Result<Value> {
        Self::require_scoped_observer(observer)?;
        self.provider_events_with_observer(target, after, limit, observer)
    }

    fn provider_events_with_observer(&self, target: &str, after: nexus::Cursor, limit: usize, observer: &Observer) -> Result<Value> {
        #[cfg(feature = "omen")]
        if target == "narrative" {
            // OMEN's summary preserves causal references, but it cannot
            // answer a reader requesting the original individual events.
            if let Some(through) = self.narrative_compacted_through().filter(|&n| after < n) {
                return Err(NexusError::new(ErrorCode::HistoryGap, format!("narrative cursor {after} precedes retained detail; compacted through {through}")));
            }
        }
        let scope = match target {
            "world" => nexus::journal::WORLD,
            "agency" => nexus::journal::DECISION,
            "narrative" => nexus::journal::NARRATIVE,
            "coordinator" => nexus::journal::COORDINATOR,
            _ => nexus::journal::WORLD,
        };
        let page = self.provider(target)?.read_events(scope, after, None, &nexus::EventFilter::any(), observer, limit)?;
        Ok(Value::map([
            ("events", Value::List(page.events.iter().map(|e| e.to_value()).collect())),
            ("next_cursor", (page.next_cursor as i64).into()),
            ("frontier", frontier_value(&page.frontier)),
        ]))
    }

    pub fn narrative_requests(&self) -> Vec<Value> {
        #[cfg(feature = "omen")]
        if let Some(n) = &self.narrative {
            return NarrativeRunner::pending_requests(n);
        }
        Vec::new()
    }

    pub fn narrative_input(&mut self, operation_id: &str, input_type: &str, payload: Value) -> Result<Value> {
        let recorded = payload.clone();
        self.rec_input("narrative_input", || Value::map([("operation_id", operation_id.into()), ("input_type", input_type.into()), ("payload", recorded)]), |s| s.narrative_input_inner(operation_id, input_type, payload))
    }

    fn narrative_input_inner(&mut self, operation_id: &str, input_type: &str, payload: Value) -> Result<Value> {
        #[cfg(feature = "omen")]
        if let Some(n) = self.narrative.as_mut() {
            return Ok(NarrativeRunner::submit_narrative_input(n, operation_id, input_type, payload)?.to_value());
        }
        #[cfg(not(feature = "omen"))]
        let _ = (operation_id, input_type, payload);
        Err(NexusError::new(ErrorCode::MissingCapability, "no narrative in this session"))
    }

    /// Fills the choosing slot with the host's decision point (ANIMUS addendum AN-A002, A3; NEXUS §14): the kernel's
    /// requests — including `DecisionRequest::Narrative` for motivation requests naming an actor without assigned
    /// execution authority — go to the point from its next decision on. The point is a stage inside the agency, so the
    /// agency stays every actor's decision controller (AUTH-005) and propagates its world decision-lease authorization
    /// (`DecisionCollector::decision_authorization`) for accepted motivation requests as for its own intents.
    #[cfg(feature = "animus")]
    pub fn set_decision_point(&mut self, point: Box<dyn animus::decision::DecisionPoint>) -> Result<Value> {
        self.rec_input("set_decision_point", || Value::Null, |s| s.set_decision_point_inner(point))
    }

    #[cfg(feature = "animus")]
    fn set_decision_point_inner(&mut self, point: Box<dyn animus::decision::DecisionPoint>) -> Result<Value> {
        let Some(a) = self.agency.as_mut() else {
            return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session: nothing asks a chooser"));
        };
        let log: std::rc::Rc<std::cell::RefCell<Vec<Value>>> = Default::default();
        a.kernel.set_decision_point(LoggingPoint { inner: point, log: log.clone(), timeout: self.provider_timeout.clone() });
        a.decisions = log;
        self.host_chooser = true;
        Ok(Value::map([("ok", true.into()), ("actors", (self.actors.len() as i64).into())]))
    }

    #[cfg(feature = "animus")]
    pub fn clear_decision_point(&mut self) -> Result<Value> {
        self.rec_input("clear_decision_point", || Value::Null, |s| s.clear_decision_point_inner())
    }

    #[cfg(feature = "animus")]
    fn clear_decision_point_inner(&mut self) -> Result<Value> {
        let Some(a) = self.agency.as_mut() else {
            return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session"));
        };
        if a.kernel.take_decision_point().is_some() {
            self.host_chooser = false;
        }
        Ok(Value::map([("ok", true.into())]))
    }

    /// Registers who decides for `actor` with the world through the contract (ED-A020): `core:register_decision_provider
    /// {scope: the actor's world entity, provider}`. The composition's map is NEXUS's; the world's own decision module
    /// needs telling too, or it decides for the actor's individual as if it were its own agent whenever the world holds
    /// a goal for it. A world without the command (a host world) refuses it, and that is the end of it.
    #[cfg(feature = "animus")]
    fn register_decision_authority(&mut self, actor: &str, controller: &str) -> Result<()> {
        let Some(a) = self.agency.as_ref() else { return Ok(()) };
        let Some(intent) = decision_registration(a, actor, controller) else { return Ok(()) };
        // Handed to the world directly, as at open: the registration is the session's own, not a command of the
        // host's, so its receipt is kept apart from the host's (`host_receipts`).
        let receipt = Provider::submit(&mut self.world, &intent)?;
        if let (Some(a), Some(epoch)) = (self.agency.as_mut(), nexus::contract::lease_epoch(&receipt)) {
            a.decision_epochs.insert(actor.to_string(), epoch);
        }
        self.authority_receipts.push(Value::map([("actor", actor.into()), ("controller", controller.into()), ("receipt", receipt.to_value())]));
        Ok(())
    }

    /// How closely an actor is being watched, 0..=1000 (spec 12.1): the host sets it; the actor's fidelity policy reads it.
    #[cfg(feature = "animus")]
    pub fn set_observation_demand(&mut self, actor: &str, demand: i64) -> Result<()> {
        self.rec_input("set_observation_demand", || Value::map([("actor", actor.into()), ("demand", demand.into())]), |s| s.set_observation_demand_inner(actor, demand).map(|_| Value::Null)).map(|_| ())
    }

    #[cfg(feature = "animus")]
    fn set_observation_demand_inner(&mut self, actor: &str, demand: i64) -> Result<()> {
        let Some(a) = self.agency.as_mut() else {
            return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session"));
        };
        a.kernel.set_observation_demand(actor, demand)
    }

    /// A fresh session beside a world that has just run its setup perceives the setup: the agency reads the world's
    /// journal from its first event at its next collection, so the actors learn who is where and what each place offers,
    /// as far as each may see it (the project's `perceive_setup` flag). Call it right after `open`, before the first tick;
    /// after it the call is refused (`INVALID_TRANSITION`) and changes nothing. A load keeps the saved cursor and never
    /// needs it.
    #[cfg(feature = "animus")]
    pub fn perceive_setup(&mut self) -> Result<()> {
        self.rec_input("perceive_setup", || Value::Null, |s| s.perceive_setup_inner().map(|_| Value::Null)).map(|_| ())
    }

    #[cfg(feature = "animus")]
    fn perceive_setup_inner(&mut self) -> Result<()> {
        let Some(a) = self.agency.as_mut() else {
            return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session"));
        };
        // The composition is asked first: it refuses once it has stepped, and a refused call changes nothing.
        self.composition.set_world_cursor(0)?;
        a.kernel.rewind_contract_events(0);
        self.reported_cursor = 0;
        Ok(())
    }

    /// Every action outcome the host reported, in one schema whoever carried the action out: the actor, the action,
    /// the executor, whether it succeeded, how long it took and what was measured.
    pub fn telemetry(&self) -> Value {
        Value::map([
            ("format", "blackaxiom.outcome_telemetry".into()),
            ("version", 1.into()),
            ("export_hash", self.export_hash.as_str().into()),
            ("seed", (self.seed as i64).into()),
            ("max_retained", (self.limits.max_retained_outcomes as i64).into()),
            ("evicted", (self.outcomes.evicted() as i64).into()),
            ("records", self.outcomes.to_value()),
        ])
    }

    /// The EDICT world of the world slot, for a host that reads it directly (SCRIBE's proof runs do); `None` for a
    /// host world or a build without EDICT.
    #[cfg(feature = "edict")]
    pub fn edict_world(&self) -> Option<&edict::World> {
        match &self.world.kind {
            WorldKind::Edict(w) => Some(w),
            WorldKind::Host(_) => None,
        }
    }

    /// The ANIMUS kernel of the agency, for a host that reads it directly; `None` without the animus feature.
    #[cfg(feature = "animus")]
    pub fn animus_kernel(&self) -> Option<&animus::AnimusKernel> {
        self.agency.as_ref().map(|a| &a.kernel)
    }

    /// The event types any loaded engine content reads: rules in EDICT, graph subscriptions in OMEN, perception
    /// rules in ANIMUS. A host that delivers game events uses this to filter at match start: an event type not
    /// in this set is skipped, costing nothing. An empty return means unknown (deliver everything).
    pub fn wanted_event_types(&self) -> Vec<String> {
        let mut types = std::collections::BTreeSet::new();
        let mut any_unknown = false;

        // EDICT: each rule's trigger is an event type.
        #[cfg(feature = "edict")]
        if let Some(w) = self.edict_world() {
            for r in &w.content().rules {
                if !r.trigger.is_empty() {
                    types.insert(r.trigger.clone());
                }
            }
        } else {
            any_unknown = true;
        }
        #[cfg(not(feature = "edict"))]
        { any_unknown = true; }

        // OMEN: compiled graph subscriptions.
        #[cfg(feature = "omen")]
        if let Some(n) = &self.narrative {
            for t in n.watched_event_types() {
                types.insert(t);
            }
        }

        // ANIMUS: perception rules' event types.
        #[cfg(feature = "animus")]
        if let Some(k) = self.animus_kernel() {
            for r in &k.perception_rules {
                if !r.event_type.is_empty() && r.event_type != "*" {
                    types.insert(r.event_type.clone());
                }
            }
        }

        if any_unknown && types.is_empty() {
            return Vec::new();
        }
        types.into_iter().collect()
    }

    /// The world slot's state hash (NEXUS §18).
    pub fn world_hash(&self) -> String {
        Checkpoint::state_hash(&self.world)
    }

    /// The world slot's frontier: `{revision, cursor, tick}`.
    pub fn world_frontier(&self) -> Result<Frontier> {
        Provider::get_frontier(&self.world, "world")
    }

    /// The hash of the export the session was opened from (what a save block carries and a load checks).
    pub fn export_hash(&self) -> &str {
        &self.export_hash
    }

    pub fn state_hashes(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("world".into(), Checkpoint::state_hash(&self.world).into());
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            m.insert("agency".into(), Checkpoint::state_hash(&a.kernel).into());
        }
        #[cfg(feature = "omen")]
        if let Some(n) = &self.narrative {
            m.insert("narrative".into(), omen::OmenDomain::state_hash(n).into());
        }
        Value::Map(m.into())
    }

    pub fn describe(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("session_id".into(), self.session_id.as_str().into());
        m.insert("features".into(), Value::List(features().into_iter().map(Value::from).collect()));
        m.insert("world".into(), Provider::describe(&self.world).to_value());
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            m.insert("agency".into(), Provider::describe(&a.kernel).to_value());
        }
        #[cfg(feature = "omen")]
        if let Some(n) = &self.narrative {
            m.insert("narrative".into(), Provider::describe(n).to_value());
        }
        m.insert("decision_providers".into(), self.decision_providers());
        m.insert("clock".into(), self.composition.coordinator.clock_owner().map_or(Value::Null, Value::from));
        m.insert("schedules".into(), self.schedules());
        m.insert("wake_policy".into(), self.wake_policy());
        Value::Map(m.into())
    }

    /// The decision providers registered with the agency through the session, `[{name, kind}]` in name order: `kind`
    /// is `oracle` for the host library's ORACLE adapter and `host` for the host's own code.
    pub fn decision_providers(&self) -> Value {
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            return Value::List(a.decision_providers.iter().map(|(name, kind)| Value::map([("name", name.as_str().into()), ("kind", kind.as_str().into())])).collect());
        }
        Value::List(Vec::new())
    }

    /// Registers the host's own decision provider with the agency under `name` (ANIMUS addendum A6.1: a decision
    /// profile's stage names a provider by name, and the slot is the host's to fill). The kernel does not save a
    /// provider: a save names it (`decision_providers`, kind `host`) and the host registers it again after a load,
    /// before the first tick; until then the subjects whose profile names it do not decide, one event each saying so.
    #[cfg(feature = "animus")]
    pub fn register_decision_provider(&mut self, name: &str, provider: Box<dyn animus::decision::DecisionProvider>) -> Result<Value> {
        self.rec_input("register_decision_provider", || Value::map([("name", name.into())]), |s| s.register_decision_provider_inner(name, provider))
    }

    #[cfg(feature = "animus")]
    fn register_decision_provider_inner(&mut self, name: &str, provider: Box<dyn animus::decision::DecisionProvider>) -> Result<Value> {
        self.register_provider_as(name, provider, PROVIDER_KIND_HOST)
    }

    #[cfg(feature = "animus")]
    fn register_provider_as(&mut self, name: &str, provider: Box<dyn animus::decision::DecisionProvider>, kind: &str) -> Result<Value> {
        let Some(a) = self.agency.as_mut() else {
            return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session: nothing asks a decision provider"));
        };
        a.kernel.register_decision_provider(name, provider)?;
        a.decision_providers.insert(name.to_string(), kind.to_string());
        Ok(Value::map([("provider", name.into()), ("kind", kind.into())]))
    }

    /// Registers ORACLE with the agency under `name` (BA-CAR-001 NX-01.T1; D9): the host library's
    /// [`crate::OracleDecisionAdapter`], which answers the goal stage with ORACLE's utility evaluation and the plan
    /// stage with ORACLE's GOAP search for every subject whose decision profile names `name` for that stage. The
    /// subjects no profile binds decide as before. A save names it and a load registers it again. Refused: no agency,
    /// an empty name, the kernel's own `reference`, a name already registered.
    #[cfg(all(feature = "animus", feature = "oracle"))]
    pub fn register_oracle_provider(&mut self, name: &str) -> Result<Value> {
        self.rec_input("register_oracle_provider", || Value::map([("name", name.into())]), |s| s.register_oracle_provider_inner(name))
    }

    #[cfg(all(feature = "animus", feature = "oracle"))]
    fn register_oracle_provider_inner(&mut self, name: &str) -> Result<Value> {
        self.register_provider_as(name, Box::new(crate::oracle_adapter::OracleDecisionAdapter::new(name)), PROVIDER_KIND_ORACLE)
    }

    pub fn symbols(&self) -> Value {
        self.symbols.clone()
    }

    pub fn slots(&self) -> Value {
        Value::map([
            ("clock", self.slots.clock.as_str().into()),
            ("world", self.slots.world.as_deref().map_or(Value::Null, Value::from)),
            ("agency", self.slots.agency.as_deref().map_or(Value::Null, Value::from)),
            ("narrative", self.slots.narrative.as_deref().map_or(Value::Null, Value::from)),
            ("host", self.slots.host.as_deref().map_or(Value::Null, Value::from)),
            ("physical", self.slots.physical.as_deref().map_or(Value::Null, Value::from)),
            ("coordinator", self.slots.coordinator.as_deref().map_or(Value::Null, Value::from)),
        ])
    }

    /// The ownership map's grants: `[{family, authority, partition?, owner}]`.
    pub fn ownership(&self) -> Value {
        Value::List(self.composition.ownership.grants().map(Grant::to_value).collect())
    }

    /// Ends an execution authority assignment over `operation` (for `actor`, or for any actor when `None`) declared by
    /// content (`authority_scope` in the export's symbol file) or by the host (NEXUS §14; I-14). Delegates directly to
    /// `Composition::release_execution_authority`, which queues revocation of any active world execution partition
    /// (`core:revoke_decision_provider`) before the next tick commits so queued stale-epoch commands cannot commit, and
    /// routes subsequent narrative requests naming the actor back to its decision authority.
    pub fn release_execution_authority(&mut self, operation: &str, actor: Option<&str>) -> Result<Value> {
        self.rec_input(
            "release_execution_authority",
            || Value::map([("operation", operation.into()), ("actor", actor.map_or(Value::Null, Value::from))]),
            |s| {
                let previous = s.composition.release_execution_authority(operation, actor)?;
                Ok(Value::map([
                    ("operation", operation.into()),
                    ("actor", actor.map_or(Value::Null, Value::from)),
                    ("previous", previous.map_or(Value::Null, Value::from)),
                ]))
            },
        )
    }

    /// Every decision request a host chooser has answered, as data, with the answer given.
    pub fn decisions(&self) -> Value {
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            return Value::List(a.decisions.borrow().clone());
        }
        Value::List(Vec::new())
    }

    // ---------------------------------------------------------------------------------------- action bindings (D6)

    /// The action definitions in the symbol file that name the world action carrying them out:
    /// `{action: {performs: world command, label, params?, placeholders?}}`: `params` is the authored parameter mapping
    /// (when the definition carries one) and `placeholders` its legend, both as the file has them.
    pub fn action_bindings(&self) -> Value {
        let mut out = BTreeMap::new();
        for s in self.symbols.get("symbols").and_then(Value::as_list).unwrap_or(&[]) {
            if s.get("kind").and_then(Value::as_str) != Some("action") {
                continue;
            }
            let Some(id) = s.get("id").and_then(Value::as_str) else { continue };
            let Some(p) = s.get("definition").and_then(|d| d.get("performs")) else { continue };
            let (command, params, placeholders) = match p {
                Value::Str(c) => (c.to_string(), None, None),
                Value::Map(_) => (
                    p.get("command").and_then(Value::as_str).unwrap_or_default().to_string(),
                    Some(p.get("params").cloned().unwrap_or_else(|| Value::Map(Default::default()))),
                    s.get("definition").and_then(|d| d.get("placeholders")).cloned(),
                ),
                _ => continue,
            };
            let mut m: BTreeMap<nexus::Text, Value> = BTreeMap::new();
            m.insert("performs".into(), command.into());
            m.insert("label".into(), s.get("label").cloned().unwrap_or(Value::Null));
            if let Some(v) = params {
                m.insert("params".into(), v);
            }
            if let Some(v) = placeholders {
                m.insert("placeholders".into(), v);
            }
            out.insert(id.into(), Value::Map(m.into()));
        }
        Value::Map(out.into())
    }

    /// How an actor's action reaches the world from the next tick: `actor` (the action symbol itself) or `performs`
    /// (the world action its definition names, with its mapping filled, when it names one). Returns `{route, bindings}`.
    pub fn set_action_route(&mut self, route: &str) -> Result<Value> {
        self.rec_input("set_action_route", || Value::map([("route", route.into())]), |s| s.set_action_route_inner(route))
    }

    fn set_action_route_inner(&mut self, route: &str) -> Result<Value> {
        let route = match route {
            "actor" => ActionRoute::Actor,
            "performs" => ActionRoute::Performs,
            other => return Err(bad(format!("an action route is actor or performs, not {other:?}"))),
        };
        self.route = route;
        #[cfg(feature = "animus")]
        if let Some(a) = self.agency.as_mut() {
            a.route = route;
        }
        Ok(Value::map([("route", route.as_str().into()), ("bindings", (self.action_bindings().as_map().map_or(0, |m| m.len()) as i64).into())]))
    }

    // ---------------------------------------------------------------------------------------- host intents, claims

    /// The intents the host carries out for its claimed actors, until it reports each one's outcome.
    pub fn host_intents(&self) -> Value {
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            return Value::List(a.host_intents.values().cloned().collect());
        }
        Value::List(Vec::new())
    }

    /// The last world receipt for each still-held intent submitted through `submit({intent, executor, epoch})`.
    /// On restore, match `operation_id` to the `id` in [`Self::host_intents`] before offering work. An absent
    /// receipt leaves physical execution to the host. For a nonterminal receipt (including `reconciling`),
    /// wait for the tick's `host_receipts` without resubmitting. Report a terminal result through
    /// [`Self::report_outcome_as`] under the current lease. Reading this list never consumes a receipt.
    pub fn host_intent_receipts(&self) -> Value {
        Value::List(self.forwarded_intents.values().cloned().collect())
    }

    /// Older saves have the pending queue, but only the world can tell whether a held intent has
    /// already received an answer. Ask it once at load, never at every tick for unsubmitted work.
    #[cfg(feature = "animus")]
    fn restore_forwarded_intents(&mut self, saved: Option<BTreeMap<String, Value>>) {
        let Some(a) = &self.agency else { return };
        if let Some(mut index) = saved {
            index.retain(|id, _| a.host_intents.contains_key(id.as_str()));
            self.forwarded_intents = index;
            return;
        }
        if a.host_intents.is_empty() {
            return;
        }
        for (id, receipt) in &self.host_commands {
            if a.host_intents.contains_key(id.as_str()) {
                self.forwarded_intents.insert(id.clone(), receipt.clone());
            }
        }
        for key in a.host_intents.keys() {
            let id = key.as_str();
            if self.forwarded_intents.contains_key(id) {
                continue;
            }
            let receipt = match Provider::status(&self.world, id) {
                Ok(r) => r,
                Err(e) if e.code == ErrorCode::UnknownReference && !self.dispatched.contains_key(id) => continue,
                Err(e) => reconciling(id, e),
            };
            let value = receipt.to_value();
            if !receipt.status.is_terminal() {
                self.host_commands.push((id.to_string(), value.clone()));
            }
            self.forwarded_intents.insert(id.to_string(), value);
        }
    }

    /// The host takes an actor at a barrier (NEXUS §13): the kernel hands the actor's activity over to `executor`
    /// with a fencing epoch (the old executor's epoch is fenced from here), the execution authority moves in the
    /// ownership map, and from its next decision each planned action for which `Composition::authorise_execution`
    /// authorises `executor` arrives in `host_intents` (actions carved out to an agency executor or assigned to
    /// another holder are forwarded to B3 instead). The result carries the epoch. An intent already held for the actor
    /// goes with it: `host_intents` shows
    /// it under the new executor and epoch, and only they carry it out and report it. An actor whose executor has an
    /// operation at the world that the world has not answered is not at a safe point: the claim is refused
    /// (`PRECONDITION_FAILED`) and nothing changes.
    pub fn claim(&mut self, actor: &str, executor: &str) -> Result<Value> {
        self.rec_input("claim", || Value::map([("actor", actor.into()), ("executor", executor.into())]), |s| s.claim_inner(actor, executor))
    }

    fn claim_inner(&mut self, actor: &str, executor: &str) -> Result<Value> {
        #[cfg(feature = "animus")]
        {
            // A subject that is aggregate, or in a cohort being changed, is the cohort's: the host expands it first.
            if self.in_transition(actor) || self.agency.as_ref().is_some_and(|a| a.kernel.fidelity.cohorts.values().any(|c| c.member_ids.iter().any(|m| m == actor))) {
                return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("{actor} is in an aggregate cohort or one being changed: it is not at a safe point for a hand-over")));
            }
            let Some(a) = self.agency.as_mut() else {
                return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session: nothing to claim"));
            };
            if !a.kernel.agents.contains_key(actor) {
                return Err(NexusError::new(ErrorCode::UnknownReference, format!("{actor} is not an actor")));
            }
            if executor.is_empty() || executor == animus::DEFAULT_EXECUTOR {
                return Err(bad("a claim names the host's own executor"));
            }
            let lease = a.kernel.fidelity.leases.current(actor).cloned().ok_or_else(|| NexusError::new(ErrorCode::NotAuthorised, format!("{actor} holds no execution lease")))?;
            if lease.holder == executor {
                return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("{actor} is already {executor}'s")));
            }
            let entity = a.entity_of(actor);
            Self::safe_point(&self.dispatched, &self.forwarded_intents, &self.identities, &self.world, actor, &entity)?;
            let req = Self::handover(&self.composition.coordinator.session_id, &self.world, &self.observer, &a.kernel, actor, executor, lease.epoch, "claim")?;
            let r = self.composition.hand_off(&mut a.kernel, req)?;
            a.claimed.insert(actor.to_string(), executor.to_string());
            a.restamp_held(actor);
            // The actor's fidelity is pinned while the host holds it (spec 12.1): the kernel's level-of-detail policy would
            // otherwise hand it back to its own executor at the next tick.
            if let Some(record) = a.kernel.agent_mut(actor) {
                record.fidelity_pinned = true;
            }
            Ok(Value::map([("actor", actor.into()), ("executor", executor.into()), ("epoch", ((lease.epoch + 1) as i64).into()), ("changed_now", true.into()), ("receipt", r.to_value())]))
        }
        #[cfg(not(feature = "animus"))]
        {
            let _ = (actor, executor);
            Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature: nothing to claim"))
        }
    }

    /// Collects all active resource reservation ids held by or for `actor` across both the agency kernel
    /// (`intents`, `activities`, `active_reservations`) and the authoritative world (`reservations` collection via
    /// `Provider::query_at`) so `HandoffRequest::resource_claims` carries every active reservation across handoff
    /// (NEXUS §13; INT-02.T3).
    #[cfg(feature = "animus")]
    fn active_resource_claims(world: &WorldSlot, observer: &Observer, kernel: &animus::AnimusKernel, actor: &str) -> Vec<String> {
        let mut claims: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let entity = kernel.agents.get(actor).map_or_else(|| actor.to_string(), animus::AgentRecord::entity_id);
        let account = format!("account:{entity}");
        let mut open_intents: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for i in kernel.intents.values().filter(|i| i.agent_id == actor && !i.status.is_terminal()) {
            open_intents.insert(i.intent_id.clone());
            claims.extend(i.reservations.iter().cloned());
        }
        for act in kernel.activities.values().filter(|act| act.subject_id == actor && !act.status.is_terminal()) {
            claims.extend(act.reservation_refs.iter().cloned());
        }
        for held in kernel.active_reservations.values() {
            if held.reservation.owner == actor
                || held.reservation.owner == entity
                || held.reservation.owner == account
                || open_intents.contains(&held.reservation.intent_id)
            {
                claims.insert(held.reservation.reservation_id.clone());
            }
        }
        if let Ok(page) = Provider::query_at(
            world,
            None,
            &Value::map([("kind", "records".into()), ("collection", "reservations".into())]),
            observer,
        ) {
            for item in page.items {
                let owner = item.get("owner").and_then(Value::as_str).unwrap_or_default();
                let intent_id = item.get("intent_id").and_then(Value::as_str).unwrap_or_default();
                let matches = owner == actor || owner == entity || owner == account || open_intents.contains(intent_id);
                if matches {
                    if let Some(rid) = item.get("reservation_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        claims.insert(rid.to_string());
                    }
                }
            }
        }
        claims.into_iter().collect()
    }

    /// The hand-over request for `actor` to `executor` from the epoch it is at (NEXUS §13), its checkpoint taken at
    /// the safe point the barrier is, with `resource_claims` populated from the actor's active reservations.
    #[cfg(feature = "animus")]
    fn handover(session_id: &str, world: &WorldSlot, observer: &Observer, kernel: &animus::AnimusKernel, actor: &str, executor: &str, revoked_epoch: u64, why: &str) -> Result<nexus::HandoffRequest> {
        let checkpoint = nexus::ActivityHandoff::execution_checkpoint(kernel, actor)?;
        let resource_claims = Self::active_resource_claims(world, observer, kernel, actor);
        Ok(nexus::HandoffRequest {
            actor_id: actor.into(),
            operation_id: format!("{session_id}:{why}:{actor}:{}", revoked_epoch + 1),
            from_executor: checkpoint.get("executor").and_then(Value::as_str).unwrap_or_default().to_string(),
            to_executor: executor.into(),
            revoked_epoch,
            granted_epoch: revoked_epoch + 1,
            checkpoint_version: animus::CHECKPOINT_VERSION,
            checkpoint,
            resource_claims,
        })
    }

    /// Returns the actor's execution checkpoint (confirmed intent and activity progress, reservations, and lease
    /// state) through `nexus::ActivityHandoff` (NEXUS §13; INT-02.T1).
    pub fn execution_checkpoint(&self, actor: &str) -> Result<Value> {
        #[cfg(feature = "animus")]
        {
            let a = self.agency.as_ref().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session"))?;
            return nexus::ActivityHandoff::execution_checkpoint(&a.kernel, actor);
        }
        #[cfg(not(feature = "animus"))]
        {
            let _ = actor;
            Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature"))
        }
    }

    /// Executes an explicit `nexus::HandoffRequest` at a safe point through `Composition::hand_off` (NEXUS §13;
    /// AUTH-006; INT-02.T1, INT-02.T3). Any refusal (safe-point violation, stale epoch, unsupported checkpoint
    /// version, progress regression, or destination refusal) leaves prior execution authority, leases, confirmed
    /// progress, and active reservations untouched.
    pub fn hand_off(&mut self, req: nexus::HandoffRequest) -> Result<Value> {
        #[cfg(feature = "animus")]
        {
            let actor = req.actor_id.clone();
            let to_executor = req.to_executor.clone();
            if self.in_transition(&actor) || self.agency.as_ref().is_some_and(|a| a.kernel.fidelity.cohorts.values().any(|c| c.member_ids.iter().any(|m| m == &actor))) {
                return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("{actor} is in an aggregate cohort or one being changed: it is not at a safe point for a hand-over")));
            }
            let a = self.agency.as_mut().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session"))?;
            if !a.kernel.agents.contains_key(&actor) {
                return Err(NexusError::new(ErrorCode::UnknownReference, format!("{actor} is not an actor")));
            }
            let entity = a.entity_of(&actor);
            Self::safe_point(&self.dispatched, &self.forwarded_intents, &self.identities, &self.world, &actor, &entity)?;
            let r = self.composition.hand_off(&mut a.kernel, req)?;
            if to_executor == animus::DEFAULT_EXECUTOR {
                a.claimed.remove(&actor);
                if let Some(record) = a.kernel.agent_mut(&actor) {
                    record.fidelity_pinned = false;
                }
            } else {
                a.claimed.insert(actor.clone(), to_executor.clone());
                if let Some(record) = a.kernel.agent_mut(&actor) {
                    record.fidelity_pinned = true;
                }
            }
            a.restamp_held(&actor);
            Ok(r.to_value())
        }
        #[cfg(not(feature = "animus"))]
        {
            let _ = req;
            Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature"))
        }
    }

    /// Starts a persistent activity instance in the agency kernel (ANIMUS A4.2; INT-02.T1, INT-02.T5).
    #[cfg(feature = "animus")]
    pub fn start_activity(&mut self, activity: animus::ActivityInstance) -> Result<String> {
        let a = self.agency.as_mut().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session"))?;
        a.kernel.start_activity(activity)
    }

    /// Submits a contract intent directly to the agency provider (`Provider::submit`; e.g., negotiation proposals).
    #[cfg(feature = "animus")]
    pub fn submit_agency(&mut self, intent: &nexus::Intent) -> Result<Value> {
        let a = self.agency.as_mut().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session"))?;
        Ok(Provider::submit(&mut a.kernel, intent)?.to_value())
    }

    /// Reports confirmed progress on a held intent (`0..=1000`) or an active persistent activity (confirmed units)
    /// fenced by `(executor, epoch)` (NEXUS §13; I-14; INT-02.T1). A late or stale-epoch report is refused
    /// `NOT_AUTHORISED` without mutating state.
    pub fn report_progress_as(&mut self, id: &str, executor: &str, epoch: u64, progress: i64) -> Result<Value> {
        self.rec_input(
            "report_progress_as",
            || Value::map([("id", id.into()), ("executor", executor.into()), ("epoch", (epoch as i64).into()), ("progress", progress.into())]),
            |s| s.report_progress_as_inner(id, executor, epoch, progress),
        )
    }

    fn report_progress_as_inner(&mut self, id: &str, executor: &str, epoch: u64, progress: i64) -> Result<Value> {
        #[cfg(feature = "animus")]
        {
            let a = self.agency.as_mut().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session"))?;
            if a.kernel.intents.contains_key(id) {
                let confirmed = a.kernel.report_intent_progress_from(id, progress, executor, epoch)?;
                if let Some(Value::Map(m)) = a.host_intents.get_mut(id) {
                    m.insert("progress".into(), confirmed.into());
                }
                return Ok(Value::map([("id", id.into()), ("kind", "intent".into()), ("progress", confirmed.into())]));
            }
            if a.kernel.activities.contains_key(id) {
                let confirmed = a.kernel.report_activity_progress_from(id, progress, executor, epoch)?;
                return Ok(Value::map([("id", id.into()), ("kind", "activity".into()), ("confirmed_units", confirmed.into())]));
            }
            return Err(NexusError::new(ErrorCode::UnknownReference, format!("{id} is not an intent or activity of the agency")));
        }
        #[cfg(not(feature = "animus"))]
        {
            let _ = (id, executor, epoch, progress);
            Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature"))
        }
    }

    /// Acquires an authoritative resource reservation at the world provider (`nexus::ReservationProvider`, NEXUS §13;
    /// INT-02.T3, INT-02.T5).
    pub fn acquire_reservation(&mut self, req: nexus::Reservation) -> Result<Value> {
        #[cfg(feature = "edict")]
        if let WorldKind::Edict(w) = &mut self.world.kind {
            return Ok(nexus::ReservationProvider::acquire_reservation(w, req)?.to_value());
        }
        let _ = req;
        Err(NexusError::new(ErrorCode::MissingCapability, "the active world slot does not implement ReservationProvider"))
    }

    /// Releases an authoritative resource reservation at the world provider under its lease epoch (NEXUS §13).
    pub fn release_reservation(&mut self, reservation_id: &str, lease_epoch: u64) -> Result<Value> {
        #[cfg(feature = "edict")]
        if let WorldKind::Edict(w) = &mut self.world.kind {
            return Ok(nexus::ReservationProvider::release_reservation(w, reservation_id, lease_epoch)?.to_value());
        }
        let _ = (reservation_id, lease_epoch);
        Err(NexusError::new(ErrorCode::MissingCapability, "the active world slot does not implement ReservationProvider"))
    }

    /// The host gives an actor back. Every intent handed over for it must have its outcome reported first, and the
    /// world must have answered what its executor dispatched (the safe point, as for a claim).
    pub fn release(&mut self, actor: &str) -> Result<Value> {
        self.rec_input("release", || Value::map([("actor", actor.into())]), |s| s.release_inner(actor))
    }

    fn release_inner(&mut self, actor: &str) -> Result<Value> {
        #[cfg(feature = "animus")]
        {
            let Some(a) = self.agency.as_mut() else {
                return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session"));
            };
            if !a.claimed.contains_key(actor) {
                return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("{actor} is not claimed")));
            }
            // A refused release leaves the claim as it was.
            if let Some(open) = a.host_intents.values().find(|i| i.get("actor").and_then(Value::as_str) == Some(actor)) {
                let id = open.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("report the outcome of {id} before releasing {actor}")));
            }
            let entity = a.entity_of(actor);
            Self::safe_point(&self.dispatched, &self.forwarded_intents, &self.identities, &self.world, actor, &entity)?;
            // Back to the kernel's own executor, at the next epoch (NEXUS §13).
            let lease = a.kernel.fidelity.leases.current(actor).cloned().ok_or_else(|| NexusError::new(ErrorCode::NotAuthorised, format!("{actor} holds no execution lease")))?;
            let req = Self::handover(&self.composition.coordinator.session_id, &self.world, &self.observer, &a.kernel, actor, animus::DEFAULT_EXECUTOR, lease.epoch, "release")?;
            let r = self.composition.hand_off(&mut a.kernel, req)?;
            a.claimed.remove(actor);
            if let Some(record) = a.kernel.agent_mut(actor) {
                record.fidelity_pinned = false;
            }
            Ok(Value::map([("actor", actor.into()), ("epoch", ((lease.epoch + 1) as i64).into()), ("changed_now", true.into()), ("receipt", r.to_value())]))
        }
        #[cfg(not(feature = "animus"))]
        {
            let _ = actor;
            Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature: nothing to release"))
        }
    }

    /// The narrative's open requests to the host (not the ones the composition routes to the world), as data.
    pub fn host_requests(&self) -> Value {
        Value::List(self.narrative_requests().into_iter().filter(|r| r.get("target_adapter").and_then(Value::as_str) != Some("world")).collect())
    }

    /// The host reports how a host intent or a narrative request ended. A narrative request's answer
    /// travels by its adapter: a completed disclosure request is acknowledged (OMEN AT-30).
    pub fn report_outcome(&mut self, id: &str, ok: bool, code: &str) -> Result<Value> {
        self.report_outcome_measured(id, ok, code, Value::Null)
    }

    /// As `report_outcome`, with what the host measured while carrying the action out (`{name: number}`: time taken,
    /// resources used, harm done). The measures go into the outcome telemetry (`telemetry()`), for calibrating the
    /// abstract outcomes against the embodied ones (ANIMUS 14.4).
    pub fn report_outcome_measured(&mut self, id: &str, ok: bool, code: &str, measures: Value) -> Result<Value> {
        let recorded = measures.clone();
        self.rec_input("report_outcome", || Value::map([("id", id.into()), ("ok", ok.into()), ("code", code.into()), ("measures", recorded)]), |s| s.report_outcome_measured_inner(id, ok, code, measures))
    }

    /// A host executor reports how an intent it carried out ended, under its lease: `executor` and `epoch` as
    /// `host_intents` gave them. The agency commits the outcome only when `executor` holds the actor's active
    /// execution lease at `epoch` (I-14: "Revoked epoch cannot commit effects"; ANIMUS 12.2: "Reject stale executor
    /// commands with an old epoch") AND `Composition::authorise_execution` authorises `executor` over the held intent's
    /// resolved operation (`held.performs` / `held.action`; NEXUS §7, §14, AUTH-001, AUTH-005). A report under a
    /// revoked executor or epoch is refused (`NOT_AUTHORISED`), the agency records `outcome.rejected` `STALE_EPOCH`,
    /// and the intent, telemetry, and held intents stay unchanged. A report for an operation assigned to another holder
    /// (or a declared decision-state write) is refused (`NOT_AUTHORISED`) for both `ok: true` and `ok: false`, before
    /// a save and after a load alike, leaving ANIMUS state, `host_intents`, and `telemetry()` unchanged.
    /// `report_outcome` and `report_outcome_measured` name no executor: they are taken only while the intent is still
    /// held under its original lease (`given_under`, `unfenced_report_stands`) and subject to the same
    /// `Composition::authorise_execution` check.
    pub fn report_outcome_as(&mut self, id: &str, executor: &str, epoch: u64, ok: bool, code: &str, measures: Value) -> Result<Value> {
        let recorded = measures.clone();
        self.rec_input(
            "report_outcome_as",
            || Value::map([("id", id.into()), ("executor", executor.into()), ("epoch", (epoch as i64).into()), ("ok", ok.into()), ("code", code.into()), ("measures", recorded)]),
            |s| s.report_outcome_as_inner(id, executor, epoch, ok, code, measures),
        )
    }

    fn report_outcome_as_inner(&mut self, id: &str, executor: &str, epoch: u64, ok: bool, code: &str, measures: Value) -> Result<Value> {
        if let Some(prev) = self.reported_outcomes.get(id) {
            if prev.executor.as_deref() != Some(executor) || prev.epoch != Some(epoch) {
                return Err(NexusError::new(
                    ErrorCode::NotAuthorised,
                    format!("STALE_EPOCH: executor {executor} at epoch {epoch} does not hold the lease that completed {id}"),
                ));
            }
            let hash = host_outcome_hash(id, ok, code, &measures);
            if prev.payload_hash == hash {
                return Ok(prev.response.clone());
            }
            return Err(NexusError::new(
                ErrorCode::DuplicateConflict,
                format!("outcome for {id} was already reported with a different payload (NEXUS 9, I-12)"),
            ));
        }
        #[cfg(feature = "animus")]
        {
            let held = self.agency.as_ref().map_or(false, |a| a.host_intents.contains_key(id));
            if held {
                let hash = host_outcome_hash(id, ok, code, &measures);
                let resp = self.report_host_intent(id, Some((executor, epoch)), ok, code, measures)?;
                self.reported_outcomes.insert(
                    id.to_string(),
                    ReportedOutcome {
                        payload_hash: hash,
                        response: resp.clone(),
                        executor: Some(executor.to_string()),
                        epoch: Some(epoch),
                    },
                );
                return Ok(resp);
            }
        }
        let _ = (executor, epoch, ok, code, measures);
        Err(NexusError::new(ErrorCode::UnknownReference, format!("{id} is not an intent held for the host")))
    }

    fn report_outcome_measured_inner(&mut self, id: &str, ok: bool, code: &str, measures: Value) -> Result<Value> {
        if let Some(prev) = self.reported_outcomes.get(id) {
            let hash = host_outcome_hash(id, ok, code, &measures);
            if prev.payload_hash == hash {
                return Ok(prev.response.clone());
            }
            return Err(NexusError::new(
                ErrorCode::DuplicateConflict,
                format!("outcome for {id} was already reported with a different payload (NEXUS 9, I-12)"),
            ));
        }
        #[cfg(feature = "animus")]
        {
            let held = self.agency.as_ref().map_or(false, |a| a.host_intents.contains_key(id));
            if held {
                self.unfenced_report_stands(id)?;
                let hash = host_outcome_hash(id, ok, code, &measures);
                let resp = self.report_host_intent(id, None, ok, code, measures)?;
                self.reported_outcomes.insert(
                    id.to_string(),
                    ReportedOutcome {
                        payload_hash: hash,
                        response: resp.clone(),
                        executor: None,
                        epoch: None,
                    },
                );
                return Ok(resp);
            }
        }
        #[cfg(feature = "omen")]
        {
            let pending = self.narrative.as_ref().map(|n| NarrativeRunner::pending_requests(n)).unwrap_or_default();
            let open = pending.iter().find(|r| r.get("request_id").and_then(Value::as_str) == Some(id) && r.get("target_adapter").and_then(Value::as_str) != Some("world"));
            if let (Some(r), Some(n)) = (open, self.narrative.as_mut()) {
                let hash = host_outcome_hash(id, ok, code, &measures);
                // The answer travels by the request's adapter, as the studio's own runner answers them
                // (scribe src/narrative.rs): a completed request on the disclosure adapter is acknowledged —
                // `core:acknowledge_disclosure` with no status, the answer being the acknowledgment itself,
                // which is what turns the disclosed fact into audience knowledge (OMEN AT-30). A disclosure
                // that did not happen is never acknowledged; its non-completion travels as the task result it
                // is, and OMEN records no DisclosureRecord. World and host adapter requests keep the task
                // result with its status.
                let (input, payload, op) = if r.get("target_adapter").and_then(Value::as_str) == Some("disclosure") && ok {
                    (
                        omen::InputType::AcknowledgeDisclosure.as_str(),
                        Value::map([("request_id", id.into())]),
                        format!("{id}:ack"),
                    )
                } else {
                    let status = if ok { "completed" } else { "failed" };
                    (
                        INPUT_RECORD_TASK_RESULT,
                        Value::map([
                            ("request_id", id.into()),
                            ("status", status.into()),
                            ("result", Value::map([("code", code.into())])),
                            ("action_type", r.get("action_type").cloned().unwrap_or(Value::Null)),
                        ]),
                        format!("{id}:result"),
                    )
                };
                let receipt = NarrativeRunner::submit_narrative_input(n, &op, input, payload)?;
                let corr_id = r
                    .get("correlation_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| r.get("occurrence_id").and_then(Value::as_str).filter(|s| !s.is_empty()))
                    .unwrap_or(id)
                    .to_string();
                let occ_id = r.get("occurrence_id").and_then(Value::as_str).unwrap_or_default();
                let mut cause_event_ids: Vec<String> = Vec::new();
                if let Ok(page) = Provider::read_events(n, nexus::journal::NARRATIVE, 0, None, &nexus::EventFilter::any(), &self.observer, usize::MAX) {
                    for ev in page.events {
                        let matches_req = ev.payload.get("request_id").and_then(Value::as_str) == Some(id);
                        let matches_occ = !occ_id.is_empty() && ev.correlation_id.as_deref() == Some(occ_id) && ev.event_type == "disclosure.acknowledged";
                        if (matches_req || matches_occ) && !cause_event_ids.contains(&ev.event_id) {
                            cause_event_ids.push(ev.event_id.clone());
                        }
                    }
                }
                let resp = Value::map([
                    ("operation_id", id.into()),
                    ("status", receipt.status.as_str().into()),
                    ("code", receipt.code.map_or(Value::Null, |c| c.as_str().into())),
                    ("route", "narrative_request".into()),
                    ("input", input.into()),
                    ("correlation_id", corr_id.into()),
                    ("cause_event_ids", Value::List(cause_event_ids.into_iter().map(Value::from).collect())),
                ]);
                self.reported_outcomes.insert(
                    id.to_string(),
                    ReportedOutcome {
                        payload_hash: hash,
                        response: resp.clone(),
                        executor: None,
                        epoch: None,
                    },
                );
                return Ok(resp);
            }
        }
        #[cfg(not(feature = "animus"))]
        let _ = measures;
        #[cfg(all(not(feature = "animus"), not(feature = "omen")))]
        let _ = (id, ok, code);
        Err(NexusError::new(ErrorCode::UnknownReference, format!("{id} is not awaiting a host outcome")))
    }

    /// Whether an outcome reported for the held intent `id` with no executor named (`report_outcome`) may stand for the
    /// executor that holds it (I-14: "Revoked epoch cannot commit effects"; NEXUS 9; BA-CAR-001 NX-03.T3: "A stale
    /// execution lease cannot commit an outcome"). Such a report says nothing of who makes it, so it is taken only
    /// while the intent is held under the lease it was given to the host under (`given_under`): once the actor has
    /// been handed over, the executor that lost the lease could make it as well as the one that holds it now, and the
    /// report is refused (`NOT_AUTHORISED`, `STALE_EPOCH`) with nothing changed. The executor that holds the lease
    /// reports by naming it (`report_outcome_as`). A held intent saved before `given_under` was kept is taken to be
    /// held under the lease it shows.
    #[cfg(feature = "animus")]
    fn unfenced_report_stands(&self, id: &str) -> Result<()> {
        let Some(a) = self.agency.as_ref() else { return Ok(()) };
        let (Some(held), Some(i)) = (a.host_intents.get(id), a.kernel.intents.get(id)) else { return Ok(()) };
        let shown = |v: &Value| (v.get("executor").and_then(Value::as_str).unwrap_or_default().to_string(), v.get("epoch").and_then(Value::as_int).unwrap_or(-1));
        let given = held.get("given_under").map(shown).unwrap_or_else(|| shown(held));
        let now = (i.executor_id.clone(), i.execution_epoch as i64);
        if given == now {
            return Ok(());
        }
        Err(NexusError::new(
            ErrorCode::NotAuthorised,
            format!(
                "STALE_EPOCH: {id} was given to the host under {}'s lease at epoch {}, and {}'s actor has since been handed to {} at epoch {}: a report that names no executor is not taken; the executor that holds the lease reports it under its name (report_outcome_as)",
                given.0, given.1, id, now.0, now.1
            ),
        )
        .with_details(Value::map([
            ("reason", "STALE_EPOCH".into()),
            ("intent", id.into()),
            ("given_executor", given.0.as_str().into()),
            ("given_epoch", given.1.into()),
            ("lease_holder", now.0.as_str().into()),
            ("lease_epoch", now.1.into()),
        ])))
    }

    /// A host intent's result to the agency: validates both the actor's execution lease (preserving ANIMUS's
    /// `STALE_EPOCH` rejection record when a revoked executor or epoch reports) and
    /// [`authorise_host_execution`](Self::authorise_host_execution) (`Composition::authorise_execution`) over the held
    /// intent's resolved operation (`held.performs` / `held.action`) for both `ok: true` and `ok: false`, before
    /// applying the outcome through `DecisionCollector::apply_outcome` or `apply_outcome_from` (NEXUS §7, §14;
    /// AUTH-001, AUTH-005; I-14; GEN-05, GEN-06). Any refusal leaves ANIMUS state, `host_intents`, and `outcomes`
    /// unchanged.
    #[cfg(feature = "animus")]
    fn report_host_intent(&mut self, id: &str, by: Option<(&str, u64)>, ok: bool, code: &str, measures: Value) -> Result<Value> {
        let now = self.tick();
        let (actor, reporter, ty, stale_lease, record) = {
            let a = self.agency.as_mut().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session"))?;
            if !a.kernel.intents.contains_key(id) {
                a.host_intents.remove(id);
                self.forwarded_intents.remove(id);
                return Err(NexusError::new(ErrorCode::UnknownReference, format!("{id} is not an intent of the agency")));
            }
            let i = &a.kernel.intents[id];
            let actor = i.agent_id.clone();
            let reporter = by.map(|(e, _)| e.to_string()).unwrap_or_else(|| i.executor_id.clone());
            let ty = a
                .host_intents
                .get(id)
                .and_then(|h| {
                    h.get("performs")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .or_else(|| h.get("action").and_then(Value::as_str).filter(|s| !s.is_empty()))
                })
                .unwrap_or(i.action_type.as_str())
                .to_string();
            let stale_lease = by.is_some_and(|(executor, epoch)| {
                a.kernel.fidelity.leases.current(&actor).is_some() && a.kernel.fidelity.validate_epoch(&actor, executor, epoch).is_err()
            });
            // The outcome record, in one schema whoever carried the action out, read before the outcome retires the intent.
            let record = Value::map([
                ("intent", id.into()),
                ("actor", i.agent_id.as_str().into()),
                ("action", i.action_type.as_str().into()),
                ("parameters", i.parameters.clone()),
                ("executor", i.executor_id.as_str().into()),
                ("ok", ok.into()),
                ("code", code.into()),
                ("requested_tick", i.requested_tick.into()),
                ("completed_tick", now.into()),
                ("duration", (now - i.requested_tick).max(0).into()),
                ("measures", measures),
            ]);
            (actor, reporter, ty, stale_lease, record)
        };
        if !stale_lease {
            if let Err(auth_err) = self.authorise_host_execution(&actor, &reporter, &ty) {
                let op_holder = self.composition.execution_assignment(Some(&actor), &ty);
                let mut details = BTreeMap::from([
                    ("reason".into(), Value::from(if op_holder.is_some() { "EXECUTION_ASSIGNED" } else { "NOT_AUTHORISED" })),
                    ("intent".into(), id.into()),
                    ("action_type".into(), ty.as_str().into()),
                    ("actor".into(), actor.as_str().into()),
                    ("executor".into(), reporter.as_str().into()),
                ]);
                if let Some(h) = op_holder {
                    details.insert("operation_holder".into(), h.into());
                }
                let msg = if let Some(h) = op_holder {
                    format!("{id} executes {ty} for {actor}, but execution authority over {ty} for {actor} is assigned to {h}, not {reporter} (NEXUS 14, AUTH-005): outcome is refused")
                } else {
                    format!("{} (outcome for {id} is refused)", auth_err.message)
                };
                return Err(NexusError::new(ErrorCode::NotAuthorised, msg).with_details(Value::Map(details.into())));
            }
        }
        let a = self.agency.as_mut().expect("checked above");
        let mut receipt = Receipt::new(id, if ok { Status::Completed } else { Status::Failed });
        receipt.code = ErrorCode::parse(code);
        receipt.message = code.to_string();
        // The agency commits the outcome or refuses it (an executor whose lease was revoked: I-14). Only an outcome it
        // committed is one: a refused report leaves no record in the telemetry and the intent held as it was.
        match by {
            None => DecisionCollector::apply_outcome(a, &receipt)?,
            Some((executor, epoch)) => {
                let outcome = animus::ActionOutcome {
                    intent_id: id.to_string(),
                    outcome_id: format!("{id}:outcome"),
                    status: if ok { animus::IntentStatus::Committed } else { animus::IntentStatus::Failed },
                    completion_tick: now,
                    effects: a.outcome_effects(id, ok),
                    event_refs: Vec::new(),
                    reason_code: receipt.code.map(|c| c.as_str().to_string()).unwrap_or_default(),
                };
                a.kernel.apply_outcome_from(outcome, executor, epoch)?;
            }
        }
        a.host_intents.remove(id);
        self.forwarded_intents.remove(id);
        self.outcomes.push(record, self.limits.max_retained_outcomes);
        Ok(Value::map([
            ("operation_id", id.into()),
            ("status", receipt.status.as_str().into()),
            ("code", code.into()),
            ("route", "host_intent".into()),
        ]))
    }

    // ---------------------------------------------------------------------- open intents, explain (the basis)

    /// The agency's state through its own query (`kind: state`): every intent with its status, the beliefs, the plans.
    fn agency_state(&self) -> Result<Value> {
        let page = self.provider("agency")?.query_at(None, &Value::map([("kind", "state".into())]), &self.observer)?;
        Ok(page.items.into_iter().next().unwrap_or(Value::Null))
    }

    /// The actor's intent as the host reads it: `{id, actor, action, target?, parameters, state}`.
    #[allow(unused_variables)]
    fn intent_value(id: &str, v: &Value, basis: Option<Value>) -> Value {
        let mut m: BTreeMap<nexus::Text, Value> = BTreeMap::new();
        m.insert("id".into(), id.into());
        m.insert("actor".into(), v.get("agent_id").cloned().unwrap_or(Value::Null));
        m.insert("action".into(), v.get("action_type").cloned().unwrap_or(Value::Null));
        m.insert("parameters".into(), v.get("parameters").cloned().unwrap_or(Value::Null));
        m.insert("state".into(), v.get("status").cloned().unwrap_or(Value::Null));
        if let Some(target) = v.get("parameters").and_then(|p| p.get("target")) {
            m.insert("target".into(), target.clone());
        }
        if let Some(b) = basis {
            m.insert("basis".into(), b);
        }
        Value::Map(m.into())
    }

    /// The agency's open intents (not yet ended) whose action starts with `action_prefix`, through the contract.
    pub fn open_intents(&self, action_prefix: &str) -> Result<Value> {
        let state = self.agency_state()?;
        let Some(intents) = state.get("intents").and_then(Value::as_map) else {
            return Err(NexusError::new(ErrorCode::MissingCapability, "the agency's state query carries no intents"));
        };
        let mut out = Vec::new();
        for (id, v) in intents {
            let status = v.get("status").and_then(Value::as_str).unwrap_or_default();
            let terminal = matches!(status, "rejected" | "committed" | "failed" | "cancelled");
            let action = v.get("action_type").and_then(Value::as_str).unwrap_or_default();
            if !terminal && action.starts_with(action_prefix) {
                out.push(Self::intent_value(id, v, None));
            }
        }
        Ok(Value::List(out))
    }

    /// An intent with the basis behind it: the goal, its terms, and the beliefs the action rests on (ANIMUS keeps the
    /// basis; its state query does not carry it, so it is read from the kernel). Null for an unknown intent.
    pub fn explain(&self, intent_id: &str) -> Result<Value> {
        let state = self.agency_state()?;
        let Some(v) = state.get("intents").and_then(|i| i.get(intent_id)).cloned() else {
            return Ok(Value::Null);
        };
        #[cfg(feature = "animus")]
        let basis = self.agency.as_ref().and_then(|a| a.kernel.intent_basis.get(intent_id).cloned());
        #[cfg(not(feature = "animus"))]
        let basis = None;
        Ok(Self::intent_value(intent_id, &v, basis))
    }

    // --------------------------------------------------------------------------------------- the promotion question

    /// Registers the host's answer to "who becomes an actor" for committed world events of the given types: the
    /// question (`{event, candidates}`) goes to `answer`, which returns an Array of `{individual, archetype?,
    /// agent_id?}` (or of individuals), or null. Default, with no callback or an empty answer: nobody.
    pub fn set_promotion_callback(&mut self, answer: Box<dyn FnMut(&Value) -> Result<Value>>, event_types: &[String]) -> Result<Value> {
        self.rec_input("set_promotion_callback", || Value::map([("event_types", Value::List(event_types.iter().map(|t| t.as_str().into()).collect()))]), |s| s.set_promotion_callback_inner(answer, event_types))
    }

    fn set_promotion_callback_inner(&mut self, answer: Box<dyn FnMut(&Value) -> Result<Value>>, event_types: &[String]) -> Result<Value> {
        #[cfg(feature = "animus")]
        {
            let Some(a) = self.agency.as_mut() else {
                return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session: nobody could become an actor"));
            };
            let mut types: std::collections::BTreeSet<String> = event_types.iter().cloned().collect();
            types.retain(|t| !t.is_empty());
            a.promotion = Some(Promotion { answer: Some(answer), rules: Vec::new(), promoted_by: Default::default(), event_types: types.clone(), asked: Default::default(), declared: Vec::new(), timeout: self.provider_timeout.clone() });
            Ok(Value::map([("event_types", Value::List(types.into_iter().map(Value::from).collect()))]))
        }
        #[cfg(not(feature = "animus"))]
        {
            let _ = (answer, event_types);
            Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature: nobody can become an actor"))
        }
    }

    /// The project's promotion declarations, as the project writes them (`label` and `note` aside): from now on, when
    /// the world commits an event of a declared type, "who becomes an actor" is answered from them in fixed order: the
    /// default answer (Bill's ruling of 2026-12-04). A callback set with `set_promotion_callback` answers instead.
    #[cfg(feature = "animus")]
    pub fn set_promotion_rules(&mut self, rules: &[Value]) -> Result<Value> {
        self.rec_input("set_promotion_rules", || Value::map([("rules", Value::List(rules.to_vec()))]), |s| s.set_promotion_rules_inner(rules))
    }

    #[cfg(feature = "animus")]
    fn set_promotion_rules_inner(&mut self, rules: &[Value]) -> Result<Value> {
        let Some(a) = self.agency.as_mut() else {
            return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session: nobody could become an actor"));
        };
        let parsed: Vec<PromotionRule> = rules.iter().map(PromotionRule::from_value).collect::<Result<_>>()?;
        let types: std::collections::BTreeSet<String> = parsed.iter().map(|r| r.event_type.clone()).collect();
        let ids: Vec<Value> = parsed.iter().map(|r| r.id.as_str().into()).collect();
        a.promotion = Some(Promotion { answer: None, rules: parsed, promoted_by: Default::default(), event_types: types.clone(), asked: Default::default(), declared: rules.to_vec(), timeout: self.provider_timeout.clone() });
        Ok(Value::map([("event_types", Value::List(types.into_iter().map(Value::from).collect())), ("rules", Value::List(ids))]))
    }

    #[cfg(not(feature = "animus"))]
    pub fn set_promotion_rules(&mut self, _rules: &[Value]) -> Result<Value> {
        Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature: nobody can become an actor"))
    }

    pub fn clear_promotion_callback(&mut self) -> Result<Value> {
        self.rec_input("clear_promotion_callback", || Value::Null, |s| s.clear_promotion_callback_inner())
    }

    fn clear_promotion_callback_inner(&mut self) -> Result<Value> {
        #[cfg(feature = "animus")]
        {
            let Some(a) = self.agency.as_mut() else {
                return Err(NexusError::new(ErrorCode::MissingCapability, "no agency in this session"));
            };
            let asked = a.promotion.take().map_or(0, |p| p.asked.borrow().len());
            Ok(Value::map([("ok", true.into()), ("asked", (asked as i64).into())]))
        }
        #[cfg(not(feature = "animus"))]
        {
            Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature"))
        }
    }

    /// Every promotion question asked so far, with the answer and what was created or refused.
    pub fn promotions(&self) -> Value {
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            return Value::List(a.promotion.as_ref().map(|p| p.asked.borrow().clone()).unwrap_or_default());
        }
        Value::List(Vec::new())
    }

    /// The identity map the session knows: each actor with its world individual, `[{actor, entity}]`: the symbol
    /// file's `bindings` at open, and each actor promoted in play.
    pub fn actors(&self) -> Value {
        #[cfg(feature = "animus")]
        {
            return Value::List(self.agency.iter().flat_map(|a| a.kernel.agents.values())
                .filter(|actor| actor.world_entity.is_some())
                .map(|actor| Value::map([("actor", actor.agent_id.as_str().into()), ("entity", actor.entity_id().into())]))
                .collect());
        }
        #[cfg(not(feature = "animus"))]
        {
            Value::List(Vec::new())
        }
    }

    // ---------------------------------------------------------------------------------------- save and load

    /// One slot's entry in the coordinated checkpoint: its Checkpoint export under its descriptor, its state hash,
    /// its frontier, the content it was opened from, and (the world) the cursor the agency was shown up to.
    fn component<C: Checkpoint + Provider>(&self, scope: &str, p: &C, cursor: u64) -> Result<ComponentCheckpoint> {
        let d = p.describe();
        Ok(ComponentCheckpoint {
            instance_id: d.instance_id.clone(),
            engine_type: d.engine_type,
            engine_version: d.engine_version,
            content_hash: self.content_hashes.get(&d.instance_id).cloned().unwrap_or_default(),
            state_hash: p.state_hash(),
            frontier: p.get_frontier(scope)?,
            unread_suffix_start: cursor,
            payload: match (&self.world.kind, scope) {
                // A sleeping consumer still owns the suffix it has not read, even for a zero window.
                #[cfg(feature = "edict")]
                (WorldKind::Edict(w), "world") => {
                    let unread = cursor.min(self.reported_cursor);
                    #[cfg(feature = "omen")]
                    let unread = self.narrative.as_ref().map_or(unread, |n| unread.min(n.world_cursor));
                    w.export_checkpoint_after(unread)
                }
                _ => p.export_checkpoint()?,
            },
        })
    }

    /// The save block: every present slot's checkpoint in one `nexus::CoordinatedCheckpoint` (encoded, checksummed),
    /// with what the session must restore beside the slots and the hash of the export. A slot with no checkpoint
    /// export is named in `unsaved`, with the reason.
    pub fn save(&self) -> Result<Value> {
        let tick = self.tick();
        let mut cp = CoordinatedCheckpoint::new(&self.session_id, tick);
        let mut components = Vec::new();
        let mut unsaved = Vec::new();
        let mut put = |slot: &str, r: Result<ComponentCheckpoint>| match r {
            Ok(c) => {
                components.push(c.instance_id.clone());
                cp.add_component(c);
            }
            Err(e) => unsaved.push(Value::map([("slot", slot.into()), ("reason", e.code.as_str().into()), ("message", e.message.as_str().into())])),
        };
        // Use B4's acknowledged cursor. It advances through filtered events and when
        // there is no agency, unlike the sequence of the last event we displayed.
        let coordinator = ComponentCheckpoint::from_value(&self.composition.checkpoint());
        let cursor = coordinator.as_ref().map_or(self.world_cursor, |c| c.unread_suffix_start);
        put("world", self.component("world", &self.world, cursor));
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            put("agency", self.component("agency", &a.kernel, 0));
        }
        #[cfg(feature = "omen")]
        if let Some(n) = &self.narrative {
            // OMEN restores from its checkpoint (omen 0ab967e: nexus::Checkpoint for OmenDomain, content-hash locked),
            // so the narrative is a component like the others; a build or a domain without it is named in `unsaved`.
            put("narrative", self.component("narrative", n, 0));
        }
        // The composition's own record (NEXUS §18), as `Composition::checkpoint` writes it: the world cursor, the narrative
        // requests outstanding at the world with their operation ids, the receipts owed, the transaction counter, the
        // coordinator's record and the authority map. Keyed by the session id, beside the engines' components: without it a
        // restored session loses what the composition owed, and the narrative's first epoch after a load runs short.
        match coordinator {
            Ok(c) => {
                components.push(c.instance_id.clone());
                cp.add_component(c);
            }
            Err(e) => unsaved.push(Value::map([("slot", "coordinator".into()), ("reason", e.code.as_str().into()), ("message", e.message.as_str().into())])),
        }
        let save_value = Value::map([
            ("format", SAVE_FORMAT.into()),
            ("version", 1.into()),
            ("session_id", self.session_id.as_str().into()),
            ("export_hash", self.export_hash.as_str().into()),
            ("content_hashes", Value::Map(self.content_hashes.iter().map(|(k, v)| (k.into(), v.as_str().into())).collect())),
            ("seed", (self.seed as i64).into()),
            ("tick", tick.into()),
            ("graphs", Value::List(self.graphs.iter().map(|g| g.as_str().into()).collect())),
            ("cursor", (self.world_cursor as i64).into()),
            ("reported_cursor", (self.reported_cursor as i64).into()),
            ("held_parts", Value::List(self.held_parts.iter().map(|p| p.as_str().into()).collect())),
            ("stepped_tick", self.stepped_tick.into()),
            ("schedules", self.schedules()),
            ("wake_policy", self.wake_policy()),
            ("due_commands", self.due_commands()),
            ("recording", self.recorder.as_ref().map_or(Value::Null, |r| r.to_value(self))),
            ("outstanding_requests", Value::List(self.outstanding.clone())),
            ("host_intents", self.host_intents()),
            ("claimed", self.claimed_value()),
            ("action_route", self.route.as_str().into()),
            ("decision_providers", self.decision_providers()),
            ("decision_epochs", self.decision_epochs()),
            ("next_op", (self.next_op as i64).into()),
            ("telemetry", self.outcomes.to_value()),
            ("host_commands", Value::List(self.host_commands.iter().map(|(id, r)| Value::map([("id", id.as_str().into()), ("receipt", r.clone())])).collect())),
            (
                "dispatched",
                Value::List(
                    self.dispatched
                        .iter()
                        .map(|(id, d)| {
                            let mut m = BTreeMap::from([
                                ("intent".into(), Value::from(id.as_str())),
                                ("actor".into(), Value::from(d.actor.as_str())),
                                ("executor".into(), Value::from(d.executor.as_str())),
                                ("epoch".into(), Value::from(d.epoch as i64)),
                                ("action_type".into(), Value::from(d.action_type.as_str())),
                            ]);
                            if !d.lease_fenced {
                                m.insert("lease_fenced".into(), Value::Bool(false));
                            }
                            Value::Map(m.into())
                        })
                        .collect(),
                ),
            ),
            ("representation_changes", self.representation_changes()),
            ("aggregate_accounts", Value::Map(self.transitions_done.iter().map(|(c, a)| (c.into(), a.as_str().into())).collect())),
            ("components", Value::List(components.into_iter().map(|c| c.into()).collect())),
            ("unsaved", Value::List(unsaved)),
            ("checkpoint", cp.encode().into()),
        ]);
        let save_value = {
            let mut m = match save_value {
                Value::Map(m) => m,
                _ => unreachable!(),
            };
            let prof = self.composition.profile();
            if prof.kind != nexus::provider::ProfileKind::InProcess || !prof.required.is_empty() || !prof.required_schemas.is_empty() {
                m.insert("profile".into(), prof.to_value());
            }
            if !self.reported_outcomes.is_empty() {
                m.insert(
                    "reported_outcomes".into(),
                    Value::Map(self.reported_outcomes.iter().map(|(k, v)| (k.into(), v.to_value())).collect()),
                );
            }
            let history = self.retention();
            if history != history::Retention::default() {
                m.insert("history_retention".into(), history.value());
            }
            if self.limits != SessionLimits::default() {
                m.insert("limits".into(), self.limits.to_value());
            }
            if self.outcomes.evicted() > 0 {
                m.insert("outcomes_evicted".into(), (self.outcomes.evicted() as i64).into());
            }
            if !self.transition_answers.is_empty() {
                m.insert("representation_answers".into(), Value::List(self.transition_answers.clone()));
            }
            #[cfg(feature = "animus")]
            {
                // Even an empty index distinguishes fresh physical work from a pre-index checkpoint.
                if self.agency.as_ref().is_some_and(|a| !a.host_intents.is_empty()) {
                    let index = self.forwarded_intents.iter().map(|(id, receipt)| {
                        let answer = if receipt_terminal(receipt) { receipt.clone() } else { Value::Null };
                        (id.into(), answer)
                    }).collect();
                    m.insert("forwarded_intents".into(), Value::Map(index));
                }
                if !self.pending_decision_authorities.is_empty() {
                    m.insert(
                        "pending_decision_authorities".into(),
                        Value::List(self.pending_decision_authorities.iter().map(|a| a.as_str().into()).collect()),
                    );
                }
                if let Some(a) = &self.agency {
                    if !a.promotion_beliefs.is_empty() {
                        m.insert("promotion_beliefs".into(), Value::List(a.promotion_beliefs.clone()));
                    }
                    if let Some(pending) = &a.pending_host_intents {
                        m.insert("agency_pending_host_intents".into(), Value::Map(pending.clone().into()));
                    }
                    if !a.refused.is_empty() {
                        m.insert("agency_refused".into(), Value::List(a.refused.iter().map(Refused::to_value).collect()));
                    }
                    m.insert("agency_max_queue_depth".into(), (a.kernel.cfg.max_queue_depth as i64).into());
                    if !a.kernel.cfg.catch_up {
                        m.insert("agency_catch_up".into(), false.into());
                    }
                }
            }
            Value::Map(m)
        };
        Ok(save_value)
    }

    /// The epoch of each actor's decision lease as the world granted it (ED-A020): the lease holder's own record of
    /// its leases, which it fences its intents by. The world keeps the leases in its own checkpoint (EDICT format 3,
    /// Addendum 01 E12.3), so a load gives the agency back its epochs from here and asks the world for nothing.
    fn decision_epochs(&self) -> Value {
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            return Value::Map(a.decision_epochs.iter().map(|(k, e)| (k.into(), (*e as i64).into())).collect());
        }
        Value::Map(Default::default())
    }

    fn claimed_value(&self) -> Value {
        #[cfg(feature = "animus")]
        {
            return Value::Map(self.agency.as_ref().map(|a| a.claimed.iter().map(|(k, v)| (k.into(), v.as_str().into())).collect()).unwrap_or_default());
        }
        #[cfg(not(feature = "animus"))]
        {
            Value::Map(BTreeMap::new().into())
        }
    }

    /// Restores a save block into a session opened afresh from the export (the coordinator refuses a target tick in
    /// the past, so a load is always a fresh session). The manifest is validated whole before anything is restored
    /// (NEXUS §18: "On restore, validate the complete manifest", then "restore all components"): a changed export
    /// (`EXPORT_CHANGED`), a checkpoint that fails its checksum or content-hash lock (`INVALID_SCHEMA`,
    /// `INCOMPATIBLE_VERSION`), a component of another engine version than its slot's (`INCOMPATIBLE_VERSION`; a
    /// checkpoint of another version of an engine is not restored into this one, I-22), a save holding a slot this
    /// build has not (`MISSING_CAPABILITY`) and a present slot the save could not keep (`INCOMPLETE_SAVE`, unless
    /// `restart_unsaved` lets it restart from the export; never the agency, whose operation ids a restarted kernel
    /// would issue again) are refused with nothing restored, a host world never
    /// asked. Then the composition's record, which `Composition::restore` validates itself, and each slot from its
    /// component, the world last; a payload an engine refuses there is that engine's own validation of its
    /// checkpoint. A slot restored to another state hash than it saved is reported in `mismatched`, not refused. A
    /// claim the restored agency's leases do not back (an agency that restarted from the export) is not restored and
    /// is named in `claims_lapsed`; what the executors had at the world is validated strictly in Pass 1 (requiring a
    /// non-empty `action_type` and valid fields on every `dispatched` entry, refusing `INVALID_SCHEMA` with nothing
    /// restored otherwise), kept with its `action_type` and lease/assignment mode, and revalidated before the world's
    /// next advance.
    pub fn load(dir: &str, world_id: &str, block: &Value, host_world: Option<Box<dyn HostWorld>>, restart_unsaved: bool) -> Result<(Session, Value)> {
        Self::load_with(dir, world_id, block, host_world, restart_unsaved, None, None)
    }

    /// Restore across a compatible export change. Supply archived package objects in
    /// `previous_world`, `previous_agency`, `previous_symbols` or `previous_pack` (OMEN).
    /// Unspecified files must match. EDICT allows new initial attribute values and
    /// report text. ANIMUS allows new initial needs/preferences, perception confidence
    /// and belief decay rates. Saved records win over initial values. OMEN accepts
    /// `graph_replacements` (old to new) and `node_replacements`, `role_replacements`
    /// and `obligation_replacements` indexed by the destination graph then old id.
    /// The saved export and its component hashes must match the supplied evidence.
    pub fn load_migrated(dir: &str, world_id: &str, block: &Value, host_world: Option<Box<dyn HostWorld>>, restart_unsaved: bool, migration: &Value) -> Result<(Session, Value)> {
        let transition = migration::Migration::parse(block, migration)?;
        Self::load_with(dir, world_id, block, host_world, restart_unsaved, None, Some(&transition))
    }

    /// `load`, for a replay as well: with `recorded` (the decision records of a recording, by provider name) every
    /// decision provider the save names is registered as one that answers from those records, with no live dispatch
    /// (NEXUS §19: "Replay with live dispatch disabled"), ORACLE's adapter and the host's own alike.
    fn load_with(dir: &str, world_id: &str, block: &Value, host_world: Option<Box<dyn HostWorld>>, restart_unsaved: bool, recorded: Option<&BTreeMap<String, Vec<Value>>>, migration: Option<&migration::Migration<'_>>) -> Result<(Session, Value)> {
        if block.as_map().is_none() || block.get("format").and_then(Value::as_str) != Some(SAVE_FORMAT) {
            return Err(bad(format!("not a {SAVE_FORMAT} block")));
        }
        match block.get("version") {
            Some(Value::Int(1)) => {}
            Some(Value::Int(v)) => {
                return Err(NexusError::new(
                    ErrorCode::IncompatibleVersion,
                    format!("unsupported {SAVE_FORMAT} version {v}; version 1 is supported"),
                ));
            }
            _ => {
                return Err(bad(format!("{SAVE_FORMAT} must carry integer version 1")));
            }
        }
        let seed = match block.get("seed") {
            None | Some(Value::Null) => 0u64,
            Some(Value::Int(v)) if *v >= 0 => *v as u64,
            Some(_) => return Err(bad("save field `seed` must be a non-negative integer (NEXUS 18)")),
        };
        let graphs: Vec<String> = match block.get("graphs") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => l
                .iter()
                .enumerate()
                .map(|(idx, g)| {
                    g.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| bad(format!("save field `graphs[{idx}]` must be a string (NEXUS 18)")))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `graphs` must be a list of strings (NEXUS 18)")),
        };
        let profile = match block.get("profile") {
            None | Some(Value::Null) => nexus::Profile::default(),
            Some(v) => nexus::Profile::from_value(v)?,
        };
        #[cfg(feature = "omen")]
        let graphs = match migration {
            Some(m) => graphs.into_iter().map(|g| m.policy.graph_replacements.get(&g).cloned().unwrap_or(g)).collect(),
            None => graphs,
        };
        let mut s = Session::open_routed(dir, world_id, seed, host_world, &graphs, ActionRoute::Actor, profile, migration)?;
        let export_hash = block.get("export_hash").and_then(Value::as_str).unwrap_or_default();
        if migration.is_none() && export_hash != s.export_hash {
            return Err(NexusError::new(ErrorCode::IncompatibleVersion, "EXPORT_CHANGED: the save was made with another export"));
        }
        // ANIMUS checks the configuration hash when restoring, so set its window before loading any slot.
        if let Some(v) = block.get("history_retention") {
            s.apply_retention(history::Retention::parse(v)?)?;
        }
        let encoded = block.get("checkpoint").and_then(Value::as_str).ok_or_else(|| bad("the save has no checkpoint"))?;
        let expected: BTreeMap<String, String> = block.get("content_hashes").and_then(Value::as_map).map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|x| (k.into(), x.to_string()))).collect()).unwrap_or_default();
        let cp = CoordinatedCheckpoint::decode_and_verify(encoded, &expected)?;
        let mut required_hashes = s.content_hashes.clone();
        if let Some(m) = migration {
            m.check_components(&s.slots, &cp, &mut required_hashes)?;
        }

        let world_instance = Provider::describe(&s.world).instance_id;
        #[cfg(feature = "animus")]
        let agency_instance = s.agency.as_ref().map(|a| Provider::describe(&a.kernel).instance_id);
        #[cfg(feature = "omen")]
        let narrative_instance = s.narrative.as_ref().map(|n| Provider::describe(n).instance_id);
        // Each present slot: its name, its instance id and the engine version its descriptor names (the version a
        // component of that slot is checked against, I-22). The composition's own record checks its own in
        // `Composition::restore`.
        #[allow(unused_mut)]
        let mut present: Vec<(&str, String, String)> = vec![("world", world_instance.clone(), Provider::describe(&s.world).engine_version)];
        // And the engine type each slot's descriptor names: a component is restored only into a slot of its own engine.
        #[allow(unused_mut)]
        let mut engine_types: BTreeMap<&str, String> = BTreeMap::from([("world", Provider::describe(&s.world).engine_type)]);
        #[cfg(feature = "animus")]
        if let Some(id) = &agency_instance {
            present.push(("agency", id.clone(), s.agency.as_ref().map(|a| Provider::describe(&a.kernel).engine_version).unwrap_or_default()));
            engine_types.insert("agency", s.agency.as_ref().map(|a| Provider::describe(&a.kernel).engine_type).unwrap_or_default());
        }
        #[cfg(feature = "omen")]
        if let Some(id) = &narrative_instance {
            present.push(("narrative", id.clone(), s.narrative.as_ref().map(|n| Provider::describe(n).engine_version).unwrap_or_default()));
            engine_types.insert("narrative", s.narrative.as_ref().map(|n| Provider::describe(n).engine_type).unwrap_or_default());
        }

        // First pass (NEXUS §18: "On restore, validate the complete manifest", then "restore all components"). The
        // manifest's checksum and its components' content hashes against the block are verified above; here every
        // component is checked against the slot it belongs to, and the save against every present slot. Nothing is
        // restored until all of it holds, so a refusal in this pass asks no host world to restore anything.
        let mut coordinator: Option<&ComponentCheckpoint> = None;
        let mut slots: Vec<(&str, &ComponentCheckpoint)> = Vec::new();
        for (id, c) in &cp.components {
            // The composition's own record is identified by the session id; no engine shares it. It is validated by
            // `Composition::restore` itself, which runs before any slot is restored below.
            if c.instance_id == s.session_id {
                coordinator = Some(c);
                continue;
            }
            // The export this session opened must be the one the component was saved from.
            if let Some(h) = required_hashes.get(id) {
                if !c.content_hash.is_empty() && h != &c.content_hash {
                    return Err(NexusError::new(ErrorCode::IncompatibleVersion, format!("EXPORT_CHANGED: {} was saved from another export", c.engine_type)));
                }
            }
            let (scope, version) = present.iter().find(|(_, i, _)| i == id).map(|(s, _, v)| (*s, v.clone())).ok_or_else(|| {
                NexusError::new(ErrorCode::MissingCapability, format!("the save holds a checkpoint for {} ({}) and this session has no such slot", c.engine_type, c.instance_id))
            })?;
            // A checkpoint of another engine than the slot's is not restored into it, whatever its instance id says.
            let engine_type = engine_types.get(scope).cloned().unwrap_or_default();
            if c.engine_type != engine_type {
                return Err(NexusError::new(ErrorCode::IncompatibleVersion, format!("the {scope} checkpoint ({}) is of engine {}; this session's {scope} is {engine_type}", c.instance_id, c.engine_type)));
            }
            // A checkpoint of another version of the slot's engine is not restored into this one (I-22).
            if c.engine_version != version {
                return Err(NexusError::new(ErrorCode::IncompatibleVersion, format!("the {} checkpoint ({}) is of {} version {}; this session's {} is {}", scope, c.instance_id, c.engine_type, c.engine_version, c.engine_type, version)));
            }
            slots.push((scope, c));
        }
        // The components stand at one frontier (NEXUS §18: the manifest is one coordinated cut). The save's tick is the
        // manifest's; the world, which advances with every authorized tick, stands exactly at it; the agency and the
        // narrative stand at the last tick they took part in, which is never beyond the world's (a part that read or
        // decided past the tick everything else is restored to) nor beyond the coordinator's record (a tick nobody
        // authorized). A part behind the world is one that was not due, or was held out, in the last ticks.
        let inconsistent = |what: String| NexusError::new(ErrorCode::InvalidSchema, format!("INCONSISTENT_FRONTIER: {what}"));
        if let Some(tick) = block.get("tick").and_then(Value::as_int) {
            if tick != cp.tick {
                return Err(inconsistent(format!("the save is of tick {tick} and its checkpoint's manifest of tick {}", cp.tick)));
            }
        }
        for (scope, c) in &slots {
            let tick = c.frontier.tick;
            if *scope == "world" {
                if tick != cp.tick {
                    return Err(inconsistent(format!("the world's checkpoint ({}) stands at tick {tick} and the manifest at tick {}", c.instance_id, cp.tick)));
                }
                continue;
            }
            if tick > cp.tick {
                return Err(inconsistent(format!("the {scope}'s checkpoint ({}) stands at tick {tick}, beyond the manifest's tick {}", c.instance_id, cp.tick)));
            }
            if let Some(k) = coordinator.filter(|k| tick > k.frontier.tick) {
                return Err(inconsistent(format!("the {scope}'s checkpoint ({}) stands at tick {tick}, beyond the coordinator's record at tick {}", c.instance_id, k.frontier.tick)));
            }
        }
        // A present slot the save has no component for: refused, or restarted from the export as the host accepts.
        let mut restarted = Vec::new();
        for (scope, id, _) in &present {
            if !cp.components.contains_key(id) {
                restarted.push(scope.to_string());
            }
        }
        if !restarted.is_empty() && !restart_unsaved {
            return Err(NexusError::new(ErrorCode::MissingCapability, format!("INCOMPLETE_SAVE: the save kept no checkpoint for {} and this session has it; pass restart_unsaved to let it restart from the export", restarted.join(", "))));
        }
        // The agency never restarts from the export (NEXUS 18: a restore that cannot be completed is "rejected without
        // a partial session restore"): the world and the composition keep what it decided under its operation ids, and
        // a kernel restarted from the export issues the same ids again for other decisions, which the world refuses
        // for ever (DUPLICATE_CONFLICT), so the session it gave could never step.
        if restarted.iter().any(|r| r == "agency") {
            return Err(NexusError::new(
                ErrorCode::MissingCapability,
                "INCOMPLETE_SAVE: the save kept no checkpoint for agency, and the agency cannot restart from the export: the world and the composition hold what it decided under operation ids a restarted agency would issue again for other decisions",
            ));
        }
        // The decision providers the saved session had registered with the agency (the kernel saves none): ORACLE's
        // adapter is the library's to register again, and a build without it cannot, so the save is refused here,
        // before anything is restored. A provider of the host's own code is the host's to register again.
        let saved_providers: Vec<(String, String)> = match block.get("decision_providers") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => l
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    let name = p
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|x| !x.is_empty())
                        .ok_or_else(|| bad(format!("decision_providers[{idx}] lacks non-empty string `name` (NEXUS 18)")))?;
                    let kind = p
                        .get("kind")
                        .and_then(Value::as_str)
                        .filter(|x| !x.is_empty())
                        .ok_or_else(|| bad(format!("decision_providers[{idx}] lacks non-empty string `kind` (NEXUS 18)")))?;
                    Ok((name.to_string(), kind.to_string()))
                })
                .collect::<Result<Vec<_>>>()?,
            Some(_) => return Err(bad("save field `decision_providers` must be a list (NEXUS 18)")),
        };
        #[cfg(not(all(feature = "animus", feature = "oracle")))]
        if let Some((name, _)) = saved_providers.iter().find(|(_, kind)| kind == PROVIDER_KIND_ORACLE) {
            return Err(NexusError::new(ErrorCode::MissingCapability, format!("the save's decision provider {name} is ORACLE's adapter, and this library was built without the animus and oracle features")));
        }
        // Validate every remaining save-block metadata section strictly in Pass 1 BEFORE ANY component or HostWorld
        // is restored (NEXUS §18, GEN-05, SYS-R04.T5).
        let parsed_dispatched = parse_dispatched(block)?;
        let parsed_cursor = match block.get("cursor") {
            None | Some(Value::Null) => 0u64,
            Some(Value::Int(c)) if *c >= 0 => *c as u64,
            Some(_) => return Err(bad("save field `cursor` must be a non-negative integer (NEXUS 18)")),
        };
        let parsed_reported_cursor = match block.get("reported_cursor") {
            None | Some(Value::Null) => parsed_cursor,
            Some(Value::Int(c)) if *c >= 0 => *c as u64,
            Some(_) => return Err(bad("save field `reported_cursor` must be a non-negative integer (NEXUS 18)")),
        };
        let parsed_next_op = match block.get("next_op") {
            None | Some(Value::Null) => 0u64,
            Some(Value::Int(n)) if *n >= 0 => *n as u64,
            Some(_) => return Err(bad("save field `next_op` must be a non-negative integer (NEXUS 18)")),
        };
        let parsed_stepped_tick = match block.get("stepped_tick") {
            None | Some(Value::Null) => None,
            Some(Value::Int(t)) => Some(*t),
            Some(_) => return Err(bad("save field `stepped_tick` must be an integer (NEXUS 18)")),
        };
        let parsed_held_parts: std::collections::BTreeSet<String> = match block.get("held_parts") {
            None | Some(Value::Null) => Default::default(),
            Some(Value::List(l)) => l
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    let name = p
                        .as_str()
                        .ok_or_else(|| bad(format!("save field `held_parts[{idx}]` must be a string (NEXUS 18)")))?;
                    if nexus::ScheduledPart::parse(name).is_none() {
                        return Err(bad(format!("save field `held_parts[{idx}]` names unknown part {name:?} (NEXUS 18)")));
                    }
                    Ok(name.to_string())
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `held_parts` must be a list (NEXUS 18)")),
        };
        let parsed_schedules: Vec<(String, nexus::PartSchedule)> = match block.get("schedules") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Map(m)) => m
                .iter()
                .map(|(part, schedule)| {
                    if nexus::ScheduledPart::parse(part).is_none() {
                        return Err(bad(format!("save field `schedules` names unknown part {part:?} (NEXUS 18)")));
                    }
                    s.part_scope(part)?;
                    Ok((part.into(), nexus::PartSchedule::from_value(schedule)?))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `schedules` must be an object (NEXUS 18)")),
        };
        let parsed_wake_policy: Vec<(String, Vec<String>)> = match block.get("wake_policy") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Map(m)) => m
                .iter()
                .map(|(part, types)| {
                    if nexus::ScheduledPart::parse(part).is_none() {
                        return Err(bad(format!("save field `wake_policy` names unknown part {part:?} (NEXUS 18)")));
                    }
                    s.part_scope(part)?;
                    let list = types
                        .as_list()
                        .ok_or_else(|| bad(format!("save field `wake_policy.{part}` must be a list of strings (NEXUS 18)")))?;
                    let parsed = list
                        .iter()
                        .enumerate()
                        .map(|(idx, t)| {
                            t.as_str()
                                .filter(|x| !x.is_empty())
                                .map(str::to_string)
                                .ok_or_else(|| bad(format!("save field `wake_policy.{part}[{idx}]` must be a non-empty string (NEXUS 18)")))
                        })
                        .collect::<Result<Vec<_>>>()?;
                    Ok((part.into(), parsed))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `wake_policy` must be an object (NEXUS 18)")),
        };
        let parsed_pending_wakes: Vec<(String, Vec<String>)> = match block.get("pending_wakes") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Map(m)) => m
                .iter()
                .map(|(part, reasons)| {
                    if nexus::ScheduledPart::parse(part).is_none() {
                        return Err(bad(format!("save field `pending_wakes` names unknown part {part:?} (NEXUS 18)")));
                    }
                    s.part_scope(part)?;
                    let list = reasons
                        .as_list()
                        .ok_or_else(|| bad(format!("save field `pending_wakes.{part}` must be a list of strings (NEXUS 18)")))?;
                    let parsed = list
                        .iter()
                        .enumerate()
                        .map(|(idx, r)| {
                            r.as_str()
                                .map(str::to_string)
                                .ok_or_else(|| bad(format!("save field `pending_wakes.{part}[{idx}]` must be a string (NEXUS 18)")))
                        })
                        .collect::<Result<Vec<_>>>()?;
                    Ok((part.into(), parsed))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `pending_wakes` must be an object (NEXUS 18)")),
        };
        let parsed_due_commands: Vec<(Tick, Value)> = match block.get("due_commands") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => l
                .iter()
                .enumerate()
                .map(|(idx, due)| {
                    let obj = due
                        .as_map()
                        .ok_or_else(|| bad(format!("save field `due_commands[{idx}]` must be an object (NEXUS 18)")))?;
                    let tick = obj
                        .get("tick")
                        .and_then(Value::as_int)
                        .ok_or_else(|| bad(format!("save field `due_commands[{idx}].tick` must be an integer (NEXUS 18)")))?;
                    let cmd = obj
                        .get("command")
                        .ok_or_else(|| bad(format!("save field `due_commands[{idx}]` lacks `command` (NEXUS 18)")))?;
                    parse_host_command(cmd)
                        .map_err(|e| bad(format!("save field `due_commands[{idx}].command`: {}", e.message)))?;
                    Ok((tick, cmd.clone()))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `due_commands` must be a list (NEXUS 18)")),
        };
        let parsed_host_commands: Vec<(String, Value)> = match block.get("host_commands") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => l
                .iter()
                .enumerate()
                .map(|(idx, c)| {
                    let obj = c
                        .as_map()
                        .ok_or_else(|| bad(format!("save field `host_commands[{idx}]` must be an object (NEXUS 18)")))?;
                    let id = obj
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|x| !x.is_empty())
                        .ok_or_else(|| bad(format!("save field `host_commands[{idx}]` lacks non-empty string `id` (NEXUS 18)")))?;
                    let receipt = obj
                        .get("receipt")
                        .filter(|r| r.as_map().is_some())
                        .ok_or_else(|| bad(format!("save field `host_commands[{idx}]` lacks object `receipt` (NEXUS 18)")))?;
                    let status = receipt
                        .get("status")
                        .and_then(Value::as_str)
                        .ok_or_else(|| bad(format!("save field `host_commands[{idx}].receipt` lacks string `status` (NEXUS 18)")))?;
                    if nexus::Status::parse(status).is_none() {
                        return Err(bad(format!("save field `host_commands[{idx}].receipt.status` is unknown status {status:?} (NEXUS 18)")));
                    }
                    Ok((id.to_string(), receipt.clone()))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `host_commands` must be a list (NEXUS 18)")),
        };
        let parsed_transitions: BTreeMap<String, representation::Transition> = match block.get("representation_changes") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(Value::List(l)) => l
                .iter()
                .map(|t| representation::Transition::from_value(t).map(|t| (t.operation_id.clone(), t)))
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `representation_changes` must be a list (NEXUS 18)")),
        };
        let parsed_transitions_done: BTreeMap<String, String> = match block.get("aggregate_accounts") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(Value::Map(m)) => m
                .iter()
                .map(|(c, a)| {
                    let acct = a
                        .as_str()
                        .filter(|x| !x.is_empty())
                        .ok_or_else(|| bad(format!("save field `aggregate_accounts.{c}` must be a non-empty string (NEXUS 18)")))?;
                    Ok((c.into(), acct.to_string()))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `aggregate_accounts` must be an object (NEXUS 18)")),
        };
        let parsed_transition_answers: Vec<Value> = match block.get("representation_answers") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => l.clone(),
            Some(_) => return Err(bad("save field `representation_answers` must be a list (NEXUS 18)")),
        };
        let parsed_outstanding: Vec<Value> = match block.get("outstanding_requests") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => l.clone(),
            Some(_) => return Err(bad("save field `outstanding_requests` must be a list (NEXUS 18)")),
        };
        let parsed_reported_outcomes: BTreeMap<String, ReportedOutcome> = match block.get("reported_outcomes") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(Value::Map(m)) => m
                .iter()
                .map(|(id, v)| {
                    if id.is_empty() {
                        return Err(bad("save field `reported_outcomes` has an empty key (NEXUS 18)"));
                    }
                    Ok((id.into(), ReportedOutcome::from_value(v)?))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `reported_outcomes` must be an object (NEXUS 18)")),
        };
        let parsed_limits = match block.get("limits") {
            None | Some(Value::Null) => SessionLimits::default(),
            Some(v) => SessionLimits::from_value(v)?,
        };
        let parsed_outcomes_evicted = match block.get("outcomes_evicted") {
            None | Some(Value::Null) => 0u64,
            Some(Value::Int(n)) if *n >= 0 => *n as u64,
            Some(_) => return Err(bad("save field `outcomes_evicted` must be a non-negative integer (NEXUS 18)")),
        };
        let parsed_telemetry: Vec<Value> = match block.get("telemetry") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => l.clone(),
            Some(_) => return Err(bad("save field `telemetry` must be a list (NEXUS 18)")),
        };
        let parsed_route = match block.get("action_route") {
            None | Some(Value::Null) => "actor",
            Some(Value::Str(s)) if s == "actor" => "actor",
            Some(Value::Str(s)) if s == "performs" => "performs",
            Some(other) => return Err(bad(format!("save field `action_route` must be \"actor\" or \"performs\", not {}", nexus::json::encode(other)))),
        };
        #[cfg(feature = "animus")]
        let parsed_claimed: BTreeMap<String, String> = match block.get("claimed") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(Value::Map(m)) => m
                .iter()
                .map(|(k, v)| {
                    let exec = v
                        .as_str()
                        .filter(|x| !x.is_empty())
                        .ok_or_else(|| bad(format!("save field `claimed.{k}` must be a non-empty string (NEXUS 18)")))?;
                    Ok((k.into(), exec.to_string()))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `claimed` must be an object (NEXUS 18)")),
        };
        #[cfg(feature = "animus")]
        let parsed_pending_host_intents: Option<BTreeMap<nexus::Text, Value>> = match block.get("agency_pending_host_intents") {
            None | Some(Value::Null) => None,
            Some(Value::Map(m)) => Some(m.clone().into_inner()),
            Some(_) => return Err(bad("save field `agency_pending_host_intents` must be an object (NEXUS 18)")),
        };
        #[cfg(feature = "animus")]
        let parsed_agency_refused: Vec<Refused> = match block.get("agency_refused") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => l.iter().map(Refused::from_value).collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `agency_refused` must be a list (NEXUS 18)")),
        };
        #[cfg(feature = "animus")]
        let parsed_agency_queue_depth: Option<usize> = match block.get("agency_max_queue_depth") {
            None | Some(Value::Null) => None,
            Some(Value::Int(n)) if *n > 0 => Some(usize::try_from(*n).map_err(|_| bad("save field `agency_max_queue_depth` out of range (NEXUS 18)"))?),
            Some(_) => return Err(bad("save field `agency_max_queue_depth` must be a positive integer (NEXUS 18)")),
        };
        #[cfg(feature = "animus")]
        let parsed_agency_catch_up: Option<bool> = match block.get("agency_catch_up") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(on)) => Some(*on),
            Some(_) => return Err(bad("save field `agency_catch_up` must be true or false (NEXUS 18)")),
        };
        #[cfg(feature = "animus")]
        let parsed_host_intents: Vec<Value> = match block.get("host_intents") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => {
                for (idx, h) in l.iter().enumerate() {
                    if h.get("id").and_then(Value::as_str).filter(|x| !x.is_empty()).is_none() {
                        return Err(bad(format!("save field `host_intents[{idx}]` lacks non-empty string `id` (NEXUS 18)")));
                    }
                }
                l.clone()
            }
            Some(_) => return Err(bad("save field `host_intents` must be a list (NEXUS 18)")),
        };
        #[cfg(feature = "animus")]
        let parsed_forwarded = parse_forwarded_intents(block, &parsed_host_intents, &parsed_host_commands)?;
        #[cfg(feature = "animus")]
        let parsed_identity: BTreeMap<String, String> = match block.get("identity") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(Value::List(l)) => l
                .iter()
                .enumerate()
                .map(|(idx, a)| {
                    let actor = a
                        .get("actor")
                        .and_then(Value::as_str)
                        .filter(|x| !x.is_empty())
                        .ok_or_else(|| bad(format!("save field `identity[{idx}]` lacks non-empty string `actor` (NEXUS 18)")))?;
                    let entity = a
                        .get("entity")
                        .and_then(Value::as_str)
                        .filter(|x| !x.is_empty())
                        .ok_or_else(|| bad(format!("save field `identity[{idx}]` lacks non-empty string `entity` (NEXUS 18)")))?;
                    Agency::world_entity(&world_instance, entity)?;
                    Ok((actor.to_string(), entity.to_string()))
                })
                .collect::<Result<_>>()?,
            Some(_) => return Err(bad("save field `identity` must be a list (NEXUS 18)")),
        };
        #[cfg(feature = "animus")]
        let parsed_promotion_beliefs: Vec<Value> = match block.get("promotion_beliefs") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => {
                for (idx, b) in l.iter().enumerate() {
                    parse_host_command(b)
                        .map_err(|e| bad(format!("save field `promotion_beliefs[{idx}]`: {}", e.message)))?;
                }
                l.clone()
            }
            Some(_) => return Err(bad("save field `promotion_beliefs` must be a list (NEXUS 18)")),
        };
        #[cfg(feature = "animus")]
        let parsed_pending_auth: Vec<String> = match block.get("pending_decision_authorities") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::List(l)) => {
                let list = l
                    .iter()
                    .enumerate()
                    .map(|(idx, a)| {
                        a.as_str()
                            .filter(|x| !x.is_empty())
                            .map(str::to_string)
                            .ok_or_else(|| bad(format!("save field `pending_decision_authorities[{idx}]` must be a non-empty string (NEXUS 18)")))
                    })
                    .collect::<Result<Vec<_>>>()?;
                if !list.is_empty() && s.agency.is_none() {
                    return Err(NexusError::new(ErrorCode::UnknownReference, "pending_decision_authorities names actors but this session has no agency"));
                }
                list
            }
            Some(_) => return Err(bad("save field `pending_decision_authorities` must be a list (NEXUS 18)")),
        };
        #[cfg(not(feature = "animus"))]
        if let Some(raw) = block.get("pending_decision_authorities").filter(|v| **v != Value::Null) {
            let list = raw.as_list().ok_or_else(|| bad("save field `pending_decision_authorities` must be a list (NEXUS 18)"))?;
            if !list.is_empty() {
                return Err(NexusError::new(ErrorCode::UnknownReference, "pending_decision_authorities names actors but this build has no agency"));
            }
        }
        #[cfg(feature = "animus")]
        let parsed_decision_epochs: Option<BTreeMap<String, u64>> = match block.get("decision_epochs") {
            None | Some(Value::Null) => None,
            Some(Value::Map(m)) => {
                let mut out = BTreeMap::new();
                for (k, v) in m {
                    let ep = v
                        .as_int()
                        .and_then(|e| u64::try_from(e).ok())
                        .ok_or_else(|| bad(format!("save field `decision_epochs.{k}` must be a non-negative integer (NEXUS 18)")))?;
                    out.insert(k.to_string(), ep);
                }
                Some(out)
            }
            Some(_) => return Err(bad("save field `decision_epochs` must be an object (NEXUS 18)")),
        };
        if let Some(r) = block.get("recording").filter(|r| **r != Value::Null) {
            recording::Recorder::validate(r)?;
        }

        // Second pass: everything is restored. The composition's own record first: `Composition::restore` validates it
        // (engine type and version, session, state hash, a composition that has not stepped) before it changes anything,
        // so its refusal too comes with nothing restored. Then each in-memory slot (`agency`, `narrative`) is restored
        // and any agency-actor references in the save (such as `pending_decision_authorities`) are verified against the
        // restored agency BEFORE the world slot is touched. The world slot is always restored last so a caller's
        // external `HostWorld` is never mutated by any refused load (NEXUS §18, GEN-05, SYS-R04.T5).
        let mut restored = Vec::new();
        let mut mismatched = Vec::new();
        if let Some(c) = coordinator {
            s.composition.restore(&c.to_value())?;
            if let Some(Value::Map(ids)) = c.payload.get("identities") {
                s.identities = ids.iter().filter_map(|(entity, actor)| actor.as_str().map(|a| (entity.into(), a.to_string()))).collect();
            }
            #[cfg(feature = "animus")]
            if let Some(Value::Map(scopes)) = c.payload.get("operation_scopes") {
                collect_decision_state_ops_from_map(scopes, &mut s.decision_state_ops);
            }
            restored.push("coordinator".into());
        }
        let mut world: Option<(&str, &ComponentCheckpoint)> = None;
        #[cfg(feature = "animus")]
        if let (Some(depth), Some(a)) = (parsed_agency_queue_depth, s.agency.as_mut()) {
            a.kernel.cfg.max_queue_depth = depth;
        }
        #[cfg(feature = "animus")]
        if let (Some(on), Some(a)) = (parsed_agency_catch_up, s.agency.as_mut()) {
            a.kernel.cfg.catch_up = on;
        }
        for (scope, c) in &slots {
            if *scope == "world" {
                world = Some((scope, c));
                continue;
            }
            let translated = migration.map(|m| m.payload(&s, scope, c)).transpose()?;
            let (applied, hash) = s.restore_component(scope, translated.as_ref().unwrap_or(&c.payload))?;
            if let Some(m) = Self::state_mismatch(scope, c, applied, &hash) {
                mismatched.push(m);
            }
            restored.push(scope.to_string());
        }
        // Validate references against the restored in-memory agency BEFORE touching the world / HostWorld.
        #[cfg(feature = "animus")]
        if let Some(a) = s.agency.as_ref() {
            for actor in &parsed_pending_auth {
                if !a.kernel.agents.contains_key(actor) {
                    return Err(NexusError::new(
                        ErrorCode::UnknownReference,
                        format!("save field `pending_decision_authorities` names unknown actor {actor} (NEXUS 18)"),
                    ));
                }
            }
        }
        if let Some((scope, c)) = world {
            let translated = migration.map(|m| m.payload(&s, scope, c)).transpose()?;
            let (applied, hash) = s.restore_component(scope, translated.as_ref().unwrap_or(&c.payload))?;
            if let Some(m) = Self::state_mismatch(scope, c, applied, &hash) {
                mismatched.push(m);
            }
            // Only legacy saves without a coordinator component need `WorldSlot::resume` to advance the fresh
            // composition's cursor; when the coordinator checkpoint was restored, `Composition::world_cursor` is
            // already exact, and clamping `WorldSlot::read_events` to the agency's cursor would starve a slower
            // multi-rate consumer (such as OMEN at interval 5) whose own cursor legitimately trails the agency's.
            if coordinator.is_none() {
                s.world.resume.set(Some(c.unread_suffix_start));
            }
            restored.push(scope.to_string());
        }

        // The session's own record, beside the slots (every section validated in Pass 1 above).
        s.world_cursor = parsed_cursor;
        s.reported_cursor = parsed_reported_cursor;
        s.held_parts = parsed_held_parts;
        // Preserve the restored coordinator's clock owner when present (SYS-R02.T3); only legacy checkpoints
        // without a saved clock owner default back to the session's initial clock slot.
        match s.composition.coordinator.clock_owner() {
            Some(owner) => {
                s.slots.clock = owner.to_string();
            }
            None => {
                s.composition.coordinator.register_clock(s.slots.clock.clone());
            }
        }
        s.stepped_tick = parsed_stepped_tick.unwrap_or_else(|| s.tick());
        for (part, schedule) in parsed_schedules {
            s.set_schedule(&part, schedule.every_n_ticks, schedule.offset)?;
        }
        for (part, types) in parsed_wake_policy {
            s.set_wake_policy(&part, &types)?;
        }
        for (part, reasons) in parsed_pending_wakes {
            for reason in reasons {
                s.owe_wake(&part, reason);
            }
        }
        for (tick, c) in parsed_due_commands {
            s.due_commands.entry(tick).or_default().push(c);
        }
        s.outstanding = parsed_outstanding;
        s.next_op = parsed_next_op;
        s.reported_outcomes = parsed_reported_outcomes;
        s.limits = parsed_limits;
        s.outcomes = outcomes::OutcomeLog::restored(parsed_telemetry, parsed_outcomes_evicted, s.limits.max_retained_outcomes);
        s.host_commands = parsed_host_commands;
        // What the executors had at the world when the session was saved (strictly validated in Pass 1 above),
        // revalidated again before the world's next advance.
        s.dispatched = parsed_dispatched;
        // The changes of representation the world had not answered, answered at the restored world's next tick.
        s.transitions = parsed_transitions;
        s.transitions_done = parsed_transitions_done;
        s.transition_answers = parsed_transition_answers;
        let _ = s.set_action_route(parsed_route);
        #[allow(unused_mut)]
        let mut claims_lapsed: Vec<Value> = Vec::new();
        #[cfg(feature = "animus")]
        {
            let held = parsed_host_intents;
            let claimed = parsed_claimed;
            let identity = parsed_identity;
            if let Some(a) = s.agency.as_mut() {
                // A claim is an execution lease in the agency. One the restored agency does not back (an agency that
                // restarted from the export, the host accepting it) is not restored: the actor is whoever's the
                // agency's lease says, and the load names it (`claims_lapsed`). Nor is an intent the agency no longer
                // holds one the host holds for it.
                let (backed, lapsed): (BTreeMap<String, String>, BTreeMap<String, String>) = claimed.into_iter().partition(|(actor, executor)| a.kernel.fidelity.leases.current(actor).map_or(false, |l| l.active && l.holder == *executor));
                claims_lapsed = lapsed.into_keys().map(Value::from).collect();
                a.host_intents = held.into_iter().filter_map(|h| h.get("id").and_then(Value::as_str).map(|id| (nexus::Text::from(id), h.clone()))).filter(|(id, _)| a.kernel.intents.contains_key(id.as_str())).collect();
                if let Some(pending) = parsed_pending_host_intents {
                    a.pending_host_intents = Some(pending);
                }
                if !parsed_agency_refused.is_empty() {
                    a.refused = parsed_agency_refused;
                }
                a.claimed = backed;
                // Older saves kept bindings in the session instead of the agency checkpoint.
                let world_instance = Provider::describe(&s.world).instance_id;
                for (actor, entity) in identity {
                    if let Some(record) = a.kernel.agent_mut(&actor) {
                        record.world_entity = Some(Agency::world_entity(&world_instance, &entity)?);
                    }
                }
                // Actors the restored kernel holds beyond the package's (promoted in the saved run) get a controller.
                let known = s.actors.clone();
                for actor in a.kernel.agents.keys() {
                    if !known.contains(actor) {
                        s.actors.push(actor.clone());
                        // A map restored from the composition's component already holds the controller (AUTH-005); one is
                        // registered only where none is.
                        if s.composition.ownership.owner(nexus::ownership::family::DECISIONS, Authority::Decision, Some(actor)).is_none() {
                            let controller = Provider::describe(&a.kernel).instance_id;
                            s.composition.register_decision_controller(actor, &controller)?;
                        }
                        // An actor promoted before the save: B3 knows it by its world entity too, as at the promotion.
                        let entity = a.entity_of(actor);
                        if entity != *actor {
                            s.composition.register_identity(actor, &entity)?;
                            s.identities.insert(entity, actor.clone());
                        }
                    }
                }
            }
        }
        #[cfg(feature = "animus")]
        s.restore_forwarded_intents(parsed_forwarded);
        // The decision providers: ORACLE's adapter is registered again under each saved name; the host's own are named
        // for the host to register before the first tick.
        #[allow(unused_mut)]
        let mut to_register: Vec<Value> = Vec::new();
        for (name, kind) in &saved_providers {
            #[cfg(feature = "animus")]
            if let Some(records) = recorded {
                s.register_recorded_provider(name, kind, records.get(name).map_or(&[][..], |l| l.as_slice()))?;
                continue;
            }
            #[cfg(all(feature = "animus", feature = "oracle"))]
            if kind == PROVIDER_KIND_ORACLE {
                s.register_oracle_provider(name)?;
                continue;
            }
            let _ = kind;
            to_register.push(name.as_str().into());
        }
        // The actors' decision leases are the world's, and it restored them from its own checkpoint (ED-A020; EDICT
        // format 3, Addendum 01 E12.3): the agency takes back the epochs it holds them at from the save and the load asks
        // the world for nothing (NEXUS §18: "On restore, validate the complete manifest, restore all components without
        // executing decisions, then enable dispatch"). Any deferred registration (`pending_decision_authorities`, or an
        // entity-bound actor missing from a non-empty saved `decision_epochs`) is restored into
        // `s.pending_decision_authorities` without mutating `s.world` so restored and replayed checkpoints keep the exact
        // saved world hash (for `Composition::replay_begin` and live-vs-loaded parity) and `retry_pending_promotions()`
        // performs the registration once at the start of the next `step_tick` before B2. Only a legacy save made before
        // the session kept its epochs (`decision_epochs` absent), whose world's checkpoint carried no leases, registers
        // each actor's authority on load.
        #[cfg(feature = "animus")]
        {
            if !parsed_promotion_beliefs.is_empty() {
                if let Some(a) = s.agency.as_mut() {
                    a.promotion_beliefs.extend(parsed_promotion_beliefs);
                }
            }
            let pending_auth = parsed_pending_auth;
            match &parsed_decision_epochs {
                Some(saved) => {
                    if let Some(a) = s.agency.as_mut() {
                        a.decision_epochs = saved.clone();
                    }
                    let world_uses_leases = !saved.is_empty();
                    let mut deferred: Vec<String> = Vec::new();
                    for actor in &pending_auth {
                        let missing_epoch = !s.agency.as_ref().is_some_and(|a| a.decision_epochs.contains_key(actor));
                        if missing_epoch && !deferred.contains(actor) {
                            deferred.push(actor.clone());
                        }
                    }
                    if world_uses_leases {
                        for actor in &s.actors {
                            let has_entity = s.agency.as_ref().is_some_and(|a| a.entity_of(actor) != *actor);
                            let missing_epoch = !s.agency.as_ref().is_some_and(|a| a.decision_epochs.contains_key(actor));
                            if has_entity && missing_epoch && !deferred.contains(actor) {
                                deferred.push(actor.clone());
                            }
                        }
                    }
                    s.pending_decision_authorities = deferred;
                }
                None => {
                    let controller = s.agency.as_ref().map(|a| Provider::describe(&a.kernel).instance_id);
                    if let Some(controller) = controller {
                        let everyone = s.actors.clone();
                        for actor in &everyone {
                            let _ = s.register_decision_authority(actor, &controller);
                        }
                    }
                }
            }
        }
        // A save made while the run was being recorded carries the record so far: the loaded session goes on recording.
        // Its format and RunRecord were already validated in Pass 1 before any component was restored.
        if let Some(r) = block.get("recording").filter(|r| **r != Value::Null) {
            s.recorder = Some(recording::Recorder::from_value(r, &s)?);
        }
        let _ = recorded;
        // The registrations are the load's own, and their receipts its result: no tick's report carries them.
        let decision_authorities = std::mem::take(&mut s.authority_receipts);
        let result = Value::map([
            ("tick", s.tick().into()),
            ("features", Value::List(features().into_iter().map(Value::from).collect())),
            ("slots", s.slots()),
            ("world_hash", Checkpoint::state_hash(&s.world).into()),
            ("export_hash", s.export_hash.as_str().into()),
            ("restored", Value::List(restored.into_iter().map(|c| c.into()).collect())),
            ("restarted", Value::List(restarted.into_iter().map(|c| c.into()).collect())),
            ("unsaved", block.get("unsaved").cloned().unwrap_or(Value::List(Vec::new()))),
            ("mismatched", Value::List(mismatched)),
            ("decision_providers_to_register", Value::List(to_register)),
            ("decision_authorities", Value::List(decision_authorities)),
            ("claims_lapsed", Value::List(claims_lapsed)),
        ]);
        Ok((s, result))
    }

    /// Restores one present slot from its component's payload: `(applied, the slot's state hash after the restore)`.
    /// A slot this build holds no arm for (a build without animus, given an agency's component) is not applied.
    fn restore_component(&mut self, scope: &str, payload: &Value) -> Result<(bool, String)> {
        Ok(match scope {
            "world" => {
                Checkpoint::restore_checkpoint(&mut self.world, payload)?;
                (true, Checkpoint::state_hash(&self.world))
            }
            #[cfg(feature = "animus")]
            "agency" => {
                let a = self.agency.as_mut().expect("present");
                Checkpoint::restore_checkpoint(&mut a.kernel, payload)?;
                (true, Checkpoint::state_hash(&a.kernel))
            }
            #[cfg(feature = "omen")]
            "narrative" => {
                let n = self.narrative.as_mut().expect("present");
                Checkpoint::restore_checkpoint(n, payload)?;
                (true, Checkpoint::state_hash(n))
            }
            _ => (false, String::new()),
        })
    }

    /// The entry for a slot restored to another state hash than it saved: reported, not refused. It is the engine's
    /// restore that changed it, and the host decides what to do with that.
    fn state_mismatch(scope: &str, c: &ComponentCheckpoint, applied: bool, hash: &str) -> Option<Value> {
        (applied && !c.state_hash.is_empty() && hash != c.state_hash)
            .then(|| Value::map([("slot", scope.into()), ("engine_type", c.engine_type.as_str().into()), ("saved", c.state_hash.as_str().into()), ("restored", hash.into())]))
    }
}

/// The outcome record of an agency intent the world answered, read from the kernel's record of the intent; `None` for
/// a receipt that is not one of the agency's actions (a belief or goal put).
#[cfg(feature = "animus")]
fn outcome_record(kernel: &animus::AnimusKernel, receipt: &Receipt, now: Tick, measures: Value) -> Option<Value> {
    let i = kernel.intents.get(&receipt.operation_id)?;
    let ok = receipt.status == Status::Completed;
    Some(Value::map([
        ("intent", receipt.operation_id.as_str().into()),
        ("actor", i.agent_id.as_str().into()),
        ("action", i.action_type.as_str().into()),
        ("parameters", i.parameters.clone()),
        ("executor", i.executor_id.as_str().into()),
        ("ok", ok.into()),
        // The outcome's code as the host's reports give it: the world's when it names one, else OK or FAILED.
        ("code", receipt.code.map_or_else(|| if ok { "OK" } else { "FAILED" }.into(), |c| c.as_str().into())),
        ("requested_tick", i.requested_tick.into()),
        ("completed_tick", now.into()),
        ("duration", (now - i.requested_tick).max(0).into()),
        ("measures", measures),
    ]))
}

/// The command that registers `controller` as who decides for each of `actors` with a world entity, as `core:register_decision_provider`.
#[cfg(feature = "animus")]
fn decision_registrations(a: &Agency, actors: &[String], controller: &str) -> Vec<(String, nexus::Intent)> {
    actors.iter().filter_map(|actor| decision_registration(a, actor, controller).map(|i| (actor.clone(), i))).collect()
}

#[cfg(feature = "animus")]
fn decision_registration(a: &Agency, actor: &str, controller: &str) -> Option<nexus::Intent> {
    let entity = a.kernel.agents.get(actor).and_then(|r| r.world_entity.as_ref()).map(|r| format!("{}:{}", r.namespace, r.local_id))?;
    Some(nexus::Intent {
        operation_id: format!("host:decides:{actor}"),
        issuer_id: HOST_ISSUER.into(),
        actor_ref: None,
        action_type: nexus::contract::REGISTER_DECISION_PROVIDER_ACTION.into(),
        schema_version: 1,
        effective_tick: None,
        expected_revisions: Default::default(),
        execution_epoch: None,
        parameters: Value::map([("scope", entity.as_str().into()), ("provider", controller.into())]),
    })
}

/// The world may have accepted the operation, so preserve its id and wait for a definitive answer.
fn reconciling(id: &str, error: NexusError) -> Receipt {
    Receipt {
        code: Some(error.code),
        message: error.message,
        details: error.details,
        ..Receipt::new(id, nexus::Status::Reconciling)
    }
}

/// Whether a receipt as data is final (completed, failed, rejected, cancelled or expired).
fn receipt_terminal(v: &Value) -> bool {
    v.get("status").and_then(Value::as_str).map_or(false, |s| nexus::Status::parse(s).map_or(false, |st| st.is_terminal()))
}

fn frontier_value(f: &Frontier) -> Value {
    Value::map([("revision", f.revision.0.as_str().into()), ("cursor", (f.cursor as i64).into()), ("tick", f.tick.into())])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Value {
        nexus::json::parse(s).expect("json")
    }

    #[test]
    fn performs_and_bindings_read_both_forms() {
        let symbols = v(
            r#"{"symbols":[
                {"id":"action:patrol","kind":"action","label":"Patrol","definition":{"performs":{"command":"example:patrol","params":{"target":"{target}"},"placeholders":{"{target}":"x"}}}},
                {"id":"action:trade","kind":"action","definition":{"performs":{"command":"example:trade","params":{}}}},
                {"id":"action:old","kind":"action","definition":{"performs":"example:old"}},
                {"id":"action:none","kind":"action","definition":{}},
                {"id":"example:patrol","kind":"action","definition":{"command":"core:emit"}}
            ],"bindings":{"agent:ada":"individual:ada"}}"#,
        );
        let p = performs_of(&symbols);
        assert_eq!(p.len(), 3);
        assert_eq!(p["action:patrol"].command, "example:patrol");
        assert_eq!(p["action:patrol"].params, Some(v(r#"{"target":"{target}"}"#)));
        assert_eq!(p["action:trade"].params, Some(Value::Map(Default::default())));
        assert_eq!(p["action:old"].command, "example:old");
        assert_eq!(p["action:old"].params, None);
        assert_eq!(bindings_of(&symbols), BTreeMap::from([("agent:ada".to_string(), "individual:ada".to_string())]));
        assert!(bindings_of(&v(r#"{"symbols":[]}"#)).is_empty());
    }

    #[test]
    fn fill_follows_the_legend() {
        let params = v(r#"{"target":"site:north","n":3,"on":true}"#);
        let actor = "individual:gil";
        assert_eq!(fill(&v(r#""{target}""#), &params, actor).unwrap(), v(r#""site:north""#));
        assert_eq!(fill(&v(r#""{n}""#), &params, actor).unwrap(), 3.into());
        assert_eq!(fill(&v(r#""$actor""#), &params, actor).unwrap(), v(r#""individual:gil""#));
        assert_eq!(fill(&v(r#""{actor}""#), &params, actor).unwrap(), v(r#""individual:gil""#));
        assert_eq!(fill(&v(r#""$account""#), &params, actor).unwrap(), v(r#""account:individual:gil""#));
        assert_eq!(fill(&v(r#""site {target} by {actor}""#), &params, actor).unwrap(), v(r#""site site:north by individual:gil""#));
        assert_eq!(fill(&v(r#""$location""#), &params, actor).unwrap(), v(r#""$location""#));
        assert_eq!(fill(&v(r#""plain {not a placeholder""#), &params, actor).unwrap_err().message, "unfilled parameter in plain {not a placeholder");
        assert_eq!(fill(&v(r#"{"a":"{target}","b":["$actor",{"c":"{n}"}],"d":900,"e":null}"#), &params, actor).unwrap(), v(r#"{"a":"site:north","b":["individual:gil",{"c":3}],"d":900,"e":null}"#));
        assert_eq!(fill(&Value::Map(Default::default()), &params, actor).unwrap(), Value::Map(Default::default()));
        assert_eq!(fill(&v(r#""{site}""#), &params, actor).unwrap_err().message, "the intent has no parameter site");
        assert_eq!(fill(&v(r#""site {site}""#), &params, actor).unwrap_err().message, "unfilled parameter in site {site}");
        assert_eq!(fill(&v(r#""{a}{b}""#), &params, actor).unwrap_err().message, "unfilled parameter in {a}{b}");
        assert_eq!(fill(&v(r#""n is {n}""#), &params, actor).unwrap_err().message, "unfilled parameter in n is {n}");
        assert_eq!(fill(&v(r#"{"a":"{site}"}"#), &params, actor).unwrap_err().code, ErrorCode::InvalidSchema);
    }

    /// NX-01.T2 (BA-CAR-001), the promotion half: a promoted actor is registered with the composition (its decision
    /// controller and its world entity, NEXUS 7 and 13) and with the world (ED-A020), and a registration that is
    /// refused is reported in the tick's report (`promotion_problems`), not dropped. The composition here already knows
    /// dee's world entity as another actor's, so when the brawl's witness is promoted the composition refuses her
    /// identity (`DUPLICATE_CONFLICT`), and the tick that promoted her says so. Without that, the same promotion reports
    /// nothing. Run on the alife export.
    #[cfg(all(feature = "edict", feature = "animus"))]
    #[test]
    fn a_promoted_actor_whose_identity_the_composition_refuses_is_reported_in_the_tick_that_promoted_it() {
        let dir = "tests/fixtures/alife/dist";
        assert!(std::path::Path::new(&format!("{dir}/alife.symbols.json")).exists(), "the alife export is absent: {dir}");
        let rule = v(r#"{"id":"promotion:witness","label":"Whoever sees a brawl is remembered","event_type":"example:brawl","individual":"$witnesses","archetype":"archetype:resident","agent_prefix":"agent","cap":10,"when_full":"refuse","needs":{"hunger":321},"beliefs":[]}"#);
        let brawl = v(r#"{"id":"host:brawl","type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:ben","witnesses":["individual:dee"]},"visibility":"witnessed","witnesses":["individual:dee"]}}"#);
        let run = |planted: bool| -> Vec<Value> {
            let mut s = Session::open(dir, "alife", 1, None, &[]).unwrap();
            s.set_promotion_rules(&[rule.clone()]).unwrap();
            if planted {
                s.composition.register_identity("agent:other", "individual:dee").unwrap();
            }
            s.submit(&brawl).unwrap();
            (2..=4).map(|t| s.step_tick(t, 1000).unwrap()).collect()
        };
        let promoted_in = |reports: &[Value]| reports.iter().position(|r| r.get("promoted").and_then(Value::as_list).map_or(false, |l| l.iter().any(|p| p.get("actor").and_then(Value::as_str) == Some("agent:dee")))).expect("the witness is promoted");

        let control = run(false);
        assert!(control.iter().all(|r| r.get("promotion_problems").is_none()), "a promotion the composition takes reports no problem");

        let reports = run(true);
        let at = promoted_in(&reports);
        assert_eq!(at, promoted_in(&control), "the promotion itself is the same");
        let problems = reports[at].get("promotion_problems").and_then(Value::as_list).expect("the refused identity is reported in the tick that promoted dee");
        assert_eq!(problems.len(), 1, "{problems:?}");
        let p = &problems[0];
        let field = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        assert_eq!((field("actor"), field("entity"), field("call"), field("code")), ("agent:dee".to_string(), "individual:dee".to_string(), "register_identity".to_string(), "DUPLICATE_CONFLICT".to_string()), "{p:?}");
        assert!(field("message").contains("agent:other"), "the refusal names who holds the entity: {p:?}");
        assert!(reports.iter().enumerate().all(|(k, r)| k == at || r.get("promotion_problems").is_none()), "reported once, in its own tick");
    }

    /// NX-03.T4: "Failure injection at each applicable barrier does not leave conflicting transaction decisions or
    /// duplicate committed effects."
    /// OM-04.T2: "Conflicting obligations and outcomes use the configured arbitration policy. OMEN does not bypass
    /// authoritative validation."
    /// NEXUS §9, §11, §14, I-08, I-14, GEN-04, GEN-05.
    ///
    /// Hard B2 (`Barrier::B2DecisionCollect`) abort inside `Session::step_tick` by pausing the agency kernel right
    /// before tick 6 on both (a) an accepted motivation request queued at tick 5 and (b) a mid-flight
    /// `release_execution_authority` queued after tick 5: the step aborts at B2 before B3 (`InvalidTransition`), world
    /// tick stays 5, nothing commits, pending partition revocations survive, and resuming + stepping to tick 8 matches
    /// the uninterrupted run with zero unauthorized or duplicate commits.
    #[cfg(all(feature = "edict", feature = "animus", feature = "omen", feature = "oracle"))]
    #[test]
    fn nx03_t4_om04_t2_hard_b2_abort_preserves_pending_revocations_and_commits_nothing_unauthorized_or_duplicate() {
        let dir = "tests/fixtures/reference/dist";
        let open_s = || {
            let mut s = Session::open(dir, "reference", 1, None, &["example:check".into(), "example:rework_assigned".into()]).unwrap();
            s.set_action_route("performs").unwrap();
            s.perceive_setup().unwrap();
            s.register_oracle_provider("oracle:reference").unwrap();
            s
        };
        let step_to = |s: &mut Session, until: Tick| {
            while s.tick() < until {
                let t = s.tick() + 1;
                if t == 4 {
                    for c in [
                        r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"pending","value":true}}"#,
                        r#"{"type":"core:set_attr","params":{"entity":"site:north","key":"alert","value":true}}"#,
                        r#"{"type":"core:emit","params":{"event_type":"example:alert","payload":{"place":"place:a","site":"site:north"}}}"#,
                    ] {
                        s.submit(&v(c)).unwrap();
                    }
                }
                s.step_tick(t, 1000).unwrap();
            }
        };
        let pending = |s: &Session| {
            let p = s.query("world", &Value::map([("kind", "entity".into()), ("id", "site:north".into())])).unwrap();
            p.get("items").and_then(Value::as_list).unwrap()[0].get("attrs").and_then(|a| a.get("pending")).cloned().unwrap_or(Value::Null)
        };
        let accept_all = || {
            Box::new(|req: &animus::decision::DecisionRequest| match req {
                animus::decision::DecisionRequest::Narrative { .. } => animus::decision::DecisionAnswer::Choose(0),
                other => other.default_answer(),
            })
        };

        // (a) Accepted motivation request queued at tick 5, hard B2 abort at tick 6, resume and recover.
        let mut base = open_s();
        base.release_execution_authority("example:work", Some("individual:w1")).unwrap();
        base.set_decision_point(accept_all()).unwrap();
        step_to(&mut base, 8);
        assert_eq!(pending(&base), Value::Bool(false));

        let mut s = open_s();
        s.release_execution_authority("example:work", Some("individual:w1")).unwrap();
        s.set_decision_point(accept_all()).unwrap();
        step_to(&mut s, 5);
        let hashes_5 = s.state_hashes();
        s.agency.as_mut().unwrap().kernel.pause().unwrap();
        let err = s.step_tick(6, 1000).err().expect("paused agency aborts step at B2");
        assert_eq!(err.code, ErrorCode::InvalidTransition, "hard B2 abort: {err}");
        assert_eq!(s.tick(), 5, "hard B2 abort: world did not advance");
        assert_eq!(pending(&s), Value::Bool(true), "hard B2 abort: nothing committed");
        assert_eq!((s.state_hashes().get("world"), s.state_hashes().get("narrative")), (hashes_5.get("world"), hashes_5.get("narrative")), "world and narrative untouched");
        s.agency.as_mut().unwrap().kernel.start().unwrap();
        step_to(&mut s, 8);
        assert_eq!(pending(&s), Value::Bool(false), "after B2 resume: accepted motivation committed");
        assert_eq!(s.state_hashes(), base.state_hashes(), "after B2 resume: all three component hashes match uninterrupted run");

        // (b) Mid-flight release_execution_authority queued after tick 5, hard B2 abort at tick 6, resume and recover.
        let mut base_rel = open_s();
        step_to(&mut base_rel, 5);
        base_rel.release_execution_authority("example:work", Some("individual:w1")).unwrap();
        step_to(&mut base_rel, 8);
        assert_eq!(pending(&base_rel), Value::Bool(true));

        let mut sr = open_s();
        step_to(&mut sr, 5);
        sr.release_execution_authority("example:work", Some("individual:w1")).unwrap();
        sr.agency.as_mut().unwrap().kernel.pause().unwrap();
        let err = sr.step_tick(6, 1000).err().expect("paused agency aborts step at B2 before B3 revocation");
        assert_eq!(err.code, ErrorCode::InvalidTransition, "hard B2 abort (revocation): {err}");
        assert_eq!(sr.tick(), 5, "world did not advance before revocation");
        assert_eq!(pending(&sr), Value::Bool(true), "epoch-1 intent did not commit");
        sr.agency.as_mut().unwrap().kernel.start().unwrap();
        step_to(&mut sr, 8);
        assert_eq!(pending(&sr), Value::Bool(true), "after B2 resume: pending revocation fired and fenced epoch-1 intent");
        assert_eq!(
            (sr.state_hashes().get("agency"), sr.state_hashes().get("narrative")),
            (base_rel.state_hashes().get("agency"), base_rel.state_hashes().get("narrative")),
            "after B2 resume (revocation): agency and narrative match uninterrupted mid-flight release"
        );
    }

    /// SYS-R03.T2 (NEXUS §18, I-17):
    /// When a checkpoint is taken while `owed_commits` is non-empty (after a post-B3 `commit_decisions` failure),
    /// `Session::save()` persists `Agency::pending_host_intents` and `Agency::refused`, `Session::load()` validates
    /// them in Pass 1 and restores them intact, and the recovery tick reconciles the refused intent once with
    /// identical continuation to the uninterrupted session.
    #[cfg(all(feature = "edict", feature = "animus"))]
    #[test]
    fn sys_r03_t2_save_restore_preserves_pending_host_intents_and_refused_while_owed_commits_is_non_empty() {
        let dir = "tests/fixtures/alife/dist";
        assert!(std::path::Path::new(&format!("{dir}/alife.symbols.json")).exists(), "alife export absent: {dir}");
        let mut s = Session::open(dir, "alife", 1, None, &[]).unwrap();
        s.set_action_route("performs").unwrap();
        s.perceive_setup().unwrap();
        s.claim("agent:gil", "host:view").unwrap();
        s.step_tick(2, 1000).unwrap();

        // Plant provisional `pending_host_intents` and an unapplied B2 `performs`-refused intent representing
        // the exact agency state immediately after a B3 commit where `commit_decisions` failed and entered `owed_commits`.
        let prev_held = s.agency.as_ref().unwrap().host_intents.clone();
        let refused_intent = nexus::Intent {
            operation_id: "intent:b2_refused:1".into(),
            issuer_id: "animus:alife".into(),
            actor_ref: Some("agent:gil".into()),
            action_type: "action:patrol".into(),
            schema_version: 1,
            effective_tick: Some(3),
            expected_revisions: Default::default(),
            execution_epoch: Some(2),
            parameters: Value::Map(Default::default()),
        };
        let mut refused_receipt = Receipt::new("intent:b2_refused:1", Status::Failed);
        refused_receipt.code = Some(ErrorCode::InvalidSchema);
        refused_receipt.message = "missing required parameter target".into();
        {
            let a = s.agency.as_mut().unwrap();
            a.pending_host_intents = Some(prev_held.clone());
            a.refused.push(Refused {
                intent: refused_intent.clone(),
                performs: "example:patrol".into(),
                receipt: refused_receipt.clone(),
                applied: false,
            });
        }

        let save = s.save().unwrap();
        assert!(
            save.get("agency_pending_host_intents").is_some(),
            "Session::save must persist Agency::pending_host_intents when non-empty"
        );
        assert!(
            save.get("agency_refused").and_then(Value::as_list).is_some_and(|l| l.len() == 1),
            "Session::save must persist Agency::refused when non-empty"
        );

        // Pass-1 validation refuses malformed agency_pending_host_intents / agency_refused before restore.
        let mut bad_pending = save.as_map().unwrap().clone();
        bad_pending.insert("agency_pending_host_intents".into(), Value::Str("bad".into()));
        assert_eq!(Session::load(dir, "alife", &Value::Map(bad_pending.into()), None, false).err().map(|e| e.code), Some(ErrorCode::InvalidSchema));
        let mut bad_refused = save.as_map().unwrap().clone();
        bad_refused.insert("agency_refused".into(), Value::List(vec![Value::Str("bad".into())]));
        assert_eq!(Session::load(dir, "alife", &Value::Map(bad_refused.into()), None, false).err().map(|e| e.code), Some(ErrorCode::InvalidSchema));

        // Valid load restores both `pending_host_intents` and `refused` identically.
        let (mut loaded, _) = Session::load(dir, "alife", &save, None, false).unwrap();
        let la = loaded.agency.as_ref().unwrap();
        assert_eq!(la.pending_host_intents.as_ref(), Some(&prev_held), "pending_host_intents restored identically");
        assert_eq!(la.refused.len(), 1, "agency_refused restored identically");
        assert_eq!(la.refused[0].intent.operation_id, "intent:b2_refused:1");
        assert_eq!(la.refused[0].performs, "example:patrol");
        assert!(!la.refused[0].applied);

        // Next step reconciles identically on both live and loaded sessions.
        let r_live = s.step_tick(3, 1000).unwrap();
        let r_loaded = loaded.step_tick(3, 1000).unwrap();
        assert_eq!(r_live.get("world_frontier"), r_loaded.get("world_frontier"));
        assert_eq!(loaded.state_hashes(), s.state_hashes(), "next-step hashes match after restoring pending_host_intents and refused");
    }
}
