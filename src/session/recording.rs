//! Recording, replay and first divergence for a session (NEXUS §19; I-18; BA-CAR-001 NX-03, and the library call
//! behind SC-04.T2), on NEXUS's own record and replay.
//!
//! NEXUS §19: "Record accepted inputs, provider observations, external outcomes, content versions, random state, work
//! budgets, and scheduling order. Use canonical per-engine hashes and a composite manifest hash. Replay with live
//! dispatch disabled. Report the first divergent component, frontier, event, and input."
//!
//! The record of the run is NEXUS's [`RunRecord`], the one record there is (rules 2 and 3: cross-engine work belongs
//! to NEXUS). `start_recording` begins it with `Composition::begin_run_with`, which keeps the coordinator's checkpoint,
//! the world's frontier and hash, the agency's hash, the content version of each component and the random state (the
//! session's seed). Every call the host makes on the session goes into it with `Composition::input_recorded`, under
//! the call's name, with its arguments, its result and the world's and the agency's hashes after it. The session's
//! `submit` is recorded as `submit_command`, because NEXUS's record keeps `submit` for the composition's own input.
//! Every step goes into it with `Composition::step_tick_recorded`: the caller, the target, the work budget, the
//! observer, the scheduling as it stood (the intervals, the wakes owed, the suspended scopes, the limits, the authority
//! map, the identities), how the step ended, the tick record (the intents and their receipts, the world events
//! delivered, the routed requests) and the canonical hashes of the world, the agency and the coordinator with their
//! composite.
//!
//! The session keeps on top only what is the host's own and NEXUS's record does not hold. A recording is data
//! (`nexus::Value`), in the format [`RECORDING_FORMAT`], version 2:
//!
//! - `graphs`, `export_hash` and `features`: what the session was opened with;
//! - `start`: the frontier the record began at, as a save of the session at that moment (`save`), the tick, what the
//!   host had set up that a save does not carry (`setup`: the promotion declarations and whom they promoted, whether a
//!   promotion callback or a chooser was set) and the narrative's canonical hash (`narrative_hash`: the narrative is
//!   not a part whose state NEXUS hashes);
//! - `run`: NEXUS's [`RunRecord`];
//! - `host`: for every step of the run, by its `entry` in the run's entries, the host's own observations and answers:
//!   the narrative's hash after it, the content of the events each journal gained (`journals`: NEXUS keeps the world's
//!   event ids, the host each event's content hash, and the agency's and the narrative's events), the answers the
//!   host's own code gave inside it (`answers`: the chooser's to each decision request, the promotion callback's, and
//!   the decision providers', ANIMUS's own `DecisionRecord`s), the world's answers to the host's commands
//!   (`host_receipts`), and what each part was shown and woken by (`ran`, without whether it ran, which NEXUS keeps).
//!
//! A replay loads a fresh session from the export and the starting save and replays the run on that session's own
//! composition with `Composition::replay_begin` and NEXUS's `Replay`, entry by entry: each host input is given again
//! by calling the session as the host did, and NEXUS compares what came of it (`Replay::host_input`); each step is
//! stepped by the session with NEXUS's `Replay::step` in the composition's place, which compares the scheduling the
//! host's own inputs set with the record's before it steps, and the step with the record's after; then the session
//! compares its own observations. Every answer the host's own code gave is given from the record (the chooser's, the
//! promotion callback's, and every decision provider's through `animus::decision::RecordedProvider`), so no host code
//! and no decision library is called. The first divergence is NEXUS's [`Divergence`], component names and all.

use super::*;
use nexus::json;
use nexus::record::{result_value, Divergence, DivergenceReport, RunEntry, RunRecord, StepOutcome, TickRecord};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// The format of a session recording.
pub const RECORDING_FORMAT: &str = "blackaxiom.session_recording";
const VERSION: i64 = 2;

/// The journals the host observes the content of.
const JOURNALS: [&str; 3] = ["world", "agency", "narrative"];

/// The name NEXUS's record gives a host call: the call's own, except the session's `submit`, which NEXUS's record
/// keeps for the composition's own input (`nexus::record::input::SUBMIT`).
fn recorded_name(call: &str) -> &str {
    if nexus::record::input::is_composition_input(call) {
        "submit_command"
    } else {
        call
    }
}

/// The session's own name for a call the record names (`recorded_name` read back): what the host called, as
/// `compare_recordings` and a replay's `cause` report it.
fn session_call(recorded: &str) -> &str {
    if recorded == "submit_command" {
        "submit"
    } else {
        recorded
    }
}

/// How far the host's own observations have been taken: the agency's and the narrative's journals, the chooser's log,
/// the promotion log and the kernel's decision records.
#[derive(Clone, Copy, Default)]
#[cfg_attr(not(feature = "animus"), allow(dead_code))]
pub(super) struct Seen {
    agency: u64,
    narrative: u64,
    chooser: usize,
    promotion: usize,
    provider: usize,
}

/// The record of a run in the making.
pub(super) struct Recorder {
    /// `{tick, save, setup, narrative_hash}`: where the record began.
    start: Value,
    pub(super) run: RunRecord,
    /// The host's own observations of each step, by the step's entry in `run`.
    host: Vec<Value>,
    seen: Seen,
}

fn invalid(message: impl Into<String>) -> NexusError {
    NexusError::new(ErrorCode::InvalidSchema, message)
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.get(key).ok_or_else(|| invalid(format!("a session recording holds {key}")))
}

fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_list).unwrap_or(&[])
}

/// An event as the host keeps it: who, what, when and from what, and the hash of its content. The world's events are
/// hashed whole. The agency's and the narrative's are hashed without their id, sequence and cause ids: an engine whose
/// journal is not in its checkpoint numbers its events afresh after a load, and the same event is the same.
fn event_summary(e: &Value, whole: bool) -> Value {
    let content = match e {
        Value::Map(m) if !whole => Value::Map(m.iter().filter(|(k, _)| !matches!(k.as_str(), "event_id" | "sequence" | "cause_event_ids")).map(|(k, v)| (k.clone(), v.clone())).collect()),
        other => other.clone(),
    };
    let pick = |k: &str| e.get(k).cloned().unwrap_or(Value::Null);
    Value::map([
        ("event_id", pick("event_id")),
        ("sequence", pick("sequence")),
        ("tick", pick("tick")),
        ("type", pick("type")),
        ("actor_id", pick("actor_id")),
        ("correlation_id", pick("correlation_id")),
        ("cause_event_ids", pick("cause_event_ids")),
        ("hash", json::hash(&content).into()),
    ])
}

fn check_format(v: &Value) -> Result<()> {
    if v.get("format").and_then(Value::as_str) != Some(RECORDING_FORMAT) {
        return Err(invalid(format!("not a {RECORDING_FORMAT}")));
    }
    if v.get("version").and_then(Value::as_int) != Some(VERSION) {
        return Err(NexusError::new(ErrorCode::IncompatibleVersion, format!("a {RECORDING_FORMAT} of version {VERSION} is read here")));
    }
    Ok(())
}

impl Recorder {
    /// The recording as data. `session` supplies what the session itself knows of the run.
    pub(super) fn to_value(&self, session: &Session) -> Value {
        Value::map([
            ("format", RECORDING_FORMAT.into()),
            ("version", VERSION.into()),
            ("graphs", Value::List(session.graphs.iter().map(|g| g.as_str().into()).collect())),
            ("export_hash", session.export_hash.as_str().into()),
            ("features", Value::List(features().into_iter().map(Value::from).collect())),
            ("start", self.start.clone()),
            ("run", self.run.to_value()),
            ("host", Value::List(self.host.clone())),
        ])
    }

    /// Validates a recording payload's format, version, `start`, `run`, and `host` shape without mutating or
    /// touching any session components (used in `Session::load_with` Pass 1 before any component is restored).
    pub(super) fn validate(v: &Value) -> Result<()> {
        check_format(v)?;
        let _ = field(v, "start")?;
        let _ = RunRecord::from_value(field(v, "run")?)?;
        if let Some(h) = v.get("host").filter(|h| **h != Value::Null) {
            if h.as_list().is_none() {
                return Err(invalid("a session recording's `host` field must be a list"));
            }
        }
        Ok(())
    }

    /// The recorder of a session loaded from a save that carried its record. The journals of the loaded session are
    /// observed from where they stand now, and the logs of the host's answers start afresh with the session.
    pub(super) fn from_value(v: &Value, session: &Session) -> Result<Recorder> {
        Self::validate(v)?;
        let mut seen = Seen { agency: session.journal_head("agency"), narrative: session.journal_head("narrative"), ..Seen::default() };
        session.take_host_answers(&mut seen);
        Ok(Recorder {
            start: field(v, "start")?.clone(),
            run: RunRecord::from_value(field(v, "run")?)?,
            host: items(v, "host").to_vec(),
            seen,
        })
    }
}

/// The host's recorded answers, handed to a replaying session in the place of the host's own code.
#[derive(Default)]
struct Answers {
    /// The chooser's answers still to give: `(request hash, answer)`, in the order the requests were made.
    chooser: VecDeque<(String, i64)>,
    /// The promotion callback's: `(question hash, answer)`.
    promotion: VecDeque<(String, Value)>,
    /// The first request the replay made that the record does not hold at that place: `(what, expected, actual)`.
    mismatch: Option<(String, String, String)>,
    given: (usize, usize),
}

/// The chooser of a replay: each decision request is answered with the answer the record holds for it.
#[cfg(feature = "animus")]
struct ReplayPoint(Rc<RefCell<Answers>>);

#[cfg(feature = "animus")]
impl animus::decision::DecisionPoint for ReplayPoint {
    fn decide(&mut self, request: &animus::decision::DecisionRequest) -> animus::decision::DecisionAnswer {
        let asked = json::hash(&request.to_value());
        let mut a = self.0.borrow_mut();
        match a.chooser.pop_front() {
            Some((expected, answer)) if expected == asked => {
                a.given.0 += 1;
                if answer < 0 {
                    animus::decision::DecisionAnswer::Decline
                } else {
                    animus::decision::DecisionAnswer::Choose(answer as usize)
                }
            }
            other => {
                if a.mismatch.is_none() {
                    a.mismatch = Some(("decision request".into(), other.map_or("no recorded request".into(), |(h, _)| h), asked));
                }
                request.default_answer()
            }
        }
    }
}

/// What a replayed step came to: NEXUS's divergence, or the host's own observations of the step.
pub(super) struct ReplayedStep {
    pub(super) divergence: Option<Divergence>,
    pub(super) value: Option<Value>,
    /// The error the step ended with, where it failed.
    pub(super) error: Option<NexusError>,
}

impl Session {
    /// A call the host makes on the session, recorded when the session is recording (`Composition::input_recorded`):
    /// its arguments and its result, in the order of the run, with the world's and the agency's hashes after it. A
    /// call made inside another (a command the step hands the world when its tick is due) is that call's own doing and
    /// is not recorded as the host's.
    pub(super) fn rec_input(&mut self, call: &str, args: impl FnOnce() -> Value, f: impl FnOnce(&mut Self) -> Result<Value>) -> Result<Value> {
        let recording = self.recorder.is_some() && self.rec_depth == 0;
        let args = if recording { args() } else { Value::Null };
        self.rec_depth += 1;
        let r = f(self);
        self.rec_depth -= 1;
        if recording {
            // A new chooser, and new promotion answers, start a log of their own.
            match call {
                "set_decision_point" => self.recorder.as_mut().expect("recording").seen.chooser = 0,
                "set_promotion_callback" | "set_promotion_rules" | "clear_promotion_callback" => self.recorder.as_mut().expect("recording").seen.promotion = 0,
                _ => {}
            }
            let result = result_value(&r, Value::clone);
            #[cfg(feature = "animus")]
            let agency: Option<&dyn DecisionCollector> = self.agency.as_ref().map(|a| a as &dyn DecisionCollector);
            #[cfg(not(feature = "animus"))]
            let agency: Option<&dyn DecisionCollector> = None;
            if let Some(rec) = self.recorder.as_mut() {
                self.composition.input_recorded(recorded_name(call), args, result, &self.world, agency, &mut rec.run)?;
            }
        }
        r
    }

    /// The events of a component's journal after `cursor`, as data.
    fn journal_after(&self, target: &str, cursor: u64) -> Vec<Value> {
        // A single step can generate more events than the retained window.
        // Record the remaining suffix even when the old cursor has expired.
        #[cfg(feature = "animus")]
        let cursor = if target == "agency" {
            let kept = self.agency.as_ref().map_or(0, |a| a.kernel.event_log.len());
            cursor.max(self.journal_head(target).saturating_sub(kept as u64))
        } else { cursor };
        #[cfg(feature = "omen")]
        let cursor = if target == "narrative" {
            cursor.max(self.narrative_compacted_through().unwrap_or(0))
        } else { cursor };
        self.provider_events(target, cursor, 1_000_000).ok()
            .and_then(|p| p.get("events").and_then(Value::as_list).map(|l| l.to_vec()))
            .unwrap_or_default().into_iter()
            .filter(|e| e.get("sequence").and_then(Value::as_int).is_some_and(|s| s as u64 > cursor))
            .collect()
    }

    /// The sequence of the last event in a component's journal (0: none, or no such component).
    fn journal_head(&self, target: &str) -> u64 {
        let scope = if target == "agency" { nexus::journal::DECISION } else { nexus::journal::NARRATIVE };
        self.provider(target).and_then(|p| p.get_frontier(scope)).map_or(0, |f| f.cursor)
    }

    /// The narrative's canonical hash, or null where there is none.
    fn narrative_hash(&self) -> Value {
        self.state_hashes().get("narrative").cloned().unwrap_or(Value::Null)
    }

    /// The host's answers given since they were last taken: the chooser's (`{request_hash, kind, agent_id, answer}`),
    /// the promotion callback's (`{question_hash, event_id, answer}`) and the decision providers' (ANIMUS's records).
    fn take_host_answers(&self, seen: &mut Seen) -> Value {
        #[allow(unused_mut)]
        let (mut chooser, mut promotion, mut providers): (Vec<Value>, Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new(), Vec::new());
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            let log = a.decisions.borrow();
            for entry in log.iter().skip(seen.chooser) {
                let request = match entry {
                    Value::Map(m) => Value::Map(m.iter().filter(|(k, _)| k.as_str() != "answer").map(|(k, v)| (k.clone(), v.clone())).collect()),
                    other => other.clone(),
                };
                chooser.push(Value::map([
                    ("request_hash", json::hash(&request).into()),
                    ("kind", entry.get("kind").cloned().unwrap_or(Value::Null)),
                    ("agent_id", entry.get("agent_id").cloned().unwrap_or(Value::Null)),
                    ("answer", entry.get("answer").cloned().unwrap_or(Value::Int(-1))),
                ]));
            }
            seen.chooser = log.len();
            if let Some(p) = &a.promotion {
                let asked = p.asked.borrow();
                for q in asked.iter().skip(seen.promotion).filter(|q| q.get("answer").is_some()) {
                    promotion.push(Value::map([
                        ("question_hash", promotion_question_hash(q).into()),
                        ("event_id", q.get("event").and_then(|e| e.get("event_id")).cloned().unwrap_or(Value::Null)),
                        ("answer", q.get("answer").cloned().unwrap_or(Value::Null)),
                    ]));
                }
                seen.promotion = asked.len();
            }
            let records = a.kernel.decision_records();
            providers.extend(records.iter().skip(seen.provider).map(animus::decision::DecisionRecord::to_value));
            seen.provider = records.len();
        }
        #[cfg(not(feature = "animus"))]
        let _ = seen;
        Value::map([("chooser", Value::List(chooser)), ("promotion", Value::List(promotion)), ("providers", Value::List(providers))])
    }

    /// The host's own observations of the step at `entry` of the run: the step's report value where it committed.
    fn host_observation(&self, entry: usize, value: Option<&Value>, seen: &mut Seen) -> Value {
        let answers = self.take_host_answers(seen);
        let mut m: BTreeMap<nexus::Text, Value> = BTreeMap::from([("entry".into(), (entry as i64).into()), ("answers".into(), answers)]);
        if let Some(v) = value {
            let (agency, narrative) = (self.journal_after("agency", seen.agency), self.journal_after("narrative", seen.narrative));
            let head = |l: &[Value], was: u64| l.iter().filter_map(|e| e.get("sequence").and_then(Value::as_int)).max().map_or(was, |s| s.max(0) as u64);
            (seen.agency, seen.narrative) = (head(&agency, seen.agency), head(&narrative, seen.narrative));
            let journals = Value::map([
                ("world", Value::List(items(v, "world_events").iter().map(|e| event_summary(e, true)).collect())),
                ("agency", Value::List(agency.iter().map(|e| event_summary(e, false)).collect())),
                ("narrative", Value::List(narrative.iter().map(|e| event_summary(e, false)).collect())),
            ]);
            // What each part was shown and woken by; whether it ran is NEXUS's (the step's outcome).
            let ran = match v.get("ran") {
                Some(Value::Map(parts)) => Value::Map(parts.iter().map(|(p, r)| (p.clone(), match r {
                    Value::Map(f) => Value::Map(f.iter().filter(|(k, _)| k.as_str() != "ran").map(|(k, x)| (k.clone(), x.clone())).collect()),
                    other => other.clone(),
                })).collect()),
                _ => Value::Null,
            };
            m.insert("journals".into(), journals);
            m.insert("host_receipts".into(), v.get("host_receipts").cloned().unwrap_or(Value::List(Vec::new())));
            m.insert("ran".into(), ran);
            m.insert("narrative_hash".into(), self.narrative_hash());
        } else {
            // Advance host journal cursors past events emitted during a failed step so continuing a saved embedded
            // recording across a failed step (`Recorder::from_value`) and replaying straight through agree.
            seen.agency = self.journal_head("agency");
            seen.narrative = self.journal_head("narrative");
        }
        Value::Map(m.into())
    }

    /// A step the composition added to the record (`entry`) goes into the host's own record too.
    pub(super) fn record_host_step(&mut self, entry: usize, value: Option<&Value>) {
        let Some(mut seen) = self.recorder.as_ref().map(|r| r.seen) else { return };
        let observed = self.host_observation(entry, value, &mut seen);
        let rec = self.recorder.as_mut().expect("recording");
        rec.seen = seen;
        rec.host.push(observed);
    }

    /// What the recorded session's host had set up that a save does not carry, for a replay to set up again.
    fn recording_setup(&self) -> Value {
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            let p = a.promotion.as_ref();
            return Value::map([
                ("promotion_rules", Value::List(p.map(|p| p.declared.clone()).unwrap_or_default())),
                ("promoted_by", Value::Map(p.map(|p| p.promoted_by.iter().map(|(k, l)| (k.into(), Value::List(l.iter().map(|a| a.as_str().into()).collect()))).collect()).unwrap_or_default())),
                ("promotion_callback", p.map_or(false, |p| p.answer.is_some()).into()),
                ("promotion_event_types", Value::List(p.map(|p| p.event_types.iter().map(|t| t.as_str().into()).collect()).unwrap_or_default())),
                ("chooser", self.host_chooser.into()),
            ]);
        }
        Value::map([("promotion_rules", Value::List(Vec::new())), ("promoted_by", Value::Map(BTreeMap::new().into())), ("promotion_callback", false.into()), ("promotion_event_types", Value::List(Vec::new())), ("chooser", false.into())])
    }

    /// Starts recording the run from here (NEXUS §19): NEXUS's record is begun at this frontier
    /// (`Composition::begin_run_with`, the random state being the session's seed), the session is saved as the
    /// frontier a replay loads, and from now on every call the host makes and every step go into the record. A session
    /// already recording starts a new record. Returns `{format, version, tick}`.
    pub fn start_recording(&mut self) -> Result<Value> {
        self.recorder = None;
        let save = self.save()?;
        #[cfg(feature = "animus")]
        let agency: Option<&dyn DecisionCollector> = self.agency.as_ref().map(|a| a as &dyn DecisionCollector);
        #[cfg(not(feature = "animus"))]
        let agency: Option<&dyn DecisionCollector> = None;
        let run = self.composition.begin_run_with(&self.world, agency, self.content_hashes.clone(), (self.seed as i64).into())?;
        let start = Value::map([("tick", self.tick().into()), ("save", save), ("setup", self.recording_setup()), ("narrative_hash", self.narrative_hash())]);
        let mut seen = Seen { agency: self.journal_head("agency"), narrative: self.journal_head("narrative"), ..Seen::default() };
        self.take_host_answers(&mut seen);
        self.recorder = Some(Recorder { start, run, host: Vec::new(), seen });
        Ok(Value::map([("format", RECORDING_FORMAT.into()), ("version", VERSION.into()), ("tick", self.tick().into())]))
    }

    /// Stops recording. The record made so far is dropped: export it first.
    pub fn stop_recording(&mut self) -> Result<Value> {
        let was = self.recorder.take();
        Ok(Value::map([("recording", was.is_some().into()), ("ticks", was.map_or(0, |r| r.run.recording.ticks.len() as i64).into())]))
    }

    /// Whether the session is recording.
    pub fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    /// The record of the run so far, as data (the format of this module). The session goes on recording.
    pub fn export_recording(&self) -> Result<Value> {
        self.recorder.as_ref().map(|r| r.to_value(self)).ok_or_else(|| NexusError::new(ErrorCode::PreconditionFailed, "the session is not recording: start_recording first"))
    }

    /// A decision provider of a replay: it answers from the recorded decisions of `name` and dispatches nothing.
    #[cfg(feature = "animus")]
    pub(super) fn register_recorded_provider(&mut self, name: &str, kind: &str, records: &[Value]) -> Result<Value> {
        let records = records.iter().map(animus::decision::DecisionRecord::from_value).collect::<Result<Vec<_>>>()?;
        self.register_provider_as(name, Box::new(animus::decision::RecordedProvider::new(name, records)), kind)
    }

    /// A recorded host input, given to a replaying session as the host gave it, by the name the record gives it. The
    /// host's own code (a chooser, a promotion callback, a decision provider) is not there: what it answered is given
    /// from the record.
    fn replay_input(&mut self, call: &str, args: &Value, answers: &Rc<RefCell<Answers>>, records: &BTreeMap<String, Vec<Value>>) -> Result<Value> {
        let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
        let int = |k: &str| args.get(k).and_then(Value::as_int).unwrap_or(0);
        let strings = |k: &str| -> Vec<String> { items(args, k).iter().filter_map(Value::as_str).map(str::to_string).collect() };
        let command = args.get("command").cloned().unwrap_or(Value::Null);
        let _ = (answers, records);
        match call {
            "submit_command" => self.submit(&command),
            "submit_at" => self.submit_at(int("tick"), &command),
            "report_outcome" => self.report_outcome_measured(text("id"), args.get("ok").and_then(Value::as_bool).unwrap_or(false), text("code"), args.get("measures").cloned().unwrap_or(Value::Null)),
            "report_outcome_as" => self.report_outcome_as(text("id"), text("executor"), int("epoch").max(0) as u64, args.get("ok").and_then(Value::as_bool).unwrap_or(false), text("code"), args.get("measures").cloned().unwrap_or(Value::Null)),
            "report_progress_as" => self.report_progress_as(text("id"), text("executor"), int("epoch").max(0) as u64, int("progress")),
            "narrative_input" => self.narrative_input(text("operation_id"), text("input_type"), args.get("payload").cloned().unwrap_or(Value::Null)),
            "claim" => self.claim(text("actor"), text("executor")),
            "release" => self.release(text("actor")),
            "release_execution_authority" => self.release_execution_authority(text("operation"), args.get("actor").and_then(Value::as_str)),
            "contract_cohort" => self.contract_cohort(args.get("request").unwrap_or(&Value::Null)),
            "expand_cohort" => self.expand_cohort(args.get("request").unwrap_or(&Value::Null)),
            "set_action_route" => self.set_action_route(text("route")),
            "set_schedule" => self.set_schedule(text("part"), int("every_n_ticks").max(0) as u64, int("offset")),
            "set_clock_owner" => self.set_clock_owner(text("owner")),
            "set_history_retention" => self.apply_retention(super::history::Retention::parse(args)?),
            "set_retention_policy" => self.set_retention_policy(args),
            "set_limits" => self.set_limits(SessionLimits::from_value(args.get("limits").unwrap_or(&Value::Null))?),
            "set_coordinator_limits" => self.set_coordinator_limits(int("max_in_flight").max(0) as usize, int("max_queue_depth").max(0) as usize),
            "set_agency_queue_depth" => self.set_agency_queue_depth(int("max_queue_depth").max(0) as usize),
            "set_wake_policy" => self.set_wake_policy(text("part"), &strings("event_types")),
            "wake" => self.wake(text("part"), text("reason")),
            "suspend_part" => self.suspend_part(text("part")),
            "resume_part" => self.resume_part(text("part")),
            "clear_promotion_callback" => self.clear_promotion_callback(),
            "set_promotion_rules" => self.set_promotion_rules(items(args, "rules")),
            "set_promotion_callback" => self.set_promotion_callback(replay_promotion(answers.clone()), &strings("event_types")),
            #[cfg(feature = "animus")]
            "set_observation_demand" => self.set_observation_demand(text("actor"), int("demand")).map(|_| Value::Null),
            #[cfg(feature = "animus")]
            "perceive_setup" => self.perceive_setup().map(|_| Value::Null),
            #[cfg(feature = "animus")]
            "set_decision_point" => self.set_decision_point(Box::new(ReplayPoint(answers.clone()))),
            #[cfg(feature = "animus")]
            "clear_decision_point" => self.clear_decision_point(),
            #[cfg(feature = "animus")]
            "register_decision_provider" => self.register_recorded_provider(text("name"), PROVIDER_KIND_HOST, records.get(text("name")).map_or(&[][..], |l| l.as_slice())),
            #[cfg(feature = "animus")]
            "register_oracle_provider" => self.register_recorded_provider(text("name"), PROVIDER_KIND_ORACLE, records.get(text("name")).map_or(&[][..], |l| l.as_slice())),
            other => Err(invalid(format!("a session recording holds no input {other:?} that this library replays"))),
        }
    }

    /// Replays a recording (NEXUS §19: "Replay with live dispatch disabled. Report the first divergent component,
    /// frontier, event, and input"; I-18: "Same inputs produce matching component hashes") with NEXUS's replay. A fresh
    /// session is loaded from the export in `dir` and the recording's starting save (`host_world`: the host's own
    /// world, where the recording was made over one), and NEXUS's record is replayed on its composition
    /// (`Composition::replay_begin`, `Replay`): each host input is given again as the host gave it and compared by
    /// NEXUS (`Replay::host_input`); each step is stepped by the session with `Replay::step` in the composition's place,
    /// which compares the scheduling first and the step after; then the session compares its own observations of the
    /// step. Every answer the host's own code gave in the run is given from the record.
    ///
    /// Returns `{identical, ticks, inputs, host_answers: {chooser, promotion, providers}, final: {tick, hashes},
    /// divergence}`. `ticks` and `inputs` count the steps and the inputs of the record that replayed as recorded (a
    /// step that failed in the run and fails the same way again is one); `host_answers` counts the chooser's and the
    /// promotion callback's recorded answers given again, and the providers' recorded decisions the replay answered
    /// from. `divergence` is null, or NEXUS's [`Divergence`] for the first place the replay did not go as recorded, as
    /// one object: its `DivergenceReport` (`tick`, `component`, `expected`, `actual`, `first_differing_event`,
    /// `first_differing_receipt`), the `entry` of the run it is at, the `frontier` recorded and replayed, and the
    /// `input` NEXUS names; with the host's own `event` (the first event of the step whose content the two do not share,
    /// `{component, expected, actual}`, from the host's observations; where NEXUS names no differing event, its id is
    /// the report's `first_differing_event`) and `cause` (`{entry, call}`: the host input that event came from, or the
    /// input the divergence is at, `call` being the session method the host called).
    /// `component` is NEXUS's: `coordinator`, `world`, `agency` or `random_state` where the run does not stand where
    /// the record began; `input` (another input than the record's here) or `host` (its result differs) for a host
    /// input; `scheduling` (the host's scheduling differs from the record's before a step), `agency` (another decision),
    /// `world`, `step` (the step ended otherwise), `schedule`, `events`, `receipts`, `narrative`, `routing`,
    /// `history_gap` or a component's hash after a step. The host's own observations add `agency` (a request the
    /// replay made of the host's code that the record does not hold at that place), `narrative` (its hash), `events`
    /// (a journal's content), `receipts` (the world's answers to the host's commands) and `schedule` (what a part was
    /// shown or woken by). A recording of another export is refused.
    pub fn replay_recording(dir: &str, world_id: &str, recording: &Value, host_world: Option<Box<dyn HostWorld>>) -> Result<Value> {
        check_format(recording)?;
        let start = field(recording, "start")?;
        let run = RunRecord::from_value(field(recording, "run")?)?;
        let host = items(recording, "host");
        let host_at: BTreeMap<i64, &Value> = host.iter().filter_map(|h| h.get("entry").and_then(Value::as_int).map(|i| (i, h))).collect();
        // Every decision a provider gave in the run, by the provider's name.
        let mut records: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for r in host.iter().flat_map(|h| items(h.get("answers").unwrap_or(&Value::Null), "providers")) {
            records.entry(r.get("provider").and_then(Value::as_str).unwrap_or_default().to_string()).or_default().push(r.clone());
        }
        let provider_answers = records.values().map(Vec::len).sum::<usize>();
        let (mut s, _) = Session::load_with(dir, world_id, field(start, "save")?, host_world, false, Some(&records), None)?;
        if recording.get("export_hash").and_then(Value::as_str) != Some(s.export_hash.as_str()) {
            return Err(NexusError::new(ErrorCode::IncompatibleVersion, "EXPORT_CHANGED: the recording was made with another export"));
        }
        s.recorder = None;
        let answers: Rc<RefCell<Answers>> = Default::default();
        s.replay_setup(field(start, "setup")?, &answers)?;

        let mut replayed = (0usize, 0usize);
        let given = |a: &Rc<RefCell<Answers>>| a.borrow().given;
        let outcome = |s: &Session, divergence: Option<Value>, replayed: (usize, usize), given: (usize, usize)| {
            Value::map([
                ("identical", divergence.is_none().into()),
                ("ticks", (replayed.0 as i64).into()),
                ("inputs", (replayed.1 as i64).into()),
                ("host_answers", Value::map([("chooser", (given.0 as i64).into()), ("promotion", (given.1 as i64).into()), ("providers", (provider_answers as i64).into())])),
                ("final", Value::map([("tick", s.tick().into()), ("hashes", s.state_hashes())])),
                ("divergence", divergence.unwrap_or(Value::Null)),
            ])
        };
        // Where the record began: NEXUS's (the coordinator, the world, the agency, the random state), then the narrative.
        let content_versions = s.content_hashes.clone();
        let begun = {
            #[cfg(feature = "animus")]
            let agency: Option<&dyn DecisionCollector> = s.agency.as_ref().map(|a| a as &dyn DecisionCollector);
            #[cfg(not(feature = "animus"))]
            let agency: Option<&dyn DecisionCollector> = None;
            s.composition.replay_begin(&run, &s.world, agency, &content_versions, &(s.seed as i64).into())?
        };
        let mut replay = match begun {
            Ok(r) => r,
            Err(d) => return Ok(outcome(&s, Some(divergence_value(&d, None, Value::Null)), replayed, given(&answers))),
        };
        let narrative_at_start = s.narrative_hash();
        if start.get("narrative_hash").unwrap_or(&Value::Null) != &narrative_at_start {
            let report = DivergenceReport { tick: s.tick(), component: "narrative".into(), expected: hash_text(start.get("narrative_hash")), actual: hash_text(Some(&narrative_at_start)), first_differing_event: None, first_differing_receipt: None };
            let d = Divergence { report, entry: None, expected_frontier: None, actual_frontier: None, input: None };
            return Ok(outcome(&s, Some(divergence_value(&d, None, Value::Null)), replayed, given(&answers)));
        }

        let mut seen = Seen { agency: s.journal_head("agency"), narrative: s.journal_head("narrative"), ..Seen::default() };
        s.take_host_answers(&mut seen);
        let mut observed_provider_total: usize = 0;
        while let Some((index, entry)) = replay.peek() {
            let divergence = match entry {
                RunEntry::Input(given_input) => {
                    let result = s.replay_input(&given_input.call, &given_input.args, &answers, &records);
                    let result = result_value(&result, Value::clone);
                    #[cfg(feature = "animus")]
                    let agency: Option<&dyn DecisionCollector> = s.agency.as_ref().map(|a| a as &dyn DecisionCollector);
                    #[cfg(not(feature = "animus"))]
                    let agency: Option<&dyn DecisionCollector> = None;
                    let d = replay.host_input(&s.composition, &given_input.call, &given_input.args, result, &s.world, agency)?;
                    if d.is_none() {
                        replayed.1 += 1;
                    }
                    d.map(|d| divergence_value(&d, None, Value::map([("entry", (index as i64).into()), ("call", session_call(&given_input.call).into())])))
                }
                RunEntry::Step(step) => {
                    let recorded_host = host_at.get(&(index as i64)).copied().unwrap_or(&Value::Null);
                    let recorded_step_providers = {
                        let recorded_answers = recorded_host.get("answers").unwrap_or(&Value::Null);
                        let mut a = answers.borrow_mut();
                        a.chooser.extend(items(recorded_answers, "chooser").iter().map(|c| (c.get("request_hash").and_then(Value::as_str).unwrap_or_default().to_string(), c.get("answer").and_then(Value::as_int).unwrap_or(-1))));
                        a.promotion.extend(items(recorded_answers, "promotion").iter().map(|p| (p.get("question_hash").and_then(Value::as_str).unwrap_or_default().to_string(), p.get("answer").cloned().unwrap_or(Value::Null))));
                        items(recorded_answers, "providers").len()
                    };
                    let caller = step.caller.clone().unwrap_or_default();
                    let stepped = s.step_tick_replayed(&mut replay, &caller, step.target_tick, step.budget)?;
                    // The session refused the step before the composition was asked (its clock owner, a target in
                    // the past, a lease it fences by): the record's step was never given, and the step ended
                    // otherwise than recorded.
                    let step_expected_frontier = match &step.outcome {
                        StepOutcome::Committed { tick, .. } => run.recording.ticks.get(*tick).and_then(|t| t.world_frontier.clone()),
                        StepOutcome::Failed { world_frontier, .. } => world_frontier.clone(),
                    };
                    if replay.peek().map(|(i, _)| i) == Some(index) {
                        let expected = match &step.outcome {
                            StepOutcome::Committed { .. } => "committed".to_string(),
                            StepOutcome::Failed { code, .. } => code.as_str().to_string(),
                        };
                        let actual = stepped.error.as_ref().map_or("committed".to_string(), |e| e.code.as_str().to_string());
                        let report = DivergenceReport { tick: step.target_tick, component: "step".into(), expected, actual, first_differing_event: None, first_differing_receipt: None };
                        let d = Divergence { report, entry: Some(index), expected_frontier: step_expected_frontier, actual_frontier: s.world_frontier().ok(), input: Some(format!("step_tick {}", step.target_tick)) };
                        return Ok(outcome(&s, Some(divergence_value(&d, None, Value::Null)), replayed, given(&answers)));
                    }
                    let observed = s.host_observation(index, stepped.value.as_ref(), &mut seen);
                    let observed_step_providers = items(observed.get("answers").unwrap_or(&Value::Null), "providers").len();
                    observed_provider_total += observed_step_providers;
                    let recorded_tick = match &step.outcome {
                        StepOutcome::Committed { tick, .. } => run.recording.ticks.get(*tick),
                        StepOutcome::Failed { .. } => None,
                    };
                    let actual_frontier = s.world_frontier().ok();
                    let mismatch = answers.borrow_mut().mismatch.take();
                    // SYS-R03.T3: verify every recorded chooser, promotion, and provider answer for this step was
                    // consumed exactly once before advancing to the next step.
                    let unconsumed_step = {
                        let a = answers.borrow();
                        if !a.chooser.is_empty() {
                            Some(("unconsumed chooser answers", format!("0"), format!("{} unconsumed chooser answer(s)", a.chooser.len())))
                        } else if !a.promotion.is_empty() {
                            Some(("unconsumed promotion answers", format!("0"), format!("{} unconsumed promotion answer(s)", a.promotion.len())))
                        } else if observed_step_providers != recorded_step_providers {
                            Some((
                                "provider answers consumed",
                                format!("{recorded_step_providers} recorded provider answer(s)"),
                                format!("{observed_step_providers} consumed provider answer(s)"),
                            ))
                        } else {
                            None
                        }
                    };
                    let d = match (mismatch, stepped.divergence, unconsumed_step) {
                        // The replay asked the host's code something the record does not hold at that place.
                        (Some((what, e, a)), _, _) => {
                            let report = DivergenceReport { tick: step.target_tick, component: "agency".into(), expected: format!("{what} {e}"), actual: format!("{what} {a}"), first_differing_event: None, first_differing_receipt: None };
                            Some(Divergence { report, entry: Some(index), expected_frontier: step_expected_frontier, actual_frontier, input: Some(format!("step_tick {}", step.target_tick)) })
                        }
                        (None, Some(d), _) => Some(d),
                        (None, None, Some((what, e, a))) => {
                            let report = DivergenceReport { tick: step.target_tick, component: "agency".into(), expected: format!("{what}: {e}"), actual: format!("{what}: {a}"), first_differing_event: None, first_differing_receipt: None };
                            Some(Divergence { report, entry: Some(index), expected_frontier: step_expected_frontier, actual_frontier, input: Some(format!("step_tick {}", step.target_tick)) })
                        }
                        (None, None, None) => compare_host(step.target_tick, index, recorded_tick, recorded_host, &observed, actual_frontier),
                    };
                    match d {
                        None => {
                            replayed.0 += 1;
                            None
                        }
                        Some(d) => {
                            let event = first_event(recorded_host, &observed, &d.report.component);
                            let cause = event.as_ref().map_or(Value::Null, |ev| input_for_event(&run, index, ev));
                            Some(divergence_value(&d, event, cause))
                        }
                    }
                }
            };
            if divergence.is_some() {
                return Ok(outcome(&s, divergence, replayed, given(&answers)));
            }
        }
        // SYS-R03.T3: at replay finish, verify zero unconsumed recorded chooser, promotion, or provider answers remain.
        let unconsumed_finish: Option<(String, String)> = {
            let a = answers.borrow();
            if !a.chooser.is_empty() {
                Some(("0 unconsumed chooser answers".into(), format!("{} unconsumed chooser answer(s)", a.chooser.len())))
            } else if !a.promotion.is_empty() {
                Some(("0 unconsumed promotion answers".into(), format!("{} unconsumed promotion answer(s)", a.promotion.len())))
            } else {
                #[cfg(feature = "animus")]
                let unconsumed_providers = s
                    .agency
                    .as_ref()
                    .map(|ag| ag.kernel.unconsumed_decision_records())
                    .unwrap_or_default();
                #[cfg(not(feature = "animus"))]
                let unconsumed_providers: BTreeMap<String, Vec<Value>> = BTreeMap::new();
                if !unconsumed_providers.is_empty() {
                    let count: usize = unconsumed_providers.values().map(Vec::len).sum();
                    let names: Vec<String> = unconsumed_providers.keys().cloned().collect();
                    Some((
                        "0 unconsumed provider answers".into(),
                        format!("{count} unconsumed provider answer(s) in {names:?}"),
                    ))
                } else if observed_provider_total != provider_answers {
                    Some((
                        format!("{provider_answers} recorded provider answer(s) consumed"),
                        format!("{observed_provider_total} provider answer(s) consumed"),
                    ))
                } else {
                    None
                }
            }
        };
        if let Some((expected, actual)) = unconsumed_finish {
            let report = DivergenceReport {
                tick: s.tick(),
                component: "agency".into(),
                expected,
                actual,
                first_differing_event: None,
                first_differing_receipt: None,
            };
            let d = Divergence { report, entry: None, expected_frontier: None, actual_frontier: s.world_frontier().ok(), input: None };
            return Ok(outcome(&s, Some(divergence_value(&d, None, Value::Null)), replayed, given(&answers)));
        }
        let end = replay.finish(&s.composition, None)?;
        Ok(outcome(&s, end.map(|d| divergence_value(&d, None, Value::Null)), replayed, given(&answers)))
    }

    /// One step of a replay, by the session with NEXUS's `Replay::step` in the composition's place: NEXUS's
    /// divergence, and the step's report value where it committed.
    fn step_tick_replayed(&mut self, replay: &mut nexus::Replay<'_>, caller: &str, target: Tick, budget: usize) -> Result<ReplayedStep> {
        let mut divergence = None;
        self.rec_depth += 1;
        let r = self.step_tick_inner(caller, target, budget, Some((replay, &mut divergence)));
        self.rec_depth -= 1;
        match r {
            Ok(v) => Ok(ReplayedStep { divergence, value: Some(v), error: None }),
            Err(e) => Ok(ReplayedStep { divergence, value: None, error: Some(e) }),
        }
    }

    /// What the recorded session's host had set up before the recording started, set up again on a replay.
    fn replay_setup(&mut self, setup: &Value, answers: &Rc<RefCell<Answers>>) -> Result<()> {
        let _ = answers;
        #[cfg(feature = "animus")]
        {
            let rules = items(setup, "promotion_rules");
            if !rules.is_empty() {
                self.set_promotion_rules(rules)?;
            } else if setup.get("promotion_callback").and_then(Value::as_bool) == Some(true) {
                let types: Vec<String> = items(setup, "promotion_event_types").iter().filter_map(Value::as_str).map(str::to_string).collect();
                self.set_promotion_callback(replay_promotion(answers.clone()), &types)?;
            }
            if let Some(p) = self.agency.as_mut().and_then(|a| a.promotion.as_mut()) {
                p.promoted_by = setup.get("promoted_by").and_then(Value::as_map).map(|m| m.iter().map(|(k, l)| (k.into(), l.as_list().unwrap_or(&[]).iter().filter_map(Value::as_str).map(str::to_string).collect())).collect()).unwrap_or_default();
            }
            if setup.get("chooser").and_then(Value::as_bool) == Some(true) {
                self.set_decision_point(Box::new(ReplayPoint(answers.clone())))?;
            }
        }
        #[cfg(not(feature = "animus"))]
        let _ = setup;
        Ok(())
    }

    /// Compares two recordings as data and reports their first difference (the library call behind BA-CAR-001
    /// SC-04.T2: "compare two recorded runs and identify their first available differing causal event or state
    /// transition"). No session is opened and neither recording is changed. `a` is `expected`, `b` is `actual`. Each is
    /// read as NEXUS's record, its steps in order with the host inputs given before each, and the host's own
    /// observations of each step.
    ///
    /// Returns `{identical, compared_ticks, ticks: {expected, actual}, first_differing_input, divergence, first}`:
    ///
    /// - `first_differing_input`: null, or the first input one run was given and the other was not: `{kind, ...,
    ///   expected, actual}` with `kind` `seed` (NEXUS's random state), `content` (the export, the graphs or a
    ///   component's content version), `setup` (what the host set up before the record began), `call` (a host call:
    ///   its `call`, the session method the host called, the `entry` of each record and the `tick` it preceded, the
    ///   arguments of each), `schedule` (the target or the caller of a step), `budget` (a step's work budget), or `chooser`,
    ///   `promotion` or `provider` (an answer the host's code gave inside a step, with its `index`);
    /// - `divergence`: null, or the first differing state transition as NEXUS's `DivergenceReport` (the `tick` and the
    ///   `component` whose canonical hash first differs, world, agency, narrative, coordinator in that order; else
    ///   `events` where a journal's content does, `receipts` where a receipt does, `schedule` where a part ran or was
    ///   shown otherwise, `step` where a step committed in one and failed in the other), with the `frontier` of each
    ///   run there and the first differing causal `event` of that step as each run recorded it (`{component,
    ///   expected, actual}`: id, type, actor, correlation, causes and content hash);
    /// - `first`: `input` when the differing input precedes the divergence, `state` when the state differs first,
    ///   null when nothing differs. The steps both recordings hold are compared; `ticks` tells how many each holds.
    pub fn compare_recordings(a: &Value, b: &Value) -> Result<Value> {
        check_format(a)?;
        check_format(b)?;
        let (ra, rb) = (RunRecord::from_value(field(a, "run")?)?, RunRecord::from_value(field(b, "run")?)?);
        let (ha, hb) = (host_by_entry(a), host_by_entry(b));
        let (sa, sb) = (steps(&ra), steps(&rb));
        let compared = sa.len().min(sb.len());

        let mut input: Option<Value> = None;
        let differ = |kind: &str, tick: Tick, expected: Value, actual: Value, more: Vec<(&str, Value)>| {
            let mut m: BTreeMap<nexus::Text, Value> = BTreeMap::from([("kind".into(), kind.into()), ("tick".into(), tick.into()), ("expected".into(), expected), ("actual".into(), actual)]);
            m.extend(more.into_iter().map(|(k, v)| (k.into(), v)));
            Value::Map(m.into())
        };
        let start_tick = |r: &Value| r.get("start").and_then(|s| s.get("tick")).and_then(Value::as_int).unwrap_or(0);
        let setup = |r: &Value| r.get("start").and_then(|s| s.get("setup")).cloned().unwrap_or(Value::Null);
        // What was run.
        if ra.random_state != rb.random_state {
            input = Some(differ("seed", start_tick(a), ra.random_state.clone(), rb.random_state.clone(), Vec::new()));
        } else if a.get("export_hash") != b.get("export_hash") || ra.recording.content_versions != rb.recording.content_versions || a.get("graphs") != b.get("graphs") {
            let versions = |r: &RunRecord, v: &Value| Value::map([("export_hash", v.get("export_hash").cloned().unwrap_or(Value::Null)), ("graphs", v.get("graphs").cloned().unwrap_or(Value::Null)), ("content_versions", Value::Map(r.recording.content_versions.iter().map(|(k, h)| (k.into(), h.as_str().into())).collect()))]);
            input = Some(differ("content", start_tick(a), versions(&ra, a), versions(&rb, b), Vec::new()));
        } else if setup(a) != setup(b) {
            input = Some(differ("setup", start_tick(a), setup(a), setup(b), Vec::new()));
        }
        // The first differing state: where each began, then step by step.
        let mut divergence: Option<Value> = None;
        let began = |r: &RunRecord, v: &Value| -> Vec<(&'static str, Option<String>)> {
            vec![
                ("world", Some(r.start.world_hash.clone())),
                ("agency", r.start.agency_hash.clone()),
                ("narrative", v.get("start").and_then(|s| s.get("narrative_hash")).and_then(Value::as_str).map(str::to_string)),
                ("coordinator", r.start.coordinator.get("state_hash").and_then(Value::as_str).map(str::to_string)),
            ]
        };
        for ((c, x), (_, y)) in began(&ra, a).into_iter().zip(began(&rb, b)) {
            if let (Some(x), Some(y)) = (x, y) {
                if x != y && divergence.is_none() {
                    let d = Divergence { report: DivergenceReport { tick: start_tick(a), component: c.into(), expected: x, actual: y, first_differing_event: None, first_differing_receipt: None }, entry: None, expected_frontier: None, actual_frontier: None, input: None };
                    divergence = Some(flat(&d, None, Value::Null));
                }
            }
        }
        for k in 0..compared {
            let ((ia, xa, ta), (ib, xb, tb)) = (&sa[k], &sb[k]);
            let target = ta.target_tick;
            if input.is_none() {
                // The host's calls before this step, in order.
                for n in 0..ia.len().max(ib.len()) {
                    let (x, y) = (ia.get(n), ib.get(n));
                    let same = matches!((x, y), (Some((_, x)), Some((_, y))) if x.call == y.call && x.args == y.args);
                    if !same {
                        let call = x.or(y).map_or(Value::Null, |(_, e)| session_call(&e.call).into());
                        let args = |e: Option<&(usize, &nexus::record::RecordedInput)>| e.map_or(Value::Null, |(_, e)| e.args.clone());
                        let at = |e: Option<&(usize, &nexus::record::RecordedInput)>| e.map_or(Value::Null, |(i, _)| (*i as i64).into());
                        input = Some(differ("call", target, args(x), args(y), vec![("call", call), ("entry", at(x.or(y))), ("entry_actual", at(y))]));
                        break;
                    }
                }
            }
            let (host_a, host_b) = (ha.get(xa).copied().unwrap_or(&Value::Null), hb.get(xb).copied().unwrap_or(&Value::Null));
            if input.is_none() {
                if ta.target_tick != tb.target_tick || ta.caller != tb.caller {
                    let side = |s: &nexus::record::RecordedStep| Value::map([("target", s.target_tick.into()), ("caller", s.caller.as_deref().map_or(Value::Null, Value::from))]);
                    input = Some(differ("schedule", target, side(ta), side(tb), Vec::new()));
                } else if ta.budget != tb.budget {
                    input = Some(differ("budget", target, (ta.budget as i64).into(), (tb.budget as i64).into(), Vec::new()));
                } else {
                    for kind in ["chooser", "promotion", "providers"] {
                        let (la, lb) = (items(host_a.get("answers").unwrap_or(&Value::Null), kind), items(host_b.get("answers").unwrap_or(&Value::Null), kind));
                        if let Some(n) = (0..la.len().max(lb.len())).find(|n| la.get(*n) != lb.get(*n)) {
                            let name = if kind == "providers" { "provider" } else { kind };
                            input = Some(differ(name, target, la.get(n).cloned().unwrap_or(Value::Null), lb.get(n).cloned().unwrap_or(Value::Null), vec![("index", (n as i64).into())]));
                            break;
                        }
                    }
                }
            }
            if divergence.is_none() {
                let tick_of = |s: &nexus::record::RecordedStep, r: &'_ RunRecord| match &s.outcome {
                    StepOutcome::Committed { tick, .. } => r.recording.ticks.get(*tick).cloned(),
                    StepOutcome::Failed { .. } => None,
                };
                let end = |s: &nexus::record::RecordedStep| match &s.outcome {
                    StepOutcome::Committed { .. } => "committed".to_string(),
                    StepOutcome::Failed { code, .. } => code.as_str().to_string(),
                };
                let failed_frontier = |s: &nexus::record::RecordedStep| match &s.outcome {
                    StepOutcome::Failed { world_frontier, .. } => world_frontier.clone(),
                    StepOutcome::Committed { .. } => None,
                };
                let found = match (tick_of(ta, &ra), tick_of(tb, &rb)) {
                    (Some(x), Some(y)) => compare_steps(ta, &x, host_a, tb, &y, host_b, *xa),
                    (x, y) if end(ta) != end(tb) => {
                        let d = Divergence {
                            report: DivergenceReport { tick: target, component: "step".into(), expected: end(ta), actual: end(tb), first_differing_event: None, first_differing_receipt: None },
                            entry: Some(*xa),
                            expected_frontier: x.and_then(|t| t.world_frontier).or_else(|| failed_frontier(ta)),
                            actual_frontier: y.and_then(|t| t.world_frontier).or_else(|| failed_frontier(tb)),
                            input: None,
                        };
                        Some((d, None))
                    }
                    (None, None) => {
                        let (fa, fb) = (failed_frontier(ta), failed_frontier(tb));
                        if fa.is_some() && fb.is_some() && fa != fb {
                            let d = Divergence {
                                report: DivergenceReport {
                                    tick: target,
                                    component: "world".into(),
                                    expected: ta.component_hashes.get("world").cloned().unwrap_or_default(),
                                    actual: tb.component_hashes.get("world").cloned().unwrap_or_default(),
                                    first_differing_event: None,
                                    first_differing_receipt: None,
                                },
                                entry: Some(*xa),
                                expected_frontier: fa,
                                actual_frontier: fb,
                                input: Some(format!("step_tick {target}")),
                            };
                            Some((d, None))
                        } else {
                            ["world", "agency", "coordinator"].into_iter().find_map(|c| {
                                let (x, y) = (ta.component_hashes.get(c), tb.component_hashes.get(c));
                                (x != y).then(|| {
                                    let d = Divergence {
                                        report: DivergenceReport {
                                            tick: target,
                                            component: c.into(),
                                            expected: x.cloned().unwrap_or_default(),
                                            actual: y.cloned().unwrap_or_default(),
                                            first_differing_event: None,
                                            first_differing_receipt: None,
                                        },
                                        entry: Some(*xa),
                                        expected_frontier: fa.clone(),
                                        actual_frontier: fb.clone(),
                                        input: Some(format!("step_tick {target}")),
                                    };
                                    (d, None)
                                })
                            })
                        }
                    }
                    _ => None,
                };
                if let Some((d, event)) = found {
                    let cause = event.as_ref().map_or(Value::Null, |ev| input_for_event(&ra, *xa, ev));
                    divergence = Some(flat(&d, event, cause));
                }
            }
            if input.is_some() && divergence.is_some() {
                break;
            }
        }
        let first = match (&input, &divergence) {
            (None, None) => Value::Null,
            (Some(_), None) => "input".into(),
            (None, Some(_)) => "state".into(),
            (Some(i), Some(d)) => if i.get("tick").and_then(Value::as_int).unwrap_or(0) <= d.get("tick").and_then(Value::as_int).unwrap_or(0) { "input".into() } else { "state".into() },
        };
        Ok(Value::map([
            ("identical", (input.is_none() && divergence.is_none()).into()),
            ("compared_ticks", (compared as i64).into()),
            ("ticks", Value::map([("expected", (sa.len() as i64).into()), ("actual", (sb.len() as i64).into())])),
            ("first_differing_input", input.unwrap_or(Value::Null)),
            ("divergence", divergence.unwrap_or(Value::Null)),
            ("first", first),
        ]))
    }
}

/// A record's steps in order, each with the host inputs given before it: `(inputs, entry, step)`.
type Step<'x> = (Vec<(usize, &'x nexus::record::RecordedInput)>, usize, &'x nexus::record::RecordedStep);

fn steps(r: &RunRecord) -> Vec<Step<'_>> {
    let (mut out, mut pending) = (Vec::new(), Vec::new());
    for (i, e) in r.entries.iter().enumerate() {
        match e {
            RunEntry::Step(s) => out.push((std::mem::take(&mut pending), i, s)),
            RunEntry::Input(input) => pending.push((i, input)),
        }
    }
    out
}

/// The host's observations of a recording, by the entry of the step they are of.
fn host_by_entry(v: &Value) -> BTreeMap<usize, &Value> {
    items(v, "host").iter().filter_map(|h| h.get("entry").and_then(Value::as_int).map(|i| (i.max(0) as usize, h))).collect()
}

fn hash_text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("none").to_string()
}

/// The first event of a step whose content the two observations do not share: from `component`'s journal where it
/// keeps one that differs, else from the first journal that does. `{component, expected, actual}`.
fn first_event(expected: &Value, actual: &Value, component: &str) -> Option<Value> {
    let journal = |e: &Value, c: &str| -> Vec<Value> { e.get("journals").and_then(|j| j.get(c)).and_then(Value::as_list).map(|l| l.to_vec()).unwrap_or_default() };
    // The world's events are compared whole (id and content); the others by content.
    let same = |c: &str, x: &Value, y: &Value| x.get("hash") == y.get("hash") && (c != "world" || x.get("event_id") == y.get("event_id"));
    let differing = |c: &str| -> Option<Value> {
        let (x, y) = (journal(expected, c), journal(actual, c));
        (0..x.len().max(y.len())).find(|i| !matches!((x.get(*i), y.get(*i)), (Some(a), Some(b)) if same(c, a, b))).map(|i| Value::map([("component", c.into()), ("expected", x.get(i).cloned().unwrap_or(Value::Null)), ("actual", y.get(i).cloned().unwrap_or(Value::Null))]))
    };
    std::iter::once(component).filter(|c| JOURNALS.contains(c)).chain(JOURNALS).find_map(differing)
}

fn event_id(event: &Option<Value>) -> Option<String> {
    event.as_ref().and_then(|e| e.get("expected").filter(|x| **x != Value::Null).or_else(|| e.get("actual")).and_then(|x| x.get("event_id")).and_then(Value::as_str).map(str::to_string))
}

/// The first of the host's own observations of a step that the replay did not make as recorded, NEXUS having found
/// none of its own: the narrative's hash; the content of a journal's events (`events`); the world's answers to the
/// host's commands (`receipts`); what a part was shown or woken by (`schedule`).
fn compare_host(tick: Tick, entry: usize, recorded: Option<&TickRecord>, expected: &Value, actual: &Value, actual_frontier: Option<Frontier>) -> Option<Divergence> {
    let expected_frontier = recorded.and_then(|t| t.world_frontier.clone());
    let diverge = |component: &str, x: String, y: String, event: Option<String>| Divergence {
        report: DivergenceReport { tick, component: component.into(), expected: x, actual: y, first_differing_event: event, first_differing_receipt: None },
        entry: Some(entry),
        expected_frontier: expected_frontier.clone(),
        actual_frontier: actual_frontier.clone(),
        input: Some(format!("step_tick {tick}")),
    };
    if expected.get("narrative_hash") != actual.get("narrative_hash") {
        let event = first_event(expected, actual, "narrative");
        return Some(diverge("narrative", hash_text(expected.get("narrative_hash")), hash_text(actual.get("narrative_hash")), event_id(&event)));
    }
    if let Some(event) = first_event(expected, actual, "world") {
        let side = |k: &str| event.get(k).and_then(|x| x.get("hash")).and_then(Value::as_str).unwrap_or("no event").to_string();
        return Some(diverge("events", side("expected"), side("actual"), event_id(&Some(event.clone()))));
    }
    let host = |e: &Value| e.get("host_receipts").cloned().unwrap_or(Value::List(Vec::new()));
    if host(expected) != host(actual) {
        let (x, y) = (host(expected), host(actual));
        let (lx, ly) = (x.as_list().unwrap_or(&[]), y.as_list().unwrap_or(&[]));
        let op = (0..lx.len().max(ly.len())).find(|i| lx.get(*i) != ly.get(*i)).and_then(|i| lx.get(i).or(ly.get(i))).and_then(|r| r.get("operation_id")).and_then(Value::as_str).map(str::to_string);
        let mut d = diverge("receipts", json::hash(&x), json::hash(&y), None);
        d.report.first_differing_receipt = op;
        return Some(d);
    }
    let ran = |e: &Value| e.get("ran").map_or(String::new(), json::encode);
    if ran(expected) != ran(actual) {
        return Some(diverge("schedule", ran(expected), ran(actual), None));
    }
    None
}

/// The first place two recorded steps that both committed differ, as data (`compare_recordings`): a component's
/// canonical hash, in the order world, agency, narrative, coordinator; else a journal's events (`events`); else a
/// receipt (`receipts`); else which parts ran or what they were shown (`schedule`). With it, the first event of the
/// step the two do not share.
fn compare_steps(sa: &nexus::record::RecordedStep, ta: &TickRecord, ha: &Value, sb: &nexus::record::RecordedStep, tb: &TickRecord, hb: &Value, entry: usize) -> Option<(Divergence, Option<Value>)> {
    let diverge = |component: &str, x: String, y: String, event: Option<String>, receipt: Option<String>| Divergence {
        report: DivergenceReport { tick: ta.target_tick, component: component.into(), expected: x, actual: y, first_differing_event: event, first_differing_receipt: receipt },
        entry: Some(entry),
        expected_frontier: ta.world_frontier.clone(),
        actual_frontier: tb.world_frontier.clone(),
        input: Some(format!("step_tick {}", ta.target_tick)),
    };
    let receipts = |x: &[Receipt], y: &[Receipt]| (0..x.len().max(y.len())).find(|i| x.get(*i) != y.get(*i)).and_then(|i| x.get(i).or(y.get(i)).map(|r| r.operation_id.clone()));
    let first_receipt = || receipts(&ta.submitted_receipts, &tb.submitted_receipts).or_else(|| receipts(&ta.final_receipts, &tb.final_receipts));
    let narrative = |h: &Value| h.get("narrative_hash").and_then(Value::as_str).map(str::to_string);
    for c in ["world", "agency", "narrative", "coordinator"] {
        let (x, y) = match c {
            "narrative" => (narrative(ha), narrative(hb)),
            _ => (sa.component_hashes.get(c).cloned(), sb.component_hashes.get(c).cloned()),
        };
        if let (Some(x), Some(y)) = (x, y) {
            if x != y {
                let event = first_event(ha, hb, c);
                return Some((diverge(c, x, y, event_id(&event), first_receipt()), event));
            }
        }
    }
    if let Some(event) = JOURNALS.iter().find_map(|c| first_event(ha, hb, c)) {
        let side = |k: &str| event.get(k).and_then(|x| x.get("hash")).and_then(Value::as_str).unwrap_or("no event").to_string();
        return Some((diverge("events", side("expected"), side("actual"), event_id(&Some(event.clone())), first_receipt()), Some(event)));
    }
    let host = |e: &Value| e.get("host_receipts").cloned().unwrap_or(Value::List(Vec::new()));
    if let Some(op) = first_receipt().or_else(|| (host(ha) != host(hb)).then(String::new)) {
        let all = |t: &TickRecord, h: &Value| json::hash(&Value::List(t.submitted_receipts.iter().chain(&t.final_receipts).map(Receipt::to_value).chain(std::iter::once(host(h))).collect()));
        return Some((diverge("receipts", all(ta, ha), all(tb, hb), None, (!op.is_empty()).then_some(op)), None));
    }
    let ran = |s: &nexus::record::RecordedStep, h: &Value| {
        let (agency, narrative) = match &s.outcome {
            StepOutcome::Committed { agency_ran, narrative_ran, .. } => (*agency_ran, *narrative_ran),
            StepOutcome::Failed { .. } => (false, false),
        };
        format!("agency:{agency} narrative:{narrative} {}", h.get("ran").map_or(String::new(), json::encode))
    };
    if ran(sa, ha) != ran(sb, hb) {
        return Some((diverge("schedule", ran(sa, ha), ran(sb, hb), None, None), None));
    }
    None
}

/// The hash of a promotion question: the event and the candidates the host was asked about.
fn promotion_question_hash(question: &Value) -> String {
    json::hash(&Value::map([("event", question.get("event").cloned().unwrap_or(Value::Null)), ("candidates", question.get("candidates").cloned().unwrap_or(Value::Null))]))
}

/// The promotion callback of a replay: each question is answered with the answer the record holds for it.
fn replay_promotion(answers: Rc<RefCell<Answers>>) -> Box<dyn FnMut(&Value) -> Result<Value>> {
    Box::new(move |question: &Value| {
        let asked = promotion_question_hash(question);
        let mut a = answers.borrow_mut();
        match a.promotion.pop_front() {
            Some((expected, answer)) if expected == asked => {
                a.given.1 += 1;
                Ok(answer)
            }
            other => {
                if a.mismatch.is_none() {
                    a.mismatch = Some(("promotion question".into(), other.map_or("no recorded question".into(), |(h, _)| h), asked));
                }
                Ok(Value::Null)
            }
        }
    })
}

/// A divergence as one object: NEXUS's report flattened, with the entry of the record, the frontier of each side,
/// NEXUS's input, the differing event as the host observed it on each side (whose id is the report's
/// `first_differing_event` where NEXUS names none), and the host input that event came from (`cause`).
fn flat(d: &Divergence, event: Option<Value>, cause: Value) -> Value {
    let mut report = d.report.clone();
    if report.first_differing_event.is_none() {
        report.first_differing_event = event_id(&event);
    }
    let mut m = match report.to_value() {
        Value::Map(m) => m,
        _ => BTreeMap::new().into(),
    };
    m.insert("entry".into(), d.entry.map_or(Value::Null, |i| (i as i64).into()));
    m.insert("frontier".into(), Value::map([("expected", d.expected_frontier.as_ref().map_or(Value::Null, Frontier::to_value)), ("actual", d.actual_frontier.as_ref().map_or(Value::Null, Frontier::to_value))]));
    m.insert("input".into(), d.input.as_deref().map_or(Value::Null, Value::from));
    m.insert("event".into(), event.unwrap_or(Value::Null));
    m.insert("cause".into(), cause);
    Value::Map(m)
}

/// A replay's divergence as one object (see [`flat`]); `cause` is the host input the divergence is at, where it is
/// one.
fn divergence_value(d: &Divergence, event: Option<Value>, cause: Value) -> Value {
    flat(d, event, cause)
}

/// The host input a differing event came from: the last input before `upto` whose command, or whose reported outcome,
/// carries the operation id the event is correlated with, as `{entry, call}`. Null where the event came from no host
/// input.
fn input_for_event(run: &RunRecord, upto: usize, event: &Value) -> Value {
    let correlation = |side: &str| event.get(side).and_then(|e| e.get("correlation_id")).and_then(Value::as_str).map(str::to_string);
    let Some(id) = correlation("expected").or_else(|| correlation("actual")) else { return Value::Null };
    let names = |i: &nexus::record::RecordedInput| {
        let at = |v: Option<&Value>, k: &str| v.and_then(|v| v.get(k)).and_then(Value::as_str).map(str::to_string);
        let (args, ok) = (Some(&i.args), i.result.get("ok"));
        [at(args.and_then(|a| a.get("command")), "id"), at(args.and_then(|a| a.get("command")), "intent"), at(args, "id"), at(ok, "id"), at(ok, "operation_id")].into_iter().flatten().any(|x| x == id)
    };
    run.entries.iter().enumerate().take(upto).rev().find_map(|(k, e)| match e {
        RunEntry::Input(i) if names(i) => Some(Value::map([("entry", (k as i64).into()), ("call", session_call(&i.call).into())])),
        _ => None,
    }).unwrap_or(Value::Null)
}
