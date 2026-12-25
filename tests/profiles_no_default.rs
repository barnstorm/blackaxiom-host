//! NX-R01.T2 (NEXUS §3; I-01, I-02, I-04, I-19; Rule 1):
//! Non-EDICT host runtime tests that compile and execute under `--no-default-features` (zero simulation engines
//! linked: external `HostWorld` only, agency and narrative slots absent) as well as under `--all-features`,
//! proving `SingleLibrary`, `ExternalWorld`, `Observation` (`ClockMode::Observed`), and `Analysis`
//! (`ProfileKind::Analysis`) deployment profiles plus `Remote` refusal (`Unsupported`) and capability checks.

mod support;

use blackaxiom_host::{HostWorld, Session};
use nexus::provider::{event_readable, ClockMode, EventFilter, EventPage, Profile, ProfileKind, ProjectionPage};
use nexus::{cap, journal, json, Advance, Checkpoint, Cursor, ErrorCode, Event, Frontier, Intent, NexusError, Observer, Provider, Receipt, Result, Revision, ServiceDescriptor, Status, Tick, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use support::Board;

const EXPORT: &str = "tests/fixtures/reference/dist";
const WORLD_ID: &str = "reference";

#[derive(Default)]
struct ObservedState {
    tick: Tick,
    journal: Vec<Event>,
    advances: u32,
    submitted: Vec<Intent>,
}

#[derive(Clone, Default)]
struct ObservedHandle(Rc<RefCell<ObservedState>>);

struct ObservedWorld {
    state: Rc<RefCell<ObservedState>>,
    clock_mode: ClockMode,
    include_cancel: bool,
}

impl ObservedHandle {
    fn world(&self, clock_mode: ClockMode, include_cancel: bool) -> Box<dyn HostWorld> {
        Box::new(ObservedWorld {
            state: self.0.clone(),
            clock_mode,
            include_cancel,
        })
    }

    /// Simulates an external world committing an event independently of the session (e.g. under Observation mode).
    fn external_commit(&self, tick: Tick, event_type: &str, payload: Value) {
        let mut s = self.0.borrow_mut();
        s.tick = tick;
        let seq = s.journal.len() as u64 + 1;
        s.journal.push(Event {
            event_id: format!("host:observed:event:{seq}"),
            source: "host:observed".into(),
            sequence: seq,
            tick,
            event_type: event_type.into(),
            actor_id: None,
            subject_ids: Vec::new(),
            payload,
            cause_event_ids: Vec::new(),
            correlation_id: Some(format!("ext:{seq}")),
            visibility: nexus::provider::PUBLIC_POLICY.into(),
            schema_version: 1,
        });
    }
}

impl Provider for ObservedWorld {
    fn describe(&self) -> ServiceDescriptor {
        let mut d = ServiceDescriptor::new("host:observed", "host_world", "0.1.0");
        d.clock_mode = self.clock_mode;
        d.capabilities = BTreeSet::from([
            cap::STATE_QUERY.into(),
            cap::HISTORY_READ.into(),
            cap::ACTION_SUBMIT.into(),
            cap::ACTION_STATUS.into(),
            cap::CHECKPOINT_EXPORT.into(),
            cap::CHECKPOINT_RESTORE.into(),
        ]);
        if self.include_cancel {
            d.capabilities.insert(cap::ACTION_CANCEL.into());
        }
        d
    }

    fn get_frontier(&self, _scope: &str) -> Result<Frontier> {
        let s = self.state.borrow();
        Ok(Frontier {
            revision: Revision(format!("obs:r{}", s.journal.len())),
            cursor: s.journal.len() as u64,
            tick: s.tick,
        })
    }

    fn query_at(&self, _frontier: Option<&Frontier>, _query: &Value, _observer: &Observer) -> Result<ProjectionPage> {
        let s = self.state.borrow();
        Ok(ProjectionPage {
            frontier: Frontier {
                revision: Revision(format!("obs:r{}", s.journal.len())),
                cursor: s.journal.len() as u64,
                tick: s.tick,
            },
            items: vec![Value::map([("tick", s.tick.into()), ("events", (s.journal.len() as i64).into())])],
        })
    }

    fn read_events(&self, scope: &str, after: Cursor, through: Option<Cursor>, filter: &EventFilter, observer: &Observer, limit: usize) -> Result<EventPage> {
        if scope != journal::WORLD {
            return Err(NexusError::new(ErrorCode::UnknownReference, format!("unknown journal {scope}")));
        }
        let s = self.state.borrow();
        let upto = through.unwrap_or(u64::MAX);
        let mut events = Vec::new();
        let mut next = after;
        for e in s.journal.iter().filter(|e| e.sequence > after && e.sequence <= upto) {
            if events.len() >= limit {
                break;
            }
            next = e.sequence;
            if event_readable(e, observer) && filter.matches(e) {
                events.push(e.clone());
            }
        }
        Ok(EventPage {
            events: events.into_iter().map(Into::into).collect(),
            next_cursor: next,
            frontier: Frontier {
                revision: Revision(format!("obs:r{}", s.journal.len())),
                cursor: s.journal.len() as u64,
                tick: s.tick,
            },
        })
    }

    fn submit(&mut self, intent: &Intent) -> Result<Receipt> {
        self.state.borrow_mut().submitted.push(intent.clone());
        Ok(Receipt::new(&intent.operation_id, Status::Queued))
    }

    fn status(&self, operation_id: &str) -> Result<Receipt> {
        Err(NexusError::new(ErrorCode::UnknownReference, format!("no op {operation_id}")))
    }
}

impl Advance for ObservedWorld {
    fn advance_to(&mut self, target: Tick, _budget: usize) -> Result<Frontier> {
        let mut s = self.state.borrow_mut();
        s.advances += 1;
        s.tick = target;
        Ok(Frontier {
            revision: Revision(format!("obs:r{}", s.journal.len())),
            cursor: s.journal.len() as u64,
            tick: s.tick,
        })
    }
}

impl Checkpoint for ObservedWorld {
    fn state_hash(&self) -> String {
        let s = self.state.borrow();
        json::hash(&Value::map([("tick", s.tick.into()), ("len", (s.journal.len() as i64).into())]))
    }

    fn export_checkpoint(&self) -> Result<Value> {
        let s = self.state.borrow();
        Ok(Value::map([
            ("tick", s.tick.into()),
            ("journal", Value::List(s.journal.iter().map(Event::to_value).collect())),
        ]))
    }

    fn restore_checkpoint(&mut self, cp: &Value) -> Result<()> {
        let mut s = self.state.borrow_mut();
        s.tick = cp.get("tick").and_then(Value::as_int).unwrap_or(0);
        s.journal = cp
            .get("journal")
            .and_then(Value::as_list)
            .unwrap_or(&[])
            .iter()
            .map(Event::from_value)
            .collect::<Result<Vec<_>>>()?;
        Ok(())
    }
}

impl HostWorld for ObservedWorld {}

#[test]
fn nx_r01_t2_single_library_and_external_world_profiles_run_with_optional_slots_absent_and_replaced() {
    // 1. Remote profile is explicitly refused Unsupported (NX-R01.T5, D3 (a)).
    let board = Board::new();
    let err = Session::open_with_profile(EXPORT, WORLD_ID, 1, Some(board.world()), &[], Profile::of(ProfileKind::Remote))
        .err()
        .expect("Remote profile must be refused Unsupported");
    assert_eq!(err.code, ErrorCode::Unsupported, "Remote refusal: {err}");

    // 2. Profile declaring a missing required capability fails closed at open (NEXUS §3).
    let obs = ObservedHandle::default();
    let mut req_cancel = Profile::of(ProfileKind::SingleLibrary);
    req_cancel.required.insert("host_world".into(), BTreeSet::from([cap::ACTION_CANCEL.into()]));
    let err = Session::open_with_profile(EXPORT, WORLD_ID, 1, Some(obs.world(ClockMode::HostDriven, false)), &[], req_cancel)
        .err()
        .expect("missing required capability must fail activation");
    assert_eq!(err.code, ErrorCode::MissingCapability, "missing capability refusal: {err}");

    // 3. SingleLibrary and ExternalWorld profiles run cleanly over non-EDICT HostWorld even under --no-default-features.
    for kind in [ProfileKind::SingleLibrary, ProfileKind::ExternalWorld] {
        let board = Board::new();
        let mut s = Session::open_with_profile(EXPORT, WORLD_ID, 1, Some(board.world()), &[], Profile::of(kind)).unwrap();
        assert_eq!(s.profile().kind, kind);

        #[cfg(not(feature = "animus"))]
        assert_eq!(s.slots().get("agency"), Some(&Value::Null), "agency slot absent without animus feature");
        #[cfg(not(feature = "omen"))]
        assert_eq!(s.slots().get("narrative"), Some(&Value::Null), "narrative slot absent without omen feature");

        let cmd = json::parse(r#"{"id":"host:note:1","type":"core:emit","params":{"event_type":"example:note","payload":{"k":1}}}"#).unwrap();
        assert_eq!(s.submit(&cmd).unwrap().get("status").and_then(Value::as_str), Some("queued"));
        let r1 = s.step_tick(1, 1000).unwrap();
        assert_eq!(r1.get("tick").and_then(Value::as_int), Some(1));
        assert_eq!(board.notes("core:emit").len(), 1);

        // Save/load preserves profile and state hashes across restore.
        let save = s.save().unwrap();
        let b2 = Board::new();
        let (mut loaded, _) = Session::load(EXPORT, WORLD_ID, &save, Some(b2.world()), false).unwrap();
        assert_eq!(loaded.profile().kind, kind);
        assert_eq!(loaded.state_hashes(), s.state_hashes());
        loaded.step_tick(2, 1000).unwrap();
        assert_eq!(loaded.tick(), 2);
    }
}

#[test]
fn nx_r01_t2_observation_profile_never_mutates_or_advances_observed_host_world() {
    let obs = ObservedHandle::default();
    let mut s = Session::open_with_profile(
        EXPORT,
        WORLD_ID,
        1,
        Some(obs.world(ClockMode::Observed, true)),
        &[],
        Profile::of(ProfileKind::Observation),
    )
    .unwrap();
    assert_eq!(s.profile().kind, ProfileKind::Observation);

    // Observation profile refuses world-changing host commands without touching the world.
    let cmd = json::parse(r#"{"id":"host:obs:bad","type":"core:emit","params":{"event_type":"example:note"}}"#).unwrap();
    assert_eq!(s.submit(&cmd).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(s.submit_at(2, &cmd).unwrap_err().code, ErrorCode::NotAuthorised);
    assert!(obs.0.borrow().submitted.is_empty(), "Observation profile must never submit to world");

    // External world commits tick 1 independently; stepping the Observation session observes it without advancing world!
    obs.external_commit(1, "example:observed_signal", Value::map([("v", 7.into())]));
    let r1 = s.step_tick(1, 1000).unwrap();
    assert_eq!(r1.get("tick").and_then(Value::as_int), Some(1));
    assert_eq!(obs.0.borrow().advances, 0, "Observation profile must never call advance_to");
    assert!(obs.0.borrow().submitted.is_empty(), "Observation profile must never submit intents to world");

    // Scoped observer reads work cleanly through Session's public contract.
    let scoped = Observer::scoped("client:watcher", &[]);
    let evs = s.events_as(0, 100, &scoped).unwrap();
    assert_eq!(evs.get("events").and_then(Value::as_list).unwrap().len(), 1);
    let q = s.query_as("world", &Value::Null, &scoped).unwrap();
    assert_eq!(q.get("items").and_then(Value::as_list).unwrap()[0].get("events").and_then(Value::as_int), Some(1));

    // Save/load preserves Observation profile and continues observing without mutating.
    let save = s.save().unwrap();
    let obs2 = ObservedHandle::default();
    let (mut loaded, _) = Session::load(EXPORT, WORLD_ID, &save, Some(obs2.world(ClockMode::Observed, true)), false).unwrap();
    assert_eq!(loaded.profile().kind, ProfileKind::Observation);
    assert_eq!(loaded.submit(&cmd).unwrap_err().code, ErrorCode::NotAuthorised);
    obs2.external_commit(2, "example:observed_signal", Value::map([("v", 8.into())]));
    loaded.step_tick(2, 1000).unwrap();
    assert_eq!(obs2.0.borrow().advances, 0);
    assert!(obs2.0.borrow().submitted.is_empty());
}

#[test]
fn nx_r01_t2_analysis_profile_blocks_live_dispatch_and_isolates_world_writes() {
    let obs = ObservedHandle::default();
    let mut s = Session::open_with_profile(
        EXPORT,
        WORLD_ID,
        1,
        Some(obs.world(ClockMode::HostDriven, true)),
        &[],
        Profile::of(ProfileKind::Analysis),
    )
    .unwrap();
    assert_eq!(s.profile().kind, ProfileKind::Analysis);

    // Analysis profile forbids live dispatch (I-19): submit, submit_at, and live world advance are all blocked.
    let cmd = json::parse(r#"{"id":"host:ana:bad","type":"core:emit","params":{"event_type":"example:note"}}"#).unwrap();
    assert_eq!(s.submit(&cmd).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(s.submit_at(2, &cmd).unwrap_err().code, ErrorCode::NotAuthorised);

    obs.external_commit(1, "example:snapshot_event", Value::Map(BTreeMap::new().into()));
    let r1 = s.step_tick(1, 1000).unwrap();
    assert_eq!(r1.get("tick").and_then(Value::as_int), Some(1));
    assert_eq!(obs.0.borrow().advances, 0, "Analysis profile must never advance live world");
    assert!(obs.0.borrow().submitted.is_empty(), "Analysis profile must never route intents/requests to live world");

    // Save/load preserves Analysis profile.
    let save = s.save().unwrap();
    let obs2 = ObservedHandle::default();
    let (mut loaded, _) = Session::load(EXPORT, WORLD_ID, &save, Some(obs2.world(ClockMode::HostDriven, true)), false).unwrap();
    assert_eq!(loaded.profile().kind, ProfileKind::Analysis);
    assert_eq!(loaded.submit(&cmd).unwrap_err().code, ErrorCode::NotAuthorised);
}
