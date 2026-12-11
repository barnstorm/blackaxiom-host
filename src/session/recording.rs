//! Recording, replay and first divergence for a session (NEXUS §19; I-18; BA-CAR-001 NX-03, and the library call
//! behind SC-04.T2).
//!
//! NEXUS §19: "Record accepted inputs, provider observations, external outcomes, content versions, random state, work
//! budgets, and scheduling order. Use canonical per-engine hashes and a composite manifest hash. Replay with live
//! dispatch disabled. Report the first divergent component, frontier, event, and input."
//!
//! A recording is data (`nexus::Value`), in the format [`RECORDING_FORMAT`]:
//!
//! - what was run: the seed, the graphs, the export's hash and each component's content version;
//! - `start`: the frontier the recording started from, as a save of the session at that moment, with the component
//!   hashes there and what the host had set up that a save does not carry (the promotion declarations and whom they
//!   promoted, whether a promotion callback or a chooser was set);
//! - `recording`: NEXUS's own [`nexus::record::Recording`], one [`TickRecord`] for every tick that committed: the
//!   target tick, the work budget, the observer, the intents the agency submitted and the world's receipts, the world
//!   events delivered, the final receipts, the routed narrative requests, the narrative inputs the host gave, the
//!   world's frontier, and the canonical state hash of the world, the agency, the narrative and the coordinator;
//! - `entries`: everything in the order it happened. An `input` is a call the host made on the session, with its
//!   arguments and its result (a command, a scheduled command, an outcome it reported, a claim, an interval, a wake:
//!   every call that changes the session). A `tick` is a step: who called for it, its target and budget, the tick
//!   record it produced (or the error it failed with), which parts took part, the events each component's journal
//!   gained, the composite hash of the component hashes, and the host's answers given inside the tick: the
//!   chooser's to each decision request, the promotion callback's, and the decision providers' (ANIMUS's own
//!   `DecisionRecord`s).
//!
//! A replay opens a fresh session from the export and the recording's starting save and drives it from the record
//! alone: the recorded inputs are given again, and every answer the host's own code gave is given from the record
//! (the chooser's, the promotion callback's, and every decision provider's through `animus::decision::
//! RecordedProvider`), so no host code and no decision library is called. After every tick the component hashes, the
//! journals and the receipts are compared with the recorded ones, and the first that differs is reported as NEXUS's
//! [`DivergenceReport`], with the frontier, the event and the input beside it.
//!
//! This is a second recorder beside NEXUS's own (`Composition::begin_run_with`, `input_recorded`,
//! `step_tick_recorded`, `replay_begin` and `Replay`), and is to be rebuilt on it (BA-CAR-001 NX-03; rules 2 and 3).
//! NEXUS's recorded step takes the caller, its replay runs the real agency again, and a host's own inputs between
//! steps are recorded and given again by the host on its own composition (nexus 1077d2f). What still stands in the
//! way: `Replay::step` sets the composition's scheduling (the wakes owed, the intervals, the suspended scopes and the
//! authority map) to the record's before each step instead of checking it against what the host's own inputs set, so
//! a record that lacks a wake, an interval or a suspension replays as if it held it, where this replay reports the
//! input left out (`tests/replay.rs`, `every_host_call_and_a_failed_tick_are_recorded_and_replayed`); and the composition's scheduling is not readable by the host, so a
//! check on top would be a second copy of the replay's own rule. Until NEXUS's replay checks it, the session writes
//! and checks NEXUS's record types (`Recording`, `TickRecord`, `DivergenceReport`) itself, at the same points.

use super::*;
use nexus::json;
use nexus::record::{DivergenceReport, RecordedIntent, RecordedNarrativeInput, Recording, TickRecord};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// The format of a session recording.
pub const RECORDING_FORMAT: &str = "blackaxiom.session_recording";

/// The components whose canonical hashes a tick record carries, in the order a divergence is looked for: the world
/// first, so that a difference is reported at its source and not where it was carried to.
const COMPONENTS: [&str; 4] = ["world", "agency", "narrative", "coordinator"];
/// The components that keep a journal.
const JOURNALS: [&str; 3] = ["world", "agency", "narrative"];

/// The record of a run in the making.
pub(super) struct Recorder {
    /// `{tick, hashes, save, setup}`: where the recording started.
    start: Value,
    ticks: Vec<TickRecord>,
    entries: Vec<Value>,
    /// The narrative inputs the host gave since the last tick (the next tick record's `narrative_inputs`).
    narrative_inputs: Vec<RecordedNarrativeInput>,
    /// How far the agency's and the narrative's journals, the chooser's log, the promotion log and the kernel's
    /// decision records have been recorded.
    agency_cursor: u64,
    narrative_cursor: u64,
    chooser_seen: usize,
    promotion_seen: usize,
    provider_seen: usize,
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

/// An event as a recording keeps it: who, what, when and from what, and the hash of its content. The world's events
/// are hashed whole. The agency's and the narrative's are hashed without their id, sequence and cause ids: an engine
/// whose journal is not in its checkpoint numbers its events afresh after a load, and the same event is the same.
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

fn error_value(e: &NexusError) -> Value {
    Value::map([("code", e.code.as_str().into()), ("message", e.message.as_str().into())])
}

impl Recorder {
    /// A host input, as it was given and as it was answered.
    fn input(&mut self, call: &str, args: Value, result: &Result<Value>) {
        match call {
            // A new chooser, and new promotion answers, start a log of their own.
            "set_decision_point" => self.chooser_seen = 0,
            "set_promotion_callback" | "set_promotion_rules" | "clear_promotion_callback" => self.promotion_seen = 0,
            "narrative_input" if result.is_ok() => self.narrative_inputs.push(RecordedNarrativeInput {
                operation_id: args.get("operation_id").and_then(Value::as_str).unwrap_or_default().to_string(),
                input_type: args.get("input_type").and_then(Value::as_str).unwrap_or_default().to_string(),
                payload: args.get("payload").cloned().unwrap_or(Value::Null),
            }),
            _ => {}
        }
        let mut m: BTreeMap<String, Value> = BTreeMap::from([("kind".into(), "input".into()), ("call".into(), call.into()), ("args".into(), args), ("ok".into(), result.is_ok().into())]);
        match result {
            Ok(v) => m.insert("result".into(), v.clone()),
            Err(e) => m.insert("error".into(), error_value(e)),
        };
        self.entries.push(Value::Map(m));
    }

    /// The recording as data. `session` supplies what the session itself knows of the run.
    pub(super) fn to_value(&self, session: &Session) -> Value {
        let recording = Recording { session_id: session.session_id.clone(), content_versions: session.content_hashes.clone(), ticks: self.ticks.clone(), decisions: Vec::new() };
        Value::map([
            ("format", RECORDING_FORMAT.into()),
            ("version", 1.into()),
            ("seed", (session.seed as i64).into()),
            ("graphs", Value::List(session.graphs.iter().map(|g| g.as_str().into()).collect())),
            ("export_hash", session.export_hash.as_str().into()),
            ("features", Value::List(features().into_iter().map(Value::from).collect())),
            ("start", self.start.clone()),
            ("recording", recording.to_value()),
            ("entries", Value::List(self.entries.clone())),
        ])
    }

    /// The recorder of a session loaded from a save that carried its record. The journals of the loaded session are
    /// recorded from where they stand now, and the logs of the host's answers start afresh with the session.
    pub(super) fn from_value(v: &Value, session: &Session) -> Result<Recorder> {
        check_format(v)?;
        let recording = Recording::from_value(field(v, "recording")?)?;
        Ok(Recorder {
            start: field(v, "start")?.clone(),
            ticks: recording.ticks,
            entries: items(v, "entries").to_vec(),
            narrative_inputs: Vec::new(),
            agency_cursor: session.journal_head("agency"),
            narrative_cursor: session.journal_head("narrative"),
            chooser_seen: 0,
            promotion_seen: 0,
            provider_seen: 0,
        })
    }
}

fn check_format(v: &Value) -> Result<()> {
    if v.get("format").and_then(Value::as_str) != Some(RECORDING_FORMAT) {
        return Err(invalid(format!("not a {RECORDING_FORMAT}")));
    }
    if v.get("version").and_then(Value::as_int) != Some(1) {
        return Err(NexusError::new(ErrorCode::IncompatibleVersion, format!("a {RECORDING_FORMAT} of version 1 is read here")));
    }
    Ok(())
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

impl Session {
    /// A call the host makes on the session, recorded when the session is recording: its arguments and its result,
    /// in the order of the run. A call made inside another (a command the step hands the world when its tick is
    /// due) is that call's own doing and is not recorded as the host's.
    pub(super) fn rec_input(&mut self, call: &str, args: impl FnOnce() -> Value, f: impl FnOnce(&mut Self) -> Result<Value>) -> Result<Value> {
        let recording = self.recorder.is_some() && self.rec_depth == 0;
        let args = if recording { args() } else { Value::Null };
        self.rec_depth += 1;
        let r = f(self);
        self.rec_depth -= 1;
        if recording {
            if let Some(rec) = self.recorder.as_mut() {
                rec.input(call, args, &r);
            }
        }
        r
    }

    /// The canonical state hash of each component: the world, the agency and the narrative where present, and the
    /// coordinator's own record.
    fn component_hashes(&self) -> BTreeMap<String, String> {
        let mut m: BTreeMap<String, String> = self.state_hashes().as_map().map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|h| (k.clone(), h.to_string()))).collect()).unwrap_or_default();
        if let Some(h) = self.composition.checkpoint().get("state_hash").and_then(Value::as_str) {
            m.insert("coordinator".into(), h.to_string());
        }
        m
    }

    /// The events of a component's journal after `cursor`, as data.
    fn journal_after(&self, target: &str, cursor: u64) -> Vec<Value> {
        self.provider_events(target, cursor, 1_000_000).ok().and_then(|p| p.get("events").and_then(Value::as_list).map(|l| l.to_vec())).unwrap_or_default().into_iter().filter(|e| e.get("sequence").and_then(Value::as_int).map_or(false, |s| s as u64 > cursor)).collect()
    }

    /// The sequence of the last event in a component's journal (0: none, or no such component).
    fn journal_head(&self, target: &str) -> u64 {
        self.journal_after(target, 0).iter().filter_map(|e| e.get("sequence").and_then(Value::as_int)).max().unwrap_or(0).max(0) as u64
    }

    /// The host's answers given since they were last taken: the chooser's (`{request_hash, kind, agent_id, answer}`),
    /// the promotion callback's (`{question_hash, event_id, answer}`) and the decision providers' (ANIMUS's records).
    fn take_host_answers(&self, seen: (usize, usize, usize)) -> (Value, (usize, usize, usize)) {
        #[allow(unused_mut)]
        let (mut chooser, mut promotion, mut providers): (Vec<Value>, Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new(), Vec::new());
        #[allow(unused_mut)]
        let mut now = seen;
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            let log = a.decisions.borrow();
            for entry in log.iter().skip(seen.0) {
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
            now.0 = log.len();
            if let Some(p) = &a.promotion {
                let asked = p.asked.borrow();
                for q in asked.iter().skip(seen.1).filter(|q| q.get("answer").is_some()) {
                    promotion.push(Value::map([
                        ("question_hash", promotion_question_hash(q).into()),
                        ("event_id", q.get("event").and_then(|e| e.get("event_id")).cloned().unwrap_or(Value::Null)),
                        ("answer", q.get("answer").cloned().unwrap_or(Value::Null)),
                    ]));
                }
                now.1 = asked.len();
            }
            let records = a.kernel.decision_records();
            providers.extend(records.iter().skip(seen.2).map(animus::decision::DecisionRecord::to_value));
            now.2 = records.len();
        }
        (Value::map([("chooser", Value::List(chooser)), ("promotion", Value::List(promotion)), ("providers", Value::List(providers))]), now)
    }

    /// One tick of the record, as the session can tell it once the tick has committed: NEXUS's tick record, the
    /// events each journal gained, and the host's answers given inside the tick.
    fn tick_entry(&self, caller: &str, target: Tick, budget: usize, report: &TickReport, value: &Value, cursors: (u64, u64), seen: (usize, usize, usize), narrative_inputs: Vec<RecordedNarrativeInput>) -> (TickRecord, Value, (u64, u64), (usize, usize, usize)) {
        #[cfg(feature = "animus")]
        let submitted_intents: Vec<RecordedIntent> = self.agency.as_ref().map(|a| a.last_intents.iter().map(RecordedIntent::from_intent).collect()).unwrap_or_default();
        #[cfg(not(feature = "animus"))]
        let submitted_intents: Vec<RecordedIntent> = Vec::new();
        let component_hashes = self.component_hashes();
        let record = TickRecord {
            target_tick: target,
            budget,
            observer: self.observer.clone(),
            submitted_intents,
            submitted_receipts: report.submitted_receipts.clone(),
            delivered_event_ids: report.world_events.iter().map(|e| e.event_id.clone()).collect(),
            final_receipts: report.final_receipts.clone(),
            routed_requests: report.routed_requests.clone(),
            narrative_inputs,
            world_frontier: report.world_frontier.clone(),
            component_hashes: component_hashes.clone(),
        };
        let (agency, narrative) = (self.journal_after("agency", cursors.0), self.journal_after("narrative", cursors.1));
        let head = |l: &[Value], was: u64| l.iter().filter_map(|e| e.get("sequence").and_then(Value::as_int)).max().map_or(was, |s| s.max(0) as u64);
        let cursors = (head(&agency, cursors.0), head(&narrative, cursors.1));
        let journals = Value::map([
            ("world", Value::List(report.world_events.iter().map(|e| event_summary(&e.to_value(), true)).collect())),
            ("agency", Value::List(agency.iter().map(|e| event_summary(e, false)).collect())),
            ("narrative", Value::List(narrative.iter().map(|e| event_summary(e, false)).collect())),
        ]);
        let (host_answers, seen) = self.take_host_answers(seen);
        let entry = Value::map([
            ("kind", "tick".into()),
            ("caller", caller.into()),
            ("target", target.into()),
            ("budget", (budget as i64).into()),
            ("error", Value::Null),
            ("ran", value.get("ran").cloned().unwrap_or(Value::Null)),
            ("journals", journals),
            ("host_answers", host_answers),
            ("host_receipts", value.get("host_receipts").cloned().unwrap_or(Value::List(Vec::new()))),
            ("composite_hash", json::hash(&Value::Map(component_hashes.iter().map(|(k, v)| (k.clone(), v.as_str().into())).collect())).into()),
        ]);
        (record, entry, cursors, seen)
    }

    /// A tick that committed goes into the record.
    pub(super) fn record_tick(&mut self, caller: &str, target: Tick, budget: usize, report: &TickReport, value: &Value) {
        let Some(rec) = self.recorder.as_mut() else { return };
        let narrative_inputs = std::mem::take(&mut rec.narrative_inputs);
        let (cursors, seen) = ((rec.agency_cursor, rec.narrative_cursor), (rec.chooser_seen, rec.promotion_seen, rec.provider_seen));
        let (record, mut entry, cursors, seen) = self.tick_entry(caller, target, budget, report, value, cursors, seen, narrative_inputs);
        let rec = self.recorder.as_mut().expect("recording");
        if let Value::Map(m) = &mut entry {
            m.insert("tick".into(), (rec.ticks.len() as i64).into());
        }
        (rec.agency_cursor, rec.narrative_cursor) = cursors;
        (rec.chooser_seen, rec.promotion_seen, rec.provider_seen) = seen;
        rec.ticks.push(record);
        rec.entries.push(entry);
    }

    /// A tick that failed is in the record too: it is part of the order of the run, and a replay must fail the same.
    pub(super) fn record_failed_tick(&mut self, caller: &str, target: Tick, budget: usize, e: &NexusError) {
        if let Some(rec) = self.recorder.as_mut() {
            rec.entries.push(Value::map([("kind", "tick".into()), ("caller", caller.into()), ("target", target.into()), ("budget", (budget as i64).into()), ("tick", Value::Null), ("error", error_value(e))]));
        }
    }

    /// What the host has set up that a save does not carry, for a replay to set up again.
    fn recording_setup(&self) -> Value {
        #[cfg(feature = "animus")]
        if let Some(a) = &self.agency {
            let p = a.promotion.as_ref();
            return Value::map([
                ("promotion_rules", Value::List(p.map(|p| p.declared.clone()).unwrap_or_default())),
                ("promoted_by", Value::Map(p.map(|p| p.promoted_by.iter().map(|(k, l)| (k.clone(), Value::List(l.iter().map(|a| a.as_str().into()).collect()))).collect()).unwrap_or_default())),
                ("promotion_callback", p.map_or(false, |p| p.answer.is_some()).into()),
                ("promotion_event_types", Value::List(p.map(|p| p.event_types.iter().map(|t| t.as_str().into()).collect()).unwrap_or_default())),
                ("chooser", self.host_chooser.into()),
            ]);
        }
        Value::map([("promotion_rules", Value::List(Vec::new())), ("promoted_by", Value::Map(BTreeMap::new())), ("promotion_callback", false.into()), ("promotion_event_types", Value::List(Vec::new())), ("chooser", false.into())])
    }

    /// Starts recording the run from here (NEXUS §19): the session is saved as the record's starting frontier, and
    /// from now on every call the host makes and every tick go into the record. A session already recording starts
    /// a new record. Returns `{format, version, tick}`.
    pub fn start_recording(&mut self) -> Result<Value> {
        self.recorder = None;
        let save = self.save()?;
        let hashes = self.component_hashes();
        let start = Value::map([
            ("tick", self.tick().into()),
            ("hashes", Value::Map(hashes.into_iter().map(|(k, v)| (k, v.into())).collect())),
            ("save", save),
            ("setup", self.recording_setup()),
        ]);
        let seen = self.take_host_answers((0, 0, 0)).1;
        self.recorder = Some(Recorder {
            start,
            ticks: Vec::new(),
            entries: Vec::new(),
            narrative_inputs: Vec::new(),
            agency_cursor: self.journal_head("agency"),
            narrative_cursor: self.journal_head("narrative"),
            chooser_seen: seen.0,
            promotion_seen: seen.1,
            provider_seen: seen.2,
        });
        Ok(Value::map([("format", RECORDING_FORMAT.into()), ("version", 1.into()), ("tick", self.tick().into())]))
    }

    /// Stops recording. The record made so far is dropped: export it first.
    pub fn stop_recording(&mut self) -> Result<Value> {
        let was = self.recorder.take();
        Ok(Value::map([("recording", was.is_some().into()), ("ticks", was.map_or(0, |r| r.ticks.len() as i64).into())]))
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

    /// A recorded host input, given to a replaying session as the host gave it. The host's own code (a chooser, a
    /// promotion callback, a decision provider) is not there: what it answered is given from the record.
    fn replay_input(&mut self, call: &str, args: &Value, answers: &Rc<RefCell<Answers>>, records: &BTreeMap<String, Vec<Value>>) -> Result<Value> {
        let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
        let int = |k: &str| args.get(k).and_then(Value::as_int).unwrap_or(0);
        let strings = |k: &str| -> Vec<String> { items(args, k).iter().filter_map(Value::as_str).map(str::to_string).collect() };
        let command = args.get("command").cloned().unwrap_or(Value::Null);
        let _ = (answers, records);
        match call {
            "submit" => self.submit(&command),
            "submit_at" => self.submit_at(int("tick"), &command),
            "report_outcome" => self.report_outcome_measured(text("id"), args.get("ok").and_then(Value::as_bool).unwrap_or(false), text("code"), args.get("measures").cloned().unwrap_or(Value::Null)),
            "report_outcome_as" => self.report_outcome_as(text("id"), text("executor"), int("epoch").max(0) as u64, args.get("ok").and_then(Value::as_bool).unwrap_or(false), text("code"), args.get("measures").cloned().unwrap_or(Value::Null)),
            "narrative_input" => self.narrative_input(text("operation_id"), text("input_type"), args.get("payload").cloned().unwrap_or(Value::Null)),
            "claim" => self.claim(text("actor"), text("executor")),
            "release" => self.release(text("actor")),
            "contract_cohort" => self.contract_cohort(args.get("request").unwrap_or(&Value::Null)),
            "expand_cohort" => self.expand_cohort(args.get("request").unwrap_or(&Value::Null)),
            "set_action_route" => self.set_action_route(text("route")),
            "set_schedule" => self.set_schedule(text("part"), int("every_n_ticks").max(0) as u64, int("offset")),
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
    /// frontier, event, and input"; I-18: "Same inputs produce matching component hashes"). A fresh session is opened
    /// from the export in `dir` and the recording's starting save (`host_world`: the host's own world, where the
    /// recording was made over one), and driven by the record alone: each input is given again, each tick is stepped
    /// with its recorded caller, target and budget, and every answer the host's own code gave in the run is given
    /// from the record. After each tick the component hashes, the journals and the receipts are compared with the
    /// record's.
    ///
    /// Returns `{identical, ticks, inputs, host_answers: {chooser, promotion, providers}, final: {tick, hashes},
    /// divergence}`. `ticks` and `inputs` count the entries of the record that replayed as recorded (a tick that
    /// failed in the run and fails the same way again is one); `host_answers` counts the chooser's and the promotion
    /// callback's recorded answers given again, and the providers' recorded decisions the replay answered from.
    /// `divergence` is null, or NEXUS's `DivergenceReport` for the first place the replay did not go as recorded
    /// (`tick`, `component`, `expected`, `actual`, `first_differing_event`, `first_differing_receipt`) with the
    /// `entry` of the record it is at, the `frontier` recorded and replayed, the differing `event` as each side has
    /// it, and the `input` that event came from. `component` is `world`, `agency`, `narrative` or `coordinator` (the
    /// component whose canonical hash differs, looked for in that order; a request the replay made of the host that
    /// the record does not hold at that place is the agency's), `events` or `receipts` (the hashes agree and a
    /// journal or a receipt does not), `schedule` (other parts took part), `clock` (the tick failed, or committed,
    /// where the record says otherwise) or `input` (a host call was answered otherwise). A recording of another
    /// export is refused.
    pub fn replay_recording(dir: &str, world_id: &str, recording: &Value, host_world: Option<Box<dyn HostWorld>>) -> Result<Value> {
        check_format(recording)?;
        let start = field(recording, "start")?;
        let ticks = Recording::from_value(field(recording, "recording")?)?.ticks;
        let entries = items(recording, "entries");
        // Every decision a provider gave in the run, by the provider's name.
        let mut records: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for r in entries.iter().flat_map(|e| items(e.get("host_answers").unwrap_or(&Value::Null), "providers")) {
            records.entry(r.get("provider").and_then(Value::as_str).unwrap_or_default().to_string()).or_default().push(r.clone());
        }
        let provider_answers = records.values().map(Vec::len).sum::<usize>();
        let (mut s, _) = Session::load_with(dir, world_id, field(start, "save")?, host_world, false, Some(&records))?;
        if recording.get("export_hash").and_then(Value::as_str) != Some(s.export_hash.as_str()) {
            return Err(NexusError::new(ErrorCode::IncompatibleVersion, "EXPORT_CHANGED: the recording was made with another export"));
        }
        s.recorder = None;
        let answers: Rc<RefCell<Answers>> = Default::default();
        s.replay_setup(field(start, "setup")?, &answers)?;

        let mut replayed = (0usize, 0usize);
        let mut divergence: Option<Value> = None;
        // The starting frontier itself: the components as the record says they stood.
        let at_start = s.component_hashes();
        for c in COMPONENTS {
            if let (Some(expected), Some(actual)) = (start.get("hashes").and_then(|h| h.get(c)).and_then(Value::as_str), at_start.get(c)) {
                if expected != actual && divergence.is_none() {
                    let d = DivergenceReport { tick: s.tick(), component: c.into(), expected: expected.into(), actual: actual.clone(), first_differing_event: None, first_differing_receipt: None };
                    divergence = Some(divergence_value(&d, None, None, None, None, Value::Null));
                }
            }
        }
        let mut cursors = (s.journal_head("agency"), s.journal_head("narrative"));
        for (index, entry) in entries.iter().enumerate() {
            if divergence.is_some() {
                break;
            }
            match entry.get("kind").and_then(Value::as_str) {
                Some("input") => {
                    let call = entry.get("call").and_then(Value::as_str).unwrap_or_default();
                    let result = s.replay_input(call, entry.get("args").unwrap_or(&Value::Null), &answers, &records);
                    let recorded_ok = entry.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    let digest = |ok: bool, v: Option<&Value>, e: Option<&Value>| if ok { format!("ok {}", json::hash(v.unwrap_or(&Value::Null))) } else { format!("error {}", e.and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("")) };
                    let expected = digest(recorded_ok, entry.get("result"), entry.get("error"));
                    let actual = match &result {
                        Ok(v) => digest(true, Some(v), None),
                        Err(e) => digest(false, None, Some(&error_value(e))),
                    };
                    if expected != actual {
                        let d = DivergenceReport { tick: s.tick(), component: "input".into(), expected, actual, first_differing_event: None, first_differing_receipt: None };
                        divergence = Some(divergence_value(&d, Some(index), None, None, None, input_ref(entries, index)));
                    } else {
                        replayed.1 += 1;
                    }
                }
                Some("tick") => {
                    let host = entry.get("host_answers").unwrap_or(&Value::Null);
                    {
                        let mut a = answers.borrow_mut();
                        a.chooser.extend(items(host, "chooser").iter().map(|c| (c.get("request_hash").and_then(Value::as_str).unwrap_or_default().to_string(), c.get("answer").and_then(Value::as_int).unwrap_or(-1))));
                        a.promotion.extend(items(host, "promotion").iter().map(|p| (p.get("question_hash").and_then(Value::as_str).unwrap_or_default().to_string(), p.get("answer").cloned().unwrap_or(Value::Null))));
                    }
                    let caller = entry.get("caller").and_then(Value::as_str).unwrap_or_default().to_string();
                    let target = entry.get("target").and_then(Value::as_int).unwrap_or(0);
                    let budget = entry.get("budget").and_then(Value::as_int).unwrap_or(0).max(0) as usize;
                    let recorded = entry.get("tick").and_then(Value::as_int).and_then(|i| ticks.get(i as usize));
                    let recorded_error = entry.get("error").and_then(|e| e.get("code")).and_then(Value::as_str);
                    // The step, with the report the session's own record of it is made from.
                    s.rec_depth += 1;
                    let stepped = s.step_tick_replayed(&caller, target, budget, cursors);
                    s.rec_depth -= 1;
                    let outcome: Option<(DivergenceReport, Option<Frontier>, Option<Frontier>, Option<Value>)> = match (stepped, recorded) {
                        // The tick failed as it failed in the run.
                        (Err(e), None) if recorded_error == Some(e.code.as_str()) => None,
                        (Err(e), _) => Some((DivergenceReport { tick: target, component: "clock".into(), expected: recorded_error.unwrap_or("committed").into(), actual: e.code.as_str().into(), first_differing_event: None, first_differing_receipt: None }, None, None, None)),
                        (Ok(_), None) => Some((DivergenceReport { tick: target, component: "clock".into(), expected: recorded_error.unwrap_or("no record").into(), actual: "committed".into(), first_differing_event: None, first_differing_receipt: None }, None, None, None)),
                        (Ok((actual, actual_entry, next)), Some(expected)) => {
                            cursors = next;
                            let mismatch = answers.borrow_mut().mismatch.take();
                            match mismatch {
                                // The replay asked the host something the record does not hold at that place.
                                Some((what, e, a)) => Some((DivergenceReport { tick: target, component: "agency".into(), expected: format!("{what} {e}"), actual: format!("{what} {a}"), first_differing_event: None, first_differing_receipt: None }, expected.world_frontier.clone(), actual.world_frontier.clone(), None)),
                                None => compare_ticks(expected, entry, &actual, &actual_entry).map(|(d, event)| (d, expected.world_frontier.clone(), actual.world_frontier.clone(), event)),
                            }
                        }
                    };
                    match outcome {
                        Some((d, expected, actual, event)) => {
                            let input = event.as_ref().map_or(Value::Null, |ev| input_for_event(entries, index, ev));
                            divergence = Some(divergence_value(&d, Some(index), expected, actual, event, input));
                        }
                        None => replayed.0 += 1,
                    }
                }
                other => return Err(invalid(format!("a session recording's entry is an input or a tick, not {other:?}"))),
            }
        }
        let given = answers.borrow().given;
        Ok(Value::map([
            ("identical", divergence.is_none().into()),
            ("ticks", (replayed.0 as i64).into()),
            ("inputs", (replayed.1 as i64).into()),
            ("host_answers", Value::map([("chooser", (given.0 as i64).into()), ("promotion", (given.1 as i64).into()), ("providers", (provider_answers as i64).into())])),
            ("final", Value::map([("tick", s.tick().into()), ("hashes", s.state_hashes())])),
            ("divergence", divergence.unwrap_or(Value::Null)),
        ]))
    }

    /// One tick of a replay: the step, and the record the session would have made of it.
    fn step_tick_replayed(&mut self, caller: &str, target: Tick, budget: usize, cursors: (u64, u64)) -> Result<(TickRecord, Value, (u64, u64))> {
        // The replaying session records into a recorder of its own for the length of the step, so that the tick's
        // record is made by the same code at the same point as the original's.
        self.recorder = Some(Recorder { start: Value::Null, ticks: Vec::new(), entries: Vec::new(), narrative_inputs: Vec::new(), agency_cursor: cursors.0, narrative_cursor: cursors.1, chooser_seen: usize::MAX, promotion_seen: usize::MAX, provider_seen: usize::MAX });
        let r = self.step_tick_inner(caller, target, budget);
        let rec = self.recorder.take().expect("the replay's own recorder");
        r?;
        let (record, entry) = (rec.ticks.into_iter().next(), rec.entries.into_iter().next());
        match (record, entry) {
            (Some(record), Some(entry)) => Ok((record, entry, (rec.agency_cursor, rec.narrative_cursor))),
            _ => Err(NexusError::new(ErrorCode::Internal, "a committed tick left no record")),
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
                p.promoted_by = setup.get("promoted_by").and_then(Value::as_map).map(|m| m.iter().map(|(k, l)| (k.clone(), l.as_list().unwrap_or(&[]).iter().filter_map(Value::as_str).map(str::to_string).collect())).collect()).unwrap_or_default();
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
    /// transition"). No session is opened and neither recording is changed. `a` is `expected`, `b` is `actual`.
    ///
    /// Returns `{identical, compared_ticks, ticks: {expected, actual}, first_differing_input, divergence, first}`:
    ///
    /// - `first_differing_input`: null, or the first input one run was given and the other was not: `{kind, ...,
    ///   expected, actual}` with `kind` `seed`, `content` (the export or a component's content version), `call` (a
    ///   host call: its `call`, the `entry` of each record and the `tick` it preceded, the arguments of each),
    ///   `schedule` (the target or the caller of a tick), `budget` (a tick's work budget), or `chooser`, `promotion`
    ///   or `provider` (an answer the host's code gave inside a tick);
    /// - `divergence`: null, or the first differing state transition as NEXUS's `DivergenceReport` (the `tick` and
    ///   the `component` whose canonical hash first differs, or whose journal or receipts do, with both sides), with
    ///   the `frontier` of each run there and the first differing causal `event` of that tick as each run recorded
    ///   it (`{component, expected, actual}`: id, type, actor, correlation, causes and content hash);
    /// - `first`: `input` when the differing input precedes the divergence, `state` when the state differs first,
    ///   null when nothing differs. The ticks both recordings hold are compared; `ticks` tells how many each holds.
    pub fn compare_recordings(a: &Value, b: &Value) -> Result<Value> {
        check_format(a)?;
        check_format(b)?;
        let (ra, rb) = (Recording::from_value(field(a, "recording")?)?, Recording::from_value(field(b, "recording")?)?);
        let (ea, eb) = (items(a, "entries"), items(b, "entries"));
        // Each recording as its ticks in order, each with the host inputs given before it.
        type Step<'x> = (Vec<(usize, &'x Value)>, usize, &'x Value);
        fn steps<'x>(entries: &'x [Value]) -> (Vec<Step<'x>>, Vec<(usize, &'x Value)>) {
            let (mut out, mut pending) = (Vec::new(), Vec::new());
            for (i, e) in entries.iter().enumerate() {
                match e.get("kind").and_then(Value::as_str) {
                    Some("tick") => out.push((std::mem::take(&mut pending), i, e)),
                    _ => pending.push((i, e)),
                }
            }
            (out, pending)
        }
        let ((sa, _), (sb, _)) = (steps(ea), steps(eb));
        let compared = sa.len().min(sb.len());

        let mut input: Option<Value> = None;
        let differ = |kind: &str, tick: Tick, expected: Value, actual: Value, more: Vec<(&str, Value)>| {
            let mut m: BTreeMap<String, Value> = BTreeMap::from([("kind".into(), kind.into()), ("tick".into(), tick.into()), ("expected".into(), expected), ("actual".into(), actual)]);
            m.extend(more.into_iter().map(|(k, v)| (k.to_string(), v)));
            Value::Map(m)
        };
        let start_tick = |r: &Value| r.get("start").and_then(|s| s.get("tick")).and_then(Value::as_int).unwrap_or(0);
        // What was run.
        if a.get("seed") != b.get("seed") {
            input = Some(differ("seed", start_tick(a), a.get("seed").cloned().unwrap_or(Value::Null), b.get("seed").cloned().unwrap_or(Value::Null), Vec::new()));
        } else if a.get("export_hash") != b.get("export_hash") || ra.content_versions != rb.content_versions || a.get("graphs") != b.get("graphs") {
            let versions = |r: &Recording, v: &Value| Value::map([("export_hash", v.get("export_hash").cloned().unwrap_or(Value::Null)), ("graphs", v.get("graphs").cloned().unwrap_or(Value::Null)), ("content_versions", Value::Map(r.content_versions.iter().map(|(k, h)| (k.clone(), h.as_str().into())).collect()))]);
            input = Some(differ("content", start_tick(a), versions(&ra, a), versions(&rb, b), Vec::new()));
        } else if a.get("start").and_then(|s| s.get("setup")) != b.get("start").and_then(|s| s.get("setup")) {
            input = Some(differ("setup", start_tick(a), a.get("start").and_then(|s| s.get("setup")).cloned().unwrap_or(Value::Null), b.get("start").and_then(|s| s.get("setup")).cloned().unwrap_or(Value::Null), Vec::new()));
        }
        // The first differing state: the starting frontier, then tick by tick.
        let mut divergence: Option<Value> = None;
        for c in COMPONENTS {
            let h = |r: &Value| r.get("start").and_then(|s| s.get("hashes")).and_then(|h| h.get(c)).and_then(Value::as_str).map(str::to_string);
            if let (Some(x), Some(y)) = (h(a), h(b)) {
                if x != y && divergence.is_none() {
                    let d = DivergenceReport { tick: start_tick(a), component: c.into(), expected: x, actual: y, first_differing_event: None, first_differing_receipt: None };
                    divergence = Some(divergence_value(&d, None, None, None, None, Value::Null));
                }
            }
        }
        for k in 0..compared {
            let ((ia, xa, ta), (ib, _, tb)) = (&sa[k], &sb[k]);
            let target = ta.get("target").and_then(Value::as_int).unwrap_or(0);
            if input.is_none() {
                // The host's calls before this tick, in order.
                for n in 0..ia.len().max(ib.len()) {
                    let (x, y) = (ia.get(n), ib.get(n));
                    let same = match (x, y) {
                        (Some((_, x)), Some((_, y))) => x.get("call") == y.get("call") && x.get("args") == y.get("args"),
                        _ => false,
                    };
                    if !same {
                        let call = x.or(y).and_then(|(_, e)| e.get("call")).cloned().unwrap_or(Value::Null);
                        let args = |e: Option<&(usize, &Value)>| e.and_then(|(_, e)| e.get("args")).cloned().unwrap_or(Value::Null);
                        let at = |e: Option<&(usize, &Value)>| e.map_or(Value::Null, |(i, _)| (*i as i64).into());
                        input = Some(differ("call", target, args(x), args(y), vec![("call", call), ("entry", at(x.or(y))), ("entry_actual", at(y))]));
                        break;
                    }
                }
            }
            if input.is_none() {
                let (other_target, pick) = (tb.get("target").and_then(Value::as_int).unwrap_or(0), |e: &Value, k: &str| e.get(k).cloned().unwrap_or(Value::Null));
                if target != other_target || ta.get("caller") != tb.get("caller") {
                    input = Some(differ("schedule", target, Value::map([("target", target.into()), ("caller", pick(ta, "caller"))]), Value::map([("target", other_target.into()), ("caller", pick(tb, "caller"))]), Vec::new()));
                } else if ta.get("budget") != tb.get("budget") {
                    input = Some(differ("budget", target, pick(ta, "budget"), pick(tb, "budget"), Vec::new()));
                } else {
                    for kind in ["chooser", "promotion", "providers"] {
                        let (la, lb) = (items(ta.get("host_answers").unwrap_or(&Value::Null), kind), items(tb.get("host_answers").unwrap_or(&Value::Null), kind));
                        if let Some(n) = (0..la.len().max(lb.len())).find(|n| la.get(*n) != lb.get(*n)) {
                            let name = if kind == "providers" { "provider" } else { kind };
                            input = Some(differ(name, target, la.get(n).cloned().unwrap_or(Value::Null), lb.get(n).cloned().unwrap_or(Value::Null), vec![("index", (n as i64).into())]));
                            break;
                        }
                    }
                }
            }
            if divergence.is_none() {
                let tick_of = |e: &Value, r: &'_ Recording| e.get("tick").and_then(Value::as_int).and_then(|i| r.ticks.get(i as usize).cloned());
                match (tick_of(ta, &ra), tick_of(tb, &rb)) {
                    (Some(x), Some(y)) => {
                        if let Some((d, event)) = compare_ticks(&x, ta, &y, tb) {
                            let cause = event.as_ref().map_or(Value::Null, |ev| input_for_event(ea, *xa, ev));
                            divergence = Some(divergence_value(&d, Some(*xa), x.world_frontier.clone(), y.world_frontier.clone(), event, cause));
                        }
                    }
                    (x, y) => {
                        let code = |e: &Value, t: &Option<TickRecord>| if t.is_some() { "committed".to_string() } else { e.get("error").and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("failed").to_string() };
                        let (cx, cy) = (code(ta, &x), code(tb, &y));
                        if cx != cy {
                            let d = DivergenceReport { tick: target, component: "clock".into(), expected: cx, actual: cy, first_differing_event: None, first_differing_receipt: None };
                            divergence = Some(divergence_value(&d, Some(*xa), None, None, None, Value::Null));
                        }
                    }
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

/// The first place two ticks differ, `expected` against `actual` (each a tick record with its entry of the record):
/// a component's canonical hash, in the order world, agency, narrative, coordinator; else a journal's events
/// (component `events`); else a receipt (`receipts`); else which parts took part (`schedule`). With it, the first event of the tick that the two do not share, from the differing component's journal
/// where it has one that differs, else from the first journal that does: `{component, expected, actual}`.
fn compare_ticks(expected: &TickRecord, expected_entry: &Value, actual: &TickRecord, actual_entry: &Value) -> Option<(DivergenceReport, Option<Value>)> {
    let journal = |e: &Value, c: &str| -> Vec<Value> { e.get("journals").and_then(|j| j.get(c)).and_then(Value::as_list).map(|l| l.to_vec()).unwrap_or_default() };
    // The world's events are compared whole (id and content); the others by content.
    let same = |c: &str, x: &Value, y: &Value| x.get("hash") == y.get("hash") && (c != "world" || x.get("event_id") == y.get("event_id"));
    let first_event = |c: &str| -> Option<Value> {
        let (x, y) = (journal(expected_entry, c), journal(actual_entry, c));
        (0..x.len().max(y.len())).find(|i| !matches!((x.get(*i), y.get(*i)), (Some(a), Some(b)) if same(c, a, b))).map(|i| Value::map([("component", c.into()), ("expected", x.get(i).cloned().unwrap_or(Value::Null)), ("actual", y.get(i).cloned().unwrap_or(Value::Null))]))
    };
    let event_in = |component: &str| -> Option<Value> { std::iter::once(component).filter(|c| JOURNALS.contains(c)).chain(JOURNALS).find_map(first_event) };
    let event_id = |event: &Option<Value>| event.as_ref().and_then(|e| e.get("expected").filter(|x| **x != Value::Null).or_else(|| e.get("actual")).and_then(|x| x.get("event_id")).and_then(Value::as_str).map(str::to_string));
    let receipts = |x: &[Receipt], y: &[Receipt]| (0..x.len().max(y.len())).find(|i| x.get(*i) != y.get(*i)).and_then(|i| x.get(i).or(y.get(i)).map(|r| r.operation_id.clone()));
    let host = |e: &Value| -> Vec<Value> { e.get("host_receipts").and_then(Value::as_list).map(|l| l.to_vec()).unwrap_or_default() };
    let first_receipt = || {
        receipts(&expected.submitted_receipts, &actual.submitted_receipts).or_else(|| receipts(&expected.final_receipts, &actual.final_receipts)).or_else(|| {
            let (x, y) = (host(expected_entry), host(actual_entry));
            (0..x.len().max(y.len())).find(|i| x.get(*i) != y.get(*i)).and_then(|i| x.get(i).or(y.get(i)).and_then(|r| r.get("operation_id")).and_then(Value::as_str).map(str::to_string))
        })
    };
    for c in COMPONENTS {
        if let (Some(x), Some(y)) = (expected.component_hashes.get(c), actual.component_hashes.get(c)) {
            if x != y {
                let event = event_in(c);
                return Some((DivergenceReport { tick: expected.target_tick, component: c.into(), expected: x.clone(), actual: y.clone(), first_differing_event: event_id(&event), first_differing_receipt: first_receipt() }, event));
            }
        }
    }
    // The hashes agree: the journals and the receipts must too.
    if let Some(event) = JOURNALS.iter().find_map(|c| first_event(c)) {
        let side = |k: &str| event.get(k).and_then(|x| x.get("hash")).and_then(Value::as_str).unwrap_or("no event").to_string();
        return Some((DivergenceReport { tick: expected.target_tick, component: "events".into(), expected: side("expected"), actual: side("actual"), first_differing_event: event_id(&Some(event.clone())), first_differing_receipt: first_receipt() }, Some(event)));
    }
    if let Some(op) = first_receipt() {
        // Each side's receipts of the tick, as one hash: the submitted, the final and the host's.
        let all = |t: &TickRecord, e: &Value| json::hash(&Value::List(t.submitted_receipts.iter().chain(&t.final_receipts).map(Receipt::to_value).chain(host(e)).collect()));
        return Some((DivergenceReport { tick: expected.target_tick, component: "receipts".into(), expected: all(expected, expected_entry), actual: all(actual, actual_entry), first_differing_event: None, first_differing_receipt: Some(op) }, None));
    }
    // And the scheduling order: which parts took part in the tick, what each was shown and what woke it.
    let ran = |e: &Value| e.get("ran").map_or(String::new(), json::encode);
    if ran(expected_entry) != ran(actual_entry) {
        return Some((DivergenceReport { tick: expected.target_tick, component: "schedule".into(), expected: ran(expected_entry), actual: ran(actual_entry), first_differing_event: None, first_differing_receipt: None }, None));
    }
    None
}

/// A divergence as data: NEXUS's report, with where in the record it is, the frontier of each side, the differing
/// event as each side has it, and the input that event came from.
fn divergence_value(d: &DivergenceReport, entry: Option<usize>, expected: Option<Frontier>, actual: Option<Frontier>, event: Option<Value>, input: Value) -> Value {
    let mut m = match d.to_value() {
        Value::Map(m) => m,
        _ => BTreeMap::new(),
    };
    m.insert("entry".into(), entry.map_or(Value::Null, |i| (i as i64).into()));
    m.insert("frontier".into(), Value::map([("expected", expected.as_ref().map_or(Value::Null, Frontier::to_value)), ("actual", actual.as_ref().map_or(Value::Null, Frontier::to_value))]));
    m.insert("event".into(), event.unwrap_or(Value::Null));
    m.insert("input".into(), input);
    Value::Map(m)
}

/// A reference to an input entry of a record: `{entry, call}`.
fn input_ref(entries: &[Value], index: usize) -> Value {
    Value::map([("entry", (index as i64).into()), ("call", entries.get(index).and_then(|e| e.get("call")).cloned().unwrap_or(Value::Null))])
}

/// The host input a differing event came from: the last input before `upto` whose command, or whose reported
/// outcome, carries the operation id the event is correlated with. Null where the event came from no host input.
fn input_for_event(entries: &[Value], upto: usize, event: &Value) -> Value {
    let correlation = |side: &str| event.get(side).and_then(|e| e.get("correlation_id")).and_then(Value::as_str).map(str::to_string);
    let Some(id) = correlation("expected").or_else(|| correlation("actual")) else { return Value::Null };
    let names = |e: &Value| {
        let args = e.get("args");
        let at = |v: Option<&Value>, k: &str| v.and_then(|v| v.get(k)).and_then(Value::as_str).map(str::to_string);
        [at(args.and_then(|a| a.get("command")), "id"), at(args.and_then(|a| a.get("command")), "intent"), at(args, "id"), at(e.get("result"), "id"), at(e.get("result"), "operation_id")].into_iter().flatten().any(|x| x == id)
    };
    entries.iter().enumerate().take(upto).rev().find(|(_, e)| e.get("kind").and_then(Value::as_str) == Some("input") && names(e)).map_or(Value::Null, |(i, _)| input_ref(entries, i))
}
