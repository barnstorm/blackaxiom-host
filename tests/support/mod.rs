//! A host's own world for the tests: a second environment representation that is not EDICT and has no space in it.
//! A board of posted notes: whatever an actor, the narrative or the host submits is queued and posted at the board's
//! next advance as one event of the submitted type, a fact `<type>.count` counting the notes of that type. It fills
//! the world slot through the contract alone (`nexus::Provider`, `Advance`, `Checkpoint`: `blackaxiom_host::HostWorld`),
//! as a game's own world code would.
//!
//! The test keeps a handle (`Board`) on the state the session owns a box over, to read what the board was asked and
//! to make it fail: an advance that fails (a component failure), or one that runs past the authorized tick.

#![allow(dead_code)]

use blackaxiom_host::HostWorld;
use nexus::provider::{event_readable, EventFilter, EventPage, ProjectionPage};
use nexus::{cap, journal, json, Advance, Checkpoint, Cursor, ErrorCode, Event, Frontier, Intent, NexusError, Observer, Provider, Receipt, Result, Revision, ServiceDescriptor, Status, Tick, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub const BOARD: &str = "host:board";

#[derive(Default)]
pub struct BoardState {
    pub tick: Tick,
    pub facts: BTreeMap<nexus::Text, Value>,
    pub journal: Vec<Event>,
    pub queued: Vec<Intent>,
    pub receipts: BTreeMap<String, Receipt>,
    /// Every intent the board was handed, in order (a log for the test; not part of the board's state).
    pub submitted: Vec<Intent>,
    /// The next advances to fail: each failing advance takes one.
    pub fail_advances: u32,
    /// Reads of the journal to fail (the world is down when a component is to be shown its events): after
    /// `skip_reads` more reads have been answered, the next `fail_reads` fail.
    pub skip_reads: u32,
    pub fail_reads: u32,
    /// The same, armed by the next advance that succeeds: `(skip, count)` counted from the world's commit, so the
    /// first read after it is the composition's at B4 and the second the narrative's at B5.
    pub fail_reads_after_advance: Option<(u32, u32)>,
    /// The next queries to fail (the world is down while a component reads it to decide or to evaluate).
    pub fail_queries: u32,
    /// Every query the board answered or failed: `(kind, the board's tick at the query)`.
    pub queries: Vec<(String, Tick)>,
    /// The next advance runs this many ticks past its target (a world that advances the clock on its own).
    pub overshoot: Tick,
    /// How many times the board was asked to restore.
    pub restores: u32,
    /// Every `(after cursor, through)` the board's journal was read from, with the frontier tick at the read.
    pub reads: Vec<(Cursor, Tick)>,
}

/// The test's handle on the board.
#[derive(Clone, Default)]
pub struct Board(pub Rc<RefCell<BoardState>>);

/// The board as the session's world slot.
pub struct BoardWorld(Rc<RefCell<BoardState>>);

impl Board {
    pub fn new() -> Board {
        Board::default()
    }
    pub fn world(&self) -> Box<dyn HostWorld> {
        Box::new(BoardWorld(self.0.clone()))
    }
    pub fn fail_next_advance(&self) {
        self.0.borrow_mut().fail_advances += 1;
    }
    /// After `skip` more reads of the journal, the next `count` fail.
    pub fn fail_reads(&self, skip: u32, count: u32) {
        let mut s = self.0.borrow_mut();
        s.skip_reads = skip;
        s.fail_reads = count;
    }
    /// After the next advance that succeeds and `skip` more reads of the journal, the next `count` fail.
    pub fn fail_reads_after_advance(&self, skip: u32, count: u32) {
        self.0.borrow_mut().fail_reads_after_advance = Some((skip, count));
    }
    pub fn fail_next_query(&self) {
        self.0.borrow_mut().fail_queries += 1;
    }
    pub fn overshoot_next_advance(&self, by: Tick) {
        self.0.borrow_mut().overshoot = by;
    }
    /// The notes of one type on the board, oldest first.
    pub fn notes(&self, event_type: &str) -> Vec<Event> {
        self.0.borrow().journal.iter().filter(|e| e.event_type == event_type).cloned().collect()
    }
    /// The intents the board was handed whose issuer starts with `issuer`.
    pub fn handed_by(&self, issuer: &str) -> Vec<Intent> {
        self.0.borrow().submitted.iter().filter(|i| i.issuer_id.starts_with(issuer)).cloned().collect()
    }
}

impl BoardState {
    fn frontier(&self) -> Frontier {
        Frontier { revision: Revision(format!("board:r{}", self.journal.len())), cursor: self.journal.len() as u64, tick: self.tick }
    }
    fn state(&self) -> Value {
        Value::map([
            ("tick", self.tick.into()),
            ("facts", Value::Map(self.facts.clone().into())),
            ("journal", Value::List(self.journal.iter().map(Event::to_value).collect())),
            ("queued", Value::List(self.queued.iter().map(Intent::to_value).collect())),
            ("receipts", Value::Map(self.receipts.iter().map(|(k, r)| (k.into(), r.to_value())).collect())),
        ])
    }
}

impl Provider for BoardWorld {
    fn describe(&self) -> ServiceDescriptor {
        let mut d = ServiceDescriptor::new(BOARD, "host_world", "0.1.0");
        d.capabilities = BTreeSet::from([cap::STATE_QUERY.into(), cap::HISTORY_READ.into(), cap::ACTION_SUBMIT.into(), cap::ACTION_STATUS.into(), cap::ACTION_CANCEL.into(), cap::CHECKPOINT_EXPORT.into(), cap::CHECKPOINT_RESTORE.into()]);
        d
    }
    fn get_frontier(&self, _scope: &str) -> Result<Frontier> {
        Ok(self.0.borrow().frontier())
    }
    /// The board answers one query of its own, `{kind: "board"}`: its facts; and one of the shared kinds
    /// (`nexus::SharedQuery::EntityAvailable`): anyone may be named on a board, so every entity is available. It keeps
    /// no entity types, and says so: the shared `entities_of_type` is `UNSUPPORTED` (NEXUS's code for an operation a
    /// provider does not offer; NEXUS 20, OMEN 20), so a narrative role's type refuses no one named on it. Every other
    /// kind has no items.
    fn query_at(&self, _frontier: Option<&Frontier>, query: &Value, _observer: &Observer) -> Result<ProjectionPage> {
        let mut s = self.0.borrow_mut();
        let tick = s.tick;
        s.queries.push((query.get("kind").and_then(Value::as_str).unwrap_or("").to_string(), tick));
        if s.fail_queries > 0 {
            s.fail_queries -= 1;
            return Err(NexusError::new(ErrorCode::ProviderUnavailable, "the board is down"));
        }
        if let Ok(Some(nexus::SharedQuery::EntitiesOfType { .. })) = nexus::SharedQuery::try_from_value(query) {
            return Err(NexusError::new(ErrorCode::Unsupported, "the board keeps no entity types"));
        }
        let items = match query.get("kind").and_then(Value::as_str) {
            Some("board") => vec![Value::Map(s.facts.clone().into())],
            Some("entity_available") => vec![Value::map([("available", true.into())])],
            _ => Vec::new(),
        };
        Ok(ProjectionPage { frontier: s.frontier(), items })
    }
    fn read_events(&self, scope: &str, after: Cursor, through: Option<Cursor>, filter: &EventFilter, observer: &Observer, limit: usize) -> Result<EventPage> {
        if scope != journal::WORLD {
            return Err(NexusError::new(ErrorCode::UnknownReference, format!("the board keeps the world journal, not {scope}")));
        }
        let mut s = self.0.borrow_mut();
        let tick = s.tick;
        s.reads.push((after, tick));
        if s.skip_reads > 0 {
            s.skip_reads -= 1;
        } else if s.fail_reads > 0 {
            s.fail_reads -= 1;
            return Err(NexusError::new(ErrorCode::ProviderUnavailable, "the board is down"));
        }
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
        Ok(EventPage { events: events.into_iter().map(Into::into).collect(), next_cursor: next, frontier: s.frontier() })
    }
    /// Anything is queued for the next advance, except a note of the type `board:forbidden` and the registration of
    /// a decision authority (the board has no decision module of its own to stand down), which the board refuses at
    /// once, and an operation id it has seen, which is answered from its receipt (NEXUS §9).
    fn submit(&mut self, intent: &Intent) -> Result<Receipt> {
        let mut s = self.0.borrow_mut();
        s.submitted.push(intent.clone());
        if let Some(r) = s.receipts.get(&intent.operation_id) {
            return Ok(r.clone());
        }
        let receipt = if intent.action_type == "board:forbidden" || intent.action_type == "core:register_decision_provider" {
            Receipt::rejected(&intent.operation_id, &NexusError::new(ErrorCode::NotAuthorised, "the board does not post that"))
        } else {
            s.queued.push(intent.clone());
            Receipt::new(&intent.operation_id, Status::Queued)
        };
        s.receipts.insert(intent.operation_id.clone(), receipt.clone());
        Ok(receipt)
    }
    fn status(&self, operation_id: &str) -> Result<Receipt> {
        self.0.borrow().receipts.get(operation_id).cloned().ok_or_else(|| NexusError::new(ErrorCode::UnknownReference, format!("the board holds no operation {operation_id}")))
    }
    fn cancel(&mut self, operation_id: &str, reason: &str) -> Result<Receipt> {
        let mut s = self.0.borrow_mut();
        let Some(at) = s.queued.iter().position(|i| i.operation_id == operation_id) else {
            return Err(NexusError::new(ErrorCode::UnknownReference, format!("{operation_id} is not queued at the board")));
        };
        s.queued.remove(at);
        let mut r = Receipt::new(operation_id, Status::Cancelled);
        r.message = reason.to_string();
        s.receipts.insert(operation_id.to_string(), r.clone());
        Ok(r)
    }
}

impl HostWorld for BoardWorld {}

impl Advance for BoardWorld {
    /// Posts every queued note that is due, in the order it was handed in, at the target tick. A failing advance
    /// changes nothing.
    fn advance_to(&mut self, target: Tick, _budget: usize) -> Result<Frontier> {
        let mut s = self.0.borrow_mut();
        if s.fail_advances > 0 {
            s.fail_advances -= 1;
            return Err(NexusError::new(ErrorCode::ProviderUnavailable, "the board is down"));
        }
        let target = target + std::mem::take(&mut s.overshoot);
        let (due, later): (Vec<Intent>, Vec<Intent>) = std::mem::take(&mut s.queued).into_iter().partition(|i| i.effective_tick.map_or(true, |t| t <= target));
        s.queued = later;
        for i in due {
            let sequence = s.journal.len() as u64 + 1;
            let event = Event {
                event_id: format!("{BOARD}:event:{sequence}"),
                source: BOARD.into(),
                sequence,
                tick: target,
                event_type: i.action_type.clone(),
                actor_id: i.actor_ref.clone(),
                subject_ids: i.actor_ref.clone().into_iter().collect(),
                payload: i.parameters.clone(),
                cause_event_ids: Vec::new(),
                correlation_id: Some(i.operation_id.clone()),
                visibility: nexus::provider::PUBLIC_POLICY.into(),
                schema_version: 1,
            };
            let key = format!("{}.count", i.action_type);
            let count = s.facts.get(key.as_str()).and_then(Value::as_int).unwrap_or(0) + 1;
            s.facts.insert(key.into(), count.into());
            let mut r = Receipt::new(&i.operation_id, Status::Completed);
            r.event_refs = vec![event.event_id.clone()];
            s.receipts.insert(i.operation_id.clone(), r);
            s.journal.push(event);
        }
        s.tick = target;
        if let Some((skip, count)) = s.fail_reads_after_advance.take() {
            s.skip_reads = skip;
            s.fail_reads = count;
        }
        Ok(s.frontier())
    }
}

impl Checkpoint for BoardWorld {
    fn state_hash(&self) -> String {
        json::hash(&self.0.borrow().state())
    }
    fn export_checkpoint(&self) -> Result<Value> {
        Ok(self.0.borrow().state())
    }
    fn restore_checkpoint(&mut self, checkpoint: &Value) -> Result<()> {
        let list = |k: &str| checkpoint.get(k).and_then(Value::as_list).map(|l| l.to_vec()).ok_or_else(|| NexusError::new(ErrorCode::InvalidSchema, format!("a board checkpoint holds {k}")));
        let journal = list("journal")?.iter().map(Event::from_value).collect::<Result<Vec<_>>>()?;
        let queued = list("queued")?.iter().map(Intent::from_value).collect::<Result<Vec<_>>>()?;
        let receipts = checkpoint.get("receipts").and_then(Value::as_map).map(|m| m.iter().map(|(k, r)| Ok((k.to_string(), Receipt::from_value(r)?))).collect::<Result<BTreeMap<_, _>>>()).transpose()?.unwrap_or_default();
        let mut s = self.0.borrow_mut();
        s.restores += 1;
        s.tick = checkpoint.get("tick").and_then(Value::as_int).unwrap_or(0);
        s.facts = checkpoint.get("facts").and_then(Value::as_map).cloned().unwrap_or_default();
        s.journal = journal;
        s.queued = queued;
        s.receipts = receipts;
        Ok(())
    }
}
