//! A save restores to the same frontier (NEXUS §18: "On restore, validate the complete manifest, restore all
//! components without executing decisions, reconcile pending operations, restore cursors and barriers, then enable
//! dispatch"), a tampered, foreign, incomplete or older-version save is refused with nothing restored (I-22), as is
//! one whose component is of another engine than its slot's or whose components do not stand at one frontier, the
//! week after a load is the uninterrupted week, and a stale execution lease commits nothing before a save or after a
//! load: not an outcome at the agency, not an operation at the world (NEXUS §9, §13; I-14). Run on the alife export (tests/fixtures/alife/dist); the
//! tests fail where it is absent.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

use blackaxiom_host::{HostWorld, Session};
use nexus::provider::{EventFilter, EventPage, ProjectionPage};
use nexus::{cap, json, Advance, Checkpoint, CoordinatedCheckpoint, Cursor, ErrorCode, Frontier, Intent, Observer, Provider, Receipt, Result, Revision, ServiceDescriptor, Status, Tick, Value};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const EXPORT: &str = "tests/fixtures/alife/dist";

/// The export folder. The other tests of this package return early where the fixture is absent; these fail.
fn export() -> String {
    let symbols = format!("{EXPORT}/alife.symbols.json");
    assert!(std::path::Path::new(&symbols).exists(), "the alife export is absent: {symbols}");
    EXPORT.to_string()
}

fn open(graphs: &[&str]) -> Session {
    let graphs: Vec<String> = graphs.iter().map(|g| g.to_string()).collect();
    Session::open(&export(), "alife", 1, None, &graphs).unwrap()
}

fn step(s: &mut Session) -> Value {
    let t = s.tick() + 1;
    s.step_tick(t, 1000).unwrap()
}

/// A brawl at the market, which the world commits in its next tick: it opens the hearing graph, whose host task
/// becomes a request outstanding at the host.
fn brawl(s: &mut Session) {
    s.submit(&json::parse(r#"{"type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:cal","record":"place:market"}}}"#).unwrap()).unwrap();
}

/// A session at tick 2 with the hearing graph open (its host task a request outstanding at the host), gil claimed
/// and holding an intent for the host, and a host command the world has taken and not yet answered.
fn at_the_frontier() -> Session {
    let mut s = open(&["example:hearing"]);
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s.claim("agent:gil", "host:view").unwrap();
    brawl(&mut s);
    step(&mut s);
    step(&mut s);
    let queued = s.submit(&json::parse(r#"{"id":"host:queued:1","type":"core:set_attr","params":{"entity":"site:north","key":"note","value":"saved while queued"}}"#).unwrap()).unwrap();
    assert_eq!(queued.get("status").and_then(Value::as_str), Some("queued"), "the world takes the command and answers it in its next tick: {queued:?}");
    assert_eq!(s.tick(), 3, "opened at tick 1 (the world's setup), then two ticks");
    s
}

fn hashes(s: &Session) -> BTreeMap<String, String> {
    s.state_hashes().as_map().unwrap().iter().map(|(k, v)| (k.into(), v.as_str().unwrap().to_string())).collect()
}

fn strs(v: &Value, key: &str) -> Vec<String> {
    v.get(key).and_then(Value::as_list).unwrap_or(&[]).iter().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

/// The block with `key` replaced.
fn with(block: &Value, key: &str, v: Value) -> Value {
    let Value::Map(m) = block else { unreachable!("a save block is a map: {block:?}") };
    let mut m = m.clone();
    m.insert(key.into(), v);
    Value::Map(m)
}

fn encode(cp: &CoordinatedCheckpoint) -> Value {
    cp.encode().into()
}

fn decode(block: &Value) -> CoordinatedCheckpoint {
    let expected: BTreeMap<String, String> = block.get("content_hashes").and_then(Value::as_map).unwrap().iter().map(|(k, v)| (k.into(), v.as_str().unwrap().to_string())).collect();
    CoordinatedCheckpoint::decode_and_verify(block.get("checkpoint").and_then(Value::as_str).unwrap(), &expected).unwrap()
}

fn refuse(r: Result<(Session, Value)>) -> nexus::NexusError {
    r.err().unwrap_or_else(|| panic!("the load was accepted"))
}


/// A host world for the tests: the contract's `Provider`, `Advance` and `Checkpoint` over nothing (no facts, no
/// events), counting how many times it is asked to restore. Its instance id sorts before the narrative's, so in
/// the instance-id order of the manifest it is restored before the last component.
struct CountingWorld {
    restores: Rc<Cell<u32>>,
    tick: Tick,
    payload: Value,
}

impl CountingWorld {
    fn boxed(restores: Rc<Cell<u32>>) -> Box<dyn HostWorld> {
        Box::new(CountingWorld { restores, tick: 0, payload: Value::Null })
    }
    fn frontier(&self) -> Frontier {
        Frontier { revision: Revision(format!("r{}", self.tick)), cursor: 0, tick: self.tick }
    }
}

impl Provider for CountingWorld {
    fn describe(&self) -> ServiceDescriptor {
        let mut d = ServiceDescriptor::new("host:world", "host_world", "0.1.0");
        d.capabilities = BTreeSet::from([cap::STATE_QUERY.into(), cap::HISTORY_READ.into(), cap::ACTION_SUBMIT.into(), cap::ACTION_STATUS.into(), cap::CHECKPOINT_EXPORT.into(), cap::CHECKPOINT_RESTORE.into()]);
        d
    }
    fn get_frontier(&self, _scope: &str) -> Result<Frontier> {
        Ok(self.frontier())
    }
    fn query_at(&self, _frontier: Option<&Frontier>, _query: &Value, _observer: &Observer) -> Result<ProjectionPage> {
        Ok(ProjectionPage { frontier: self.frontier(), items: Vec::new() })
    }
    fn read_events(&self, _scope: &str, after: Cursor, _through: Option<Cursor>, _filter: &EventFilter, _observer: &Observer, _limit: usize) -> Result<EventPage> {
        Ok(EventPage { events: Vec::new(), next_cursor: after, frontier: self.frontier() })
    }
    fn submit(&mut self, intent: &Intent) -> Result<Receipt> {
        Ok(Receipt::new(&intent.operation_id, Status::Completed))
    }
}

impl HostWorld for CountingWorld {}

impl Advance for CountingWorld {
    fn advance_to(&mut self, target: Tick, _budget: usize) -> Result<Frontier> {
        self.tick = target;
        Ok(self.frontier())
    }
}

impl Checkpoint for CountingWorld {
    fn state_hash(&self) -> String {
        json::hash(&self.export_checkpoint().expect("a host world exports its state"))
    }
    fn export_checkpoint(&self) -> Result<Value> {
        Ok(Value::map([("tick", self.tick.into()), ("payload", self.payload.clone())]))
    }
    fn restore_checkpoint(&mut self, checkpoint: &Value) -> Result<()> {
        self.restores.set(self.restores.get() + 1);
        self.tick = checkpoint.get("tick").and_then(Value::as_int).unwrap_or(0);
        self.payload = checkpoint.clone();
        Ok(())
    }
}

/// A save made with an open graph (the hearing, its host task outstanding), a queued intent (a host command the
/// world has taken and not answered) and a claim (gil, holding an intent for the host) loads to the same frontier:
/// the tick, the three state hashes, the narrative's requests, the held intents and the open intents are the saved
/// ones, and the next tick on both moves the world to the same hash (NEXUS §18: "restore all components"; I-17).
#[test]
fn a_save_with_an_open_graph_a_queued_intent_and_a_claim_loads_to_the_same_frontier() {
    let mut s = at_the_frontier();
    let requests = s.narrative_requests();
    assert!(requests.iter().any(|r| r.get("target_adapter").and_then(Value::as_str) == Some("host") && r.get("graph_id").and_then(Value::as_str) == Some("example:hearing") && r.get("status").and_then(Value::as_str) == Some("pending")), "the hearing's host task is outstanding: {requests:?}");
    let held = s.host_intents();
    assert!(held.as_list().map_or(false, |l| l.iter().any(|i| i.get("actor").and_then(Value::as_str) == Some("agent:gil"))), "the claimed actor holds an intent for the host: {held:?}");
    let open = s.open_intents("action:").unwrap();
    assert_eq!(open.as_list().map(|l| l.len()), Some(1), "one action intent open, gil's: {open:?}");
    let save = s.save().unwrap();
    assert_eq!(save.get("unsaved"), Some(&Value::List(Vec::new())), "every present slot is in the checkpoint: {:?}", save.get("unsaved"));
    let slots = s.slots();
    let mut components: Vec<String> = ["world", "agency", "narrative"].iter().filter_map(|k| slots.get(k).and_then(Value::as_str).map(str::to_string)).collect();
    components.push(s.session_id.clone());
    assert_eq!(sorted(strs(&save, "components")), sorted(components), "the components by instance id, the composition's record beside them");

    let (mut b, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert_eq!(sorted(strs(&loaded, "restored")), ["agency", "coordinator", "narrative", "world"], "{loaded:?}");
    assert_eq!(strs(&loaded, "restarted"), Vec::<String>::new(), "{loaded:?}");
    assert_eq!(strs(&loaded, "mismatched"), Vec::<String>::new(), "each slot restored to the state hash it saved: {loaded:?}");
    assert_eq!(loaded.get("unsaved"), Some(&Value::List(Vec::new())), "{loaded:?}");
    assert_eq!(b.tick(), s.tick(), "at the saved tick");
    assert_eq!(hashes(&b), hashes(&s), "the world's, the agency's and the narrative's state hashes are the saved ones");
    assert_eq!(b.narrative_requests(), requests, "the narrative's outstanding requests");
    assert_eq!(b.host_intents(), held, "the host's held intents");
    assert_eq!(b.open_intents("action:").unwrap(), open, "the agency's open intents");
    assert_eq!(b.actors(), s.actors(), "the identity map");
    assert_eq!(json::encode(&b.telemetry()), json::encode(&s.telemetry()), "the outcome telemetry");

    // One more tick on both: the world answers the queued command, and the two worlds move to the same hash.
    let (ra, rb) = (step(&mut s), step(&mut b));
    assert_eq!(b.world_hash(), s.world_hash(), "the next tick from the restored session moves the world as the original's did");
    assert_eq!(hashes(&b), hashes(&s));
    assert_eq!(ra.get("world_events"), rb.get("world_events"), "the same world events");
    for (name, r) in [("the original", &ra), ("the restored", &rb)] {
        let receipts = r.get("host_receipts").and_then(Value::as_list).unwrap();
        let answered: Vec<&Value> = receipts.iter().filter(|x| x.get("operation_id").and_then(Value::as_str) == Some("host:queued:1")).collect();
        assert_eq!(answered.len(), 1, "{name}: the queued command is answered once: {}", json::encode(r.get("host_receipts").unwrap()));
        assert_eq!(answered[0].get("status").and_then(Value::as_str), Some("completed"), "{answered:?}");
    }
}


/// The week after a load is the uninterrupted week: several ticks on both, with the hearing answered on both, and
/// the world hash, the state hashes, the narrative's journal and the telemetry are the same (NEXUS §18: "restore
/// cursors and barriers, then enable dispatch"; I-18).
#[test]
fn the_week_after_a_load_is_the_uninterrupted_week() {
    let mut s = at_the_frontier();
    let save = s.save().unwrap();
    let (mut b, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert!(strs(&loaded, "mismatched").is_empty(), "{loaded:?}");
    let first = s.tick() + 1;
    // The host answers the hearing on both, so the graph resolves after the load as it did before it.
    for x in [&mut s, &mut b] {
        let id = x.narrative_requests().into_iter().find(|r| r.get("target_adapter").and_then(Value::as_str) == Some("host")).map(|r| r.get("request_id").and_then(Value::as_str).unwrap().to_string()).expect("the hearing's request is outstanding");
        x.report_outcome(&id, true, "OK").unwrap();
    }
    // The actors' decision leases are the world's, and the world restored them from its own checkpoint (ED-A020; EDICT
    // format 3): the load registers nothing with the world, and the agency takes back the epochs it holds them at from
    // the save. The restored world fences each actor's individual for the agency at the epoch the uninterrupted world
    // granted, and refuses any other holder.
    assert_eq!(loaded.get("decision_authorities").and_then(Value::as_list).map(|l| l.len()), Some(0), "the load registers no decision authority with the world: {loaded:?}");
    assert_eq!(save.get("decision_epochs"), Some(&json::parse(r#"{"agent:ada":1,"agent:ben":1,"agent:cal":1,"agent:eve":1,"agent:gil":1}"#).unwrap()), "the save keeps the epoch of each actor's lease as the world granted it");
    let kernel = b.describe().get("agency").and_then(|a| a.get("instance_id")).and_then(Value::as_str).expect("the agency's instance id").to_string();
    for n in ["ada", "ben", "cal", "eve", "gil"] {
        let individual = format!("individual:{n}");
        for (name, x) in [("the original", &s), ("the restored", &b)] {
            let w = x.edict_world().expect("EDICT fills the world slot");
            assert!(w.validate_decision_epoch(&individual, &kernel, 1).is_ok(), "{name}: the world holds {individual}'s lease for the agency at epoch 1");
            assert!(w.validate_decision_epoch(&individual, "host:someone", 1).is_err(), "{name}: and for no one else");
        }
    }
    for i in 0..7 {
        let (ra, rb) = (step(&mut s), step(&mut b));
        assert_eq!(b.world_hash(), s.world_hash(), "tick {}: the world", first + i as Tick);
        assert_eq!(hashes(&b), hashes(&s), "tick {}: the state hashes", first + i as Tick);
        assert!(!json::encode(&rb).contains("host:decides:"), "tick {}: no report carries the load's registrations", first + i as Tick);
        assert_eq!(json::encode(&ra), json::encode(&rb), "tick {}: the whole report, the first after the load too", first + i as Tick);
    }
    assert_eq!(s.narrative_requests(), b.narrative_requests());
    assert!(s.narrative_requests().is_empty(), "the hearing resolved and nothing else is outstanding: {:?}", s.narrative_requests());
    let journal = |x: &Session| json::encode(&x.provider_events("narrative", 0, 500).unwrap());
    assert_eq!(journal(&s), journal(&b), "the narrative's journal, from its first event");
    let (ta, tb) = (s.telemetry(), b.telemetry());
    assert_eq!(json::encode(&ta), json::encode(&tb), "the outcome telemetry");
    assert!(!ta.get("records").and_then(Value::as_list).unwrap_or(&[]).is_empty(), "the actors acted and the world answered: {}", json::encode(&ta));
}

/// The agency's journal as the events it gained after `after`, each without the numbering a kernel restarts on a
/// load (its id, sequence and cause ids): who decided what, when and why.
fn decisions_after(s: &Session, after: u64) -> Vec<String> {
    s.provider_events("agency", after, 100_000)
        .unwrap()
        .get("events")
        .and_then(Value::as_list)
        .unwrap()
        .iter()
        .map(|e| match e {
            Value::Map(m) => json::encode(&Value::Map(m.iter().filter(|(k, _)| !matches!(k.as_str(), "event_id" | "sequence" | "cause_event_ids")).map(|(k, v)| (k.clone(), v.clone())).collect())),
            other => json::encode(other),
        })
        .collect()
}

/// NX-03.T2: "A restored session and an uninterrupted session produce equivalent subsequent committed outcomes and
/// decisions for identical inputs", for the earliest save there is: one taken straight after `open`, before the
/// first tick, when the agency has decided nothing, the captain has issued no order and no counter of the kernel's
/// has moved. The loaded session and the one that went on are given the same inputs (a brawl, the hearing's answer)
/// and every tick's report (the intents decided and the world's receipts, the committed events, the narrative's
/// epoch), the three state hashes, the decisions the agency recorded and the outcome telemetry are the same; the
/// captain's first order carries the same id in both (ANIMUS spec 7.2, 17: a restored kernel numbers on from the
/// counters it saved).
#[test]
fn a_session_saved_before_its_first_tick_loads_to_the_uninterrupted_run() {
    let mut s = open(&["example:hearing"]);
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    let save = s.save().unwrap();
    assert_eq!(decode(&save).tick, 1, "the export's world stands at its setup; no tick has been stepped");
    assert!(decisions_after(&s, 0).is_empty(), "the agency has decided nothing yet");
    let (mut b, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert!(strs(&loaded, "mismatched").is_empty(), "{loaded:?}");
    assert_eq!(hashes(&b), hashes(&s), "the loaded session stands where the saved one stood");
    let mut orders = 0;
    for tick in 2..=9 {
        for x in [&mut s, &mut b] {
            if tick == 3 {
                brawl(x);
            }
            if tick == 6 {
                let id = x.narrative_requests().into_iter().find(|r| r.get("target_adapter").and_then(Value::as_str) == Some("host")).map(|r| r.get("request_id").and_then(Value::as_str).unwrap().to_string()).expect("the hearing's request is outstanding");
                x.report_outcome(&id, true, "OK").unwrap();
            }
        }
        let (ra, rb) = (s.step_tick(tick, 1000).unwrap(), b.step_tick(tick, 1000).unwrap());
        assert_eq!(json::encode(&rb), json::encode(&ra), "tick {tick}: the whole report (decisions, receipts, committed events, the narrative's epoch)");
        assert_eq!(hashes(&b), hashes(&s), "tick {tick}: the world, the agency and the narrative");
        orders += ra.get("submitted").and_then(Value::as_list).unwrap().len();
    }
    assert!(orders > 4, "the actors decided and the world answered in the run: {orders} intents");
    let (da, db) = (decisions_after(&s, 0), decisions_after(&b, 0));
    assert_eq!(db, da, "every decision the agency recorded, in order");
    let first_order = |d: &[String]| d.iter().find(|e| e.contains(r#""type":"assignment.proposed""#)).cloned().expect("the captain orders her guards about");
    assert!(first_order(&da).contains(r#""correlation_id":"assignment.0""#), "the first order of a run is assignment.0: {}", first_order(&da));
    assert_eq!(first_order(&db), first_order(&da), "and the loaded session's first order is that order");
    assert_eq!(json::encode(&b.telemetry()), json::encode(&s.telemetry()), "the outcome telemetry");
    assert!(!s.telemetry().get("records").and_then(Value::as_list).unwrap().is_empty());
    assert!(s.narrative_requests().is_empty() && b.narrative_requests().is_empty(), "the hearing resolved in both");
}

/// A tampered body (INVALID_SCHEMA), another export (EXPORT_CHANGED), the narrative's component removed
/// (INCOMPLETE_SAVE, unless the host accepts that the narrative restarts from the export) and a component of another
/// engine version (INCOMPATIBLE_VERSION, I-22) are refused; and a refusal restores nothing: a host world is never
/// asked to restore a save whose last component is refused (NEXUS §18: "validate the complete manifest", then
/// "restore all components").
#[test]
fn a_tampered_a_foreign_an_incomplete_and_an_older_version_save_are_refused_with_nothing_restored() {
    let s = at_the_frontier();
    let save = s.save().unwrap();
    let slots = s.slots();
    let narrative = slots.get("narrative").and_then(Value::as_str).unwrap().to_string();
    let load = |dir: &str, block: &Value| Session::load(dir, "alife", block, None, false);

    // The body no longer matches its checksum.
    let envelope = json::parse(save.get("checkpoint").and_then(Value::as_str).unwrap()).unwrap();
    let body = with(envelope.get("body").unwrap(), "tick", 99.into());
    let tampered = with(&save, "checkpoint", json::encode(&with(&envelope, "body", body)).into());
    let err = refuse(load(&export(), &tampered));
    assert_eq!(err.code, ErrorCode::InvalidSchema, "{err}");
    assert!(err.message.contains("checksum"), "{err}");

    // Another export: the same files, with the symbol file's package id changed (nothing reads it).
    let other = std::env::temp_dir().join(format!("host-save-load-another-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&other);
    std::fs::create_dir_all(&other).unwrap();
    for name in ["alife.symbols.json", "alife.edictpack.json", "alife.animuspack.json", "alife.cngpack.json", "alife.actorbindings.json"] {
        let src = format!("{EXPORT}/{name}");
        if std::path::Path::new(&src).exists() {
            std::fs::copy(&src, other.join(name)).unwrap();
        }
    }
    let symbols = other.join("alife.symbols.json");
    let text = std::fs::read_to_string(&symbols).unwrap();
    assert!(text.contains("\"package_id\": \"example:alife\""), "the symbol file names its package");
    std::fs::write(&symbols, text.replace("\"package_id\": \"example:alife\"", "\"package_id\": \"example:another\"")).unwrap();
    let other_dir = other.to_str().unwrap().to_string();
    let err = refuse(load(&other_dir, &save));
    assert_eq!(err.code, ErrorCode::IncompatibleVersion, "{err}");
    assert!(err.message.starts_with("EXPORT_CHANGED"), "{err}");
    let _ = std::fs::remove_dir_all(&other);

    // The narrative's component removed: refused, or the narrative restarts from the export as the host accepts.
    let mut cp = decode(&save);
    assert!(cp.components.remove(&narrative).is_some());
    let incomplete = with(&save, "checkpoint", encode(&cp));
    let err = refuse(load(&export(), &incomplete));
    assert_eq!(err.code, ErrorCode::MissingCapability, "{err}");
    assert!(err.message.starts_with("INCOMPLETE_SAVE") && err.message.contains("narrative"), "{err}");
    let (b, loaded) = Session::load(&export(), "alife", &incomplete, None, true).unwrap();
    assert_eq!(strs(&loaded, "restarted"), ["narrative"], "{loaded:?}");
    assert_eq!(sorted(strs(&loaded, "restored")), ["agency", "coordinator", "world"], "{loaded:?}");
    assert_eq!(b.world_hash(), s.world_hash(), "the slots the save kept are restored");

    // A component of another engine version (an older save): the narrative's is the last in instance-id order.
    let mut cp = decode(&save);
    assert_eq!(cp.components.keys().last(), Some(&narrative), "the narrative's component is the last in instance-id order: {:?}", cp.components.keys().collect::<Vec<_>>());
    cp.components.get_mut(&narrative).unwrap().engine_version = "0.0.0".into();
    let older = with(&save, "checkpoint", encode(&cp));
    let err = refuse(load(&export(), &older));
    assert_eq!(err.code, ErrorCode::IncompatibleVersion, "{err}");
    assert!(err.message.contains("0.0.0") && err.message.contains(&narrative), "{err}");

    // Nothing restored: the world slot is the test's own host world, which counts its restores. Its instance id sorts
    // before the narrative's, so in the manifest's instance-id order it would have been restored before the last
    // component was refused.
    let restores = Rc::new(Cell::new(0));
    let mut h = Session::open(&export(), "alife", 1, Some(CountingWorld::boxed(restores.clone())), &["example:hearing".to_string()]).unwrap();
    step(&mut h);
    let saved = h.save().unwrap();
    assert_eq!(saved.get("unsaved"), Some(&Value::List(Vec::new())), "the host world's checkpoint is a component: {:?}", saved.get("unsaved"));
    let order: Vec<String> = decode(&saved).components.keys().cloned().collect();
    let at = order.iter().position(|k| k == "host:world").expect("the host world is a component");
    assert!(at < order.len() - 1, "the host world comes before the last component in instance-id order: {order:?}");
    let load_host = |block: &Value| Session::load(&export(), "alife", block, Some(CountingWorld::boxed(restores.clone())), false);

    // The last component of another engine version.
    let mut cp = decode(&saved);
    cp.components.get_mut(&narrative).unwrap().engine_version = "0.0.0".into();
    let err = refuse(load_host(&with(&saved, "checkpoint", encode(&cp))));
    assert_eq!(err.code, ErrorCode::IncompatibleVersion, "{err}");
    assert_eq!(restores.get(), 0, "the host world was asked to restore a save that was then refused");

    // The last component's payload damaged: its own restore refuses it.
    restores.set(0);
    let mut cp = decode(&saved);
    cp.components.get_mut(&narrative).unwrap().payload = Value::Null;
    let err = refuse(load_host(&with(&saved, "checkpoint", encode(&cp))));
    assert_eq!(err.code, ErrorCode::InvalidSchema, "{err}");
    assert_eq!(restores.get(), 0, "the host world was asked to restore a save that was then refused");

    // The last component removed.
    restores.set(0);
    let mut cp = decode(&saved);
    cp.components.remove(&narrative);
    let err = refuse(load_host(&with(&saved, "checkpoint", encode(&cp))));
    assert_eq!(err.code, ErrorCode::MissingCapability, "{err}");
    assert_eq!(restores.get(), 0, "the host world was asked to restore a save that was then refused");

    // A sound save: the host world is asked once.
    let (_, loaded) = load_host(&saved).unwrap();
    assert_eq!(restores.get(), 1, "{loaded:?}");
    assert_eq!(sorted(strs(&loaded, "restored")), ["agency", "coordinator", "narrative", "world"], "{loaded:?}");
}


/// The save block with its checkpoint's manifest changed by `change` and sealed again (the checksum is the changed
/// body's own, so what is refused is the manifest's content, not a damaged file).
fn manifest_with(block: &Value, change: impl FnOnce(&mut CoordinatedCheckpoint)) -> Value {
    let mut cp = decode(block);
    change(&mut cp);
    with(block, "checkpoint", encode(&cp))
}

/// NX-03 (the session half), NEXUS §18: "On restore, validate the complete manifest, restore all components", "Never
/// restore one component into a live composite session without a compatible reconciliation procedure." Before
/// anything is restored a load compares every component with the slot it is for and the components with each other:
///
/// - a component's `engine_type` with its slot's descriptor: the world's, the agency's and the narrative's each
///   refused when it names another engine (`INCOMPATIBLE_VERSION`);
/// - the save's tick with the manifest's;
/// - the world's frontier tick with the manifest's tick (the world stands at the saved tick, neither before it nor
///   beyond it);
/// - the agency's and the narrative's frontier ticks with the manifest's (neither stands beyond the world) and with
///   the coordinator's record (neither took part in a tick the coordinator never authorized)
///
/// (`INVALID_SCHEMA`, `INCONSISTENT_FRONTIER`). Each refusal restores nothing: a host world is not asked to restore.
/// A save whose parts stand at different ticks because they take part at different intervals is one frontier and
/// loads.
#[test]
fn load_refuses_mismatched_engine_type_and_inconsistent_frontier_tick() {
    let s = at_the_frontier();
    let save = s.save().unwrap();
    let slots = s.slots();
    let id = |slot: &str| slots.get(slot).and_then(Value::as_str).unwrap().to_string();
    let (world, agency, narrative, coordinator) = (id("world"), id("agency"), id("narrative"), s.session_id.clone());
    let load = |block: &Value| Session::load(&export(), "alife", block, None, false);
    assert_eq!(decode(&save).tick, 3);
    assert!(load(&save).is_ok(), "the save as it was made loads");

    // A component of another engine than the slot's.
    for (slot, instance, own, other) in [("world", &world, "edict", "host_world"), ("agency", &agency, "animus", "edict"), ("narrative", &narrative, "omen", "animus")] {
        assert_eq!(decode(&save).components[instance].engine_type, own);
        let err = refuse(load(&manifest_with(&save, |cp| cp.components.get_mut(instance).unwrap().engine_type = other.into())));
        assert_eq!(err.code, ErrorCode::IncompatibleVersion, "{slot}: {err}");
        assert!(err.message.contains(slot) && err.message.contains(own) && err.message.contains(other) && err.message.contains(instance.as_str()), "the refusal names the slot, its engine and the component's: {err}");
    }

    // The save's tick and the manifest's.
    let err = refuse(load(&with(&save, "tick", 4.into())));
    assert_eq!(err.code, ErrorCode::InvalidSchema, "{err}");
    assert!(err.message.starts_with("INCONSISTENT_FRONTIER") && err.message.contains('3') && err.message.contains('4'), "{err}");

    // The world before, and beyond, the saved tick.
    for tick in [2, 4] {
        let err = refuse(load(&manifest_with(&save, |cp| cp.components.get_mut(&world).unwrap().frontier.tick = tick)));
        assert_eq!(err.code, ErrorCode::InvalidSchema, "world at {tick}: {err}");
        assert!(err.message.starts_with("INCONSISTENT_FRONTIER") && err.message.contains("world") && err.message.contains(&tick.to_string()), "{err}");
    }
    // The manifest's own tick moved, every component as saved: the world no longer stands at it.
    let err = refuse(load(&with(&manifest_with(&save, |cp| cp.tick = 5), "tick", 5.into())));
    assert!(err.code == ErrorCode::InvalidSchema && err.message.starts_with("INCONSISTENT_FRONTIER"), "{err}");

    // The agency, and the narrative, beyond the world.
    for (slot, instance) in [("agency", &agency), ("narrative", &narrative)] {
        assert_eq!(decode(&save).components[instance].frontier.tick, 3, "{slot} took part in the saved tick");
        let err = refuse(load(&manifest_with(&save, |cp| cp.components.get_mut(instance).unwrap().frontier.tick = 4)));
        assert_eq!(err.code, ErrorCode::InvalidSchema, "{slot}: {err}");
        assert!(err.message.starts_with("INCONSISTENT_FRONTIER") && err.message.contains(slot) && err.message.contains('4'), "{err}");
        // Behind the world is where a part that did not take part in the last ticks stands: accepted by this check
        // (its own restore then answers for its payload).
        let behind = manifest_with(&save, |cp| cp.components.get_mut(instance).unwrap().frontier.tick = 2);
        assert!(load(&behind).is_ok(), "{slot} behind the world is a frontier a multi-rate session saves");
    }
    // The agency, and the narrative, beyond the coordinator's record: a tick nobody authorized.
    for (slot, instance, other) in [("agency", &agency, &narrative), ("narrative", &narrative, &agency)] {
        let err = refuse(load(&manifest_with(&save, |cp| {
            cp.components.get_mut(&coordinator).unwrap().frontier.tick = 2;
            cp.components.get_mut(other).unwrap().frontier.tick = 2;
            assert_eq!(cp.components[instance].frontier.tick, 3);
        })));
        assert_eq!(err.code, ErrorCode::InvalidSchema, "{slot}: {err}");
        assert!(err.message.starts_with("INCONSISTENT_FRONTIER") && err.message.contains(slot) && err.message.contains("coordinator"), "{err}");
    }

    // Nothing is restored by a refusal: the world slot is the test's own host world, which counts its restores.
    let restores = Rc::new(Cell::new(0));
    let mut h = Session::open(&export(), "alife", 1, Some(CountingWorld::boxed(restores.clone())), &["example:hearing".to_string()]).unwrap();
    step(&mut h);
    step(&mut h);
    let saved = h.save().unwrap();
    let load_host = |block: &Value| Session::load(&export(), "alife", block, Some(CountingWorld::boxed(restores.clone())), false);
    let refusals: Vec<(&str, Value, ErrorCode)> = vec![
        ("the host world's component of another engine", manifest_with(&saved, |cp| cp.components.get_mut("host:world").unwrap().engine_type = "edict".into()), ErrorCode::IncompatibleVersion),
        ("the narrative's component of another engine", manifest_with(&saved, |cp| cp.components.get_mut(&narrative).unwrap().engine_type = "edict".into()), ErrorCode::IncompatibleVersion),
        ("the host world beyond the saved tick", manifest_with(&saved, |cp| cp.components.get_mut("host:world").unwrap().frontier.tick = 9), ErrorCode::InvalidSchema),
        ("the narrative beyond the world", manifest_with(&saved, |cp| cp.components.get_mut(&narrative).unwrap().frontier.tick = 9), ErrorCode::InvalidSchema),
        ("the agency beyond the world", manifest_with(&saved, |cp| cp.components.get_mut(&agency).unwrap().frontier.tick = 9), ErrorCode::InvalidSchema),
        ("the save's tick and the manifest's", with(&saved, "tick", 9.into()), ErrorCode::InvalidSchema),
    ];
    for (what, block, code) in &refusals {
        let err = refuse(load_host(block));
        assert_eq!(err.code, *code, "{what}: {err}");
        assert_eq!(restores.get(), 0, "{what}: the host world was asked to restore a save that was refused");
    }
    let (_, loaded) = load_host(&saved).unwrap();
    assert_eq!(restores.get(), 1, "the sound save restores: {loaded:?}");

    // Parts at different intervals stand at different ticks, and that is one frontier.
    let mut m = open(&["example:hearing"]);
    m.set_schedule("agency", 3, 0).unwrap();
    m.set_schedule("narrative", 4, 0).unwrap();
    m.advance_to(7, 1000).unwrap();
    let multi = m.save().unwrap();
    let cp = decode(&multi);
    assert_eq!((cp.tick, cp.components[&world].frontier.tick, cp.components[&agency].frontier.tick, cp.components[&narrative].frontier.tick), (7, 7, 6, 4), "the world at the saved tick, each part at the last tick it took part in");
    let (l, loaded) = load(&multi).unwrap();
    assert!(strs(&loaded, "mismatched").is_empty(), "{loaded:?}");
    assert_eq!(hashes(&l), hashes(&m));
}

/// A session with gil claimed by `host:view` and holding his first action for it: `(the session, the held intent)`.
fn with_a_held_intent() -> (Session, Value) {
    let mut s = open(&["example:hearing"]);
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    give_gil_food(&mut s);
    assert_eq!(s.claim("agent:gil", "host:view").unwrap().get("epoch").and_then(Value::as_int), Some(2));
    step(&mut s);
    let held = s.host_intents().as_list().unwrap().iter().find(|i| i.get("actor").and_then(Value::as_str) == Some("agent:gil")).cloned().expect("gil's action is held for the host");
    (s, held)
}

/// Opens gil's account in the next tick with food in it. The world holds back only what an account has (EDICT §12.2:
/// "Reject a reservation or debit that exceeds available quantity"), and the alife world declares food and gives nobody an account.
fn give_gil_food(s: &mut Session) {
    for command in [
        r#"{"id":"host:gil:account","type":"core:create_account","params":{"id":"account:individual:gil","owner":"individual:gil"}}"#,
        r#"{"id":"host:gil:food","type":"core:produce","params":{"account":"account:individual:gil","resource":"example:food","quantity":3}}"#,
    ] {
        s.submit(&json::parse(command).unwrap()).unwrap();
    }
}

/// The world events that carry `operation_id` as their correlation id.
fn committed_for(s: &Session, operation_id: &str) -> Vec<Value> {
    s.provider_events("world", 0, 100_000).unwrap().get("events").and_then(Value::as_list).unwrap().iter().filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some(operation_id)).cloned().collect()
}

/// The command by which `executor`, under its lease's `epoch`, carries out the held intent `id`.
fn carry_out(id: &str, executor: &str, epoch: u64) -> Value {
    json::parse(&format!(r#"{{"intent":"{id}","executor":"{executor}","epoch":{epoch}}}"#)).unwrap()
}

/// gil's execution lease in the agency: `(holder, epoch, active)`.
fn lease(s: &Session) -> (String, u64, bool) {
    s.animus_kernel().unwrap().fidelity.leases.current("agent:gil").map(|l| (l.holder.clone(), l.epoch, l.active)).unwrap()
}

/// The lease a held intent is shown under: `(executor, epoch)`.
fn held_under(s: &Session, id: &str) -> Option<(String, i64)> {
    let held = s.host_intents();
    let i = held.as_list().unwrap().iter().find(|i| i.get("id").and_then(Value::as_str) == Some(id))?;
    Some((i.get("executor").and_then(Value::as_str)?.to_string(), i.get("epoch").and_then(Value::as_int)?))
}

/// The refusals the agency recorded for `id`: its `outcome.rejected` events with the reason `STALE_EPOCH`.
fn stale_rejections(s: &Session, id: &str) -> usize {
    let events = s.provider_events("agency", 0, 100_000).unwrap();
    events
        .get("events")
        .and_then(Value::as_list)
        .unwrap()
        .iter()
        .filter(|e| e.get("type").and_then(Value::as_str) == Some("outcome.rejected") && e.get("correlation_id").and_then(Value::as_str) == Some(id) && e.get("payload").and_then(|p| p.get("reason")).and_then(Value::as_str) == Some("STALE_EPOCH"))
        .count()
}

/// The outcome records of `id` in the telemetry.
fn records(s: &Session, id: &str) -> usize {
    s.telemetry().get("records").and_then(Value::as_list).unwrap().iter().filter(|x| x.get("intent").and_then(Value::as_str) == Some(id)).count()
}

/// Everything a refusal must leave as it was: the three state hashes, the world's journal, the telemetry, the held
/// intents, the authority map, gil's lease, the claims and what the executors have at the world.
type Standing = (BTreeMap<String, String>, String, String, String, String, (String, u64, bool), String, String);

fn standing(s: &Session) -> Standing {
    let save = s.save().unwrap();
    (
        hashes(s),
        json::encode(&s.provider_events("world", 0, 100_000).unwrap()),
        json::encode(&s.telemetry()),
        json::encode(&s.host_intents()),
        json::encode(&s.ownership()),
        lease(s),
        json::encode(save.get("claimed").unwrap()),
        json::encode(save.get("dispatched").unwrap()),
    )
}

/// The world's answers to `id` in a tick report's `host_receipts`.
fn answers<'a>(report: &'a Value, id: &str) -> Vec<&'a Value> {
    report.get("host_receipts").and_then(Value::as_list).unwrap().iter().filter(|x| x.get("operation_id").and_then(Value::as_str) == Some(id)).collect()
}

/// How many times the world committed gil's patrol for `id`.
fn patrols(s: &Session, id: &str) -> usize {
    committed_for(s, id).iter().filter(|e| e.get("type").and_then(Value::as_str) == Some("example:patrol")).count()
}

/// Recover each executor phase from the saved session alone, including checkpoints written before
/// the host kept an index. Only the executor can retire the final receipt (NEXUS §§9, 18).
#[test]
fn a_held_intent_keeps_its_world_answer_until_the_executor_reports() {
    fn reload(s: &Session, legacy: bool) -> Session {
        let mut block = s.save().unwrap();
        if legacy {
            let Value::Map(m) = &mut block else { unreachable!() };
            m.remove("forwarded_intents");
        }
        Session::load(&export(), "alife", &block, None, false).unwrap().0
    }

    let (mut s, held) = with_a_held_intent();
    let id = held.get("id").and_then(Value::as_str).unwrap();
    brawl(&mut s); // An ordinary queued command is never a held intent's receipt.
    for legacy in [false, true] {
        assert_eq!(reload(&s, legacy).host_intent_receipts(), Value::List(vec![]));
    }
    let queued = s.submit(&carry_out(id, "host:view", 2)).unwrap();
    assert_eq!(s.host_intent_receipts(), Value::List(vec![queued.clone()]));
    let saved = s.save().unwrap();
    let missing = with(&saved, "host_commands", Value::List(vec![]));
    assert_eq!(refuse(Session::load(&export(), "alife", &missing, None, false)).code, ErrorCode::InvalidSchema);
    let wrong = with(&saved, "forwarded_intents", Value::map([("unrelated", Value::Null)]));
    assert_eq!(refuse(Session::load(&export(), "alife", &wrong, None, false)).code, ErrorCode::InvalidSchema);
    let empty = with(&saved, "forwarded_intents", Value::Map(Default::default()));
    assert_eq!(refuse(Session::load(&export(), "alife", &empty, None, false)).code, ErrorCode::InvalidSchema);

    let twins = [reload(&s, false), reload(&s, true)];
    let control = step(&mut s);
    let terminal = Value::List(vec![answers(&control, id)[0].clone()]);
    for (mut loaded, legacy) in twins.into_iter().zip([false, true]) {
        assert_eq!(loaded.host_intent_receipts(), Value::List(vec![queued.clone()]));
        let report = step(&mut loaded);
        assert_eq!(answers(&report, id), answers(&control, id));
        assert_eq!(hashes(&loaded), hashes(&s));
        assert_eq!(loaded.host_intent_receipts(), terminal);
        assert!(answers(&step(&mut loaded), id).is_empty(), "the tick receipt is delivered once");
        let mut again = reload(&loaded, legacy);
        assert_eq!(again.host_intent_receipts(), terminal);
        assert_eq!(records(&again, id), 0);
        assert_eq!(again.report_outcome_as(id, "host:view", 1, true, "OK", Value::Null).unwrap_err().code, ErrorCode::NotAuthorised);
        assert_eq!(again.host_intent_receipts(), terminal, "a stale report cannot acknowledge the answer");
        for _ in 0..2 {
            again.report_outcome_as(id, "host:view", 2, true, "OK", Value::Null).unwrap();
        }
        assert_eq!(again.host_intent_receipts(), Value::List(vec![]));
        assert_eq!(patrols(&again, id), 1);
        assert_eq!(records(&again, id), 1);
        assert_eq!(reload(&again, legacy).host_intent_receipts(), Value::List(vec![]));
    }
}

/// NX-03.T3: "A stale execution lease cannot commit an outcome." (I-14: "Revoked epoch cannot commit effects";
/// NEXUS §9: "Validate an execution epoch at the actual commit boundary, not only at dispatch"; ANIMUS 12.2: "Reject
/// stale executor commands with an old epoch".) Through a save and a load, end to end.
///
/// gil is the host's to carry out (`host:view`, execution epoch 2) and holds an action for it. While that lease
/// stands, the executor carries the action out: the command that names the held intent, the executor and its epoch
/// goes to the world as gil's own intent, the world commits it once, and the outcome the executor reports under its
/// lease reaches the agency (the control). A command that does not say who carries the intent out is not taken.
///
/// Then the actor is handed to another executor (`host:other`, epoch 3): the first executor's lease is revoked, the
/// open intent goes with the actor (it is now `host:other`'s at epoch 3), and the session is saved and loaded. On the
/// session that went on and on the loaded one alike, whatever names the revoked epoch or the executor that lost the
/// lease (`host:view` at 2, `host:view` at 3, `host:other` at 2) is refused:
///
/// - by the agency: the outcome it reports (`NOT_AUTHORISED`, recorded as `outcome.rejected` `STALE_EPOCH`); the
///   intent is not completed and no outcome is recorded in the telemetry;
/// - by the session, before the world is asked: the command that carries the intent out (`NOT_AUTHORISED`,
///   `STALE_EPOCH`), by the agency's lease and by the authority map, where execution authority over gil moved with
///   the hand-over;
/// - nothing changed: the world's, the agency's and the narrative's state hashes, the world's journal, the
///   telemetry, the held intents, the leases, the claims and the authority map are as they were, and the next tick
///   commits nothing for the intent.
///
/// The world's own fence is the decision lease it granted the actor's decision authority (ED-A020), which the load
/// registers again: a command for gil that carries any other epoch than that lease's is refused at its admission and
/// commits nothing. EDICT holds no execution lease, so it does not tell the revoked execution epoch 2 from the
/// standing 3: that is the agency's and the session's to refuse, above.
///
/// And the lease that stands still commits: `host:other` at epoch 3 carries the same intent out, the world commits it
/// once, its report reaches the agency and the telemetry, a late report of the executor that lost the lease changes
/// nothing, and the actor is released.
#[test]
fn stale_execution_lease_cannot_commit_after_restore() {
    // The control: the lease that stands commits.
    let (mut c, held) = with_a_held_intent();
    let id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(
        (held.get("executor").and_then(Value::as_str), held.get("epoch").and_then(Value::as_int), held.get("performs").and_then(Value::as_str)),
        (Some("host:view"), Some(2), Some("example:patrol")),
        "a held intent names the lease it is held under: {held:?}"
    );
    let unnamed = c.submit(&json::parse(&format!(r#"{{"intent":"{id}"}}"#)).unwrap()).err().expect("a command that does not say who carries the intent out was taken");
    assert_eq!(unnamed.code, ErrorCode::InvalidSchema, "{unnamed}");
    assert!(committed_for(&c, &id).is_empty());
    let receipt = c.submit(&carry_out(&id, "host:view", 2)).unwrap();
    assert_eq!(receipt.get("operation_id").and_then(Value::as_str), Some(id.as_str()), "the held intent goes to the world under its own operation id: {receipt:?}");
    assert_eq!(receipt.get("status").and_then(Value::as_str), Some("queued"), "the world takes it and commits it in its next advance: {receipt:?}");
    let r = step(&mut c);
    let answered = answers(&r, &id);
    assert_eq!(answered.len(), 1, "{:?}", r.get("host_receipts"));
    assert_eq!(answered[0].get("status").and_then(Value::as_str), Some("completed"), "{answered:?}");
    let events = committed_for(&c, &id);
    assert_eq!(patrols(&c, &id), 1, "the world commits gil's action once: {events:?}");
    assert!(events.iter().any(|e| e.get("type").and_then(Value::as_str) == Some("entity.attribute_set")), "with its effect: {events:?}");
    assert!(events.iter().all(|e| e.get("actor_id").and_then(Value::as_str) == Some("individual:gil")), "as gil's own: {events:?}");
    assert_eq!(records(&c, &id), 0);
    c.report_outcome_as(&id, "host:view", 2, true, "OK", Value::Null).unwrap();
    assert_eq!(c.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("committed"), "and the outcome reaches the agency");
    assert_eq!(records(&c, &id), 1, "and the telemetry");

    // The lease is revoked: the actor goes to another executor at a higher epoch, and the open intent with it.
    let (mut s, held) = with_a_held_intent();
    assert_eq!(held.get("id").and_then(Value::as_str), Some(id.as_str()), "the same run so far");
    assert_eq!(lease(&s), ("host:view".to_string(), 2, true));
    assert_eq!(s.claim("agent:gil", "host:other").unwrap().get("epoch").and_then(Value::as_int), Some(3));
    assert_eq!(lease(&s), ("host:other".to_string(), 3, true));
    let i = &s.animus_kernel().unwrap().intents[&id];
    assert_eq!((i.executor_id.as_str(), i.execution_epoch), ("host:other", 3), "the open intent went with the actor: it is the new lease's");
    assert_eq!(held_under(&s, &id), Some(("host:other".to_string(), 3)), "and the host is shown it under the new lease: {:?}", s.host_intents());

    let save = s.save().unwrap();
    let (mut l, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert!(strs(&loaded, "mismatched").is_empty(), "{loaded:?}");
    assert_eq!(lease(&l), ("host:other".to_string(), 3, true), "the lease is restored at its epoch");
    assert_eq!(hashes(&l), hashes(&s));
    assert_eq!(l.host_intents(), s.host_intents());

    // Who may not: the executor that lost the lease at its own epoch, the same executor naming the standing epoch,
    // and the standing executor naming the revoked epoch.
    let revoked: [(&str, u64); 3] = [("host:view", 2), ("host:view", 3), ("host:other", 2)];
    for (name, x) in [("the session that went on", &mut s), ("the loaded session", &mut l)] {
        let before = standing(x);
        assert_eq!(stale_rejections(x, &id), 0);

        // The agency: a stale report, a success and a failure alike.
        for (executor, epoch) in revoked {
            for (ok, code) in [(true, "OK"), (false, "BLOCKED")] {
                let err = x.report_outcome_as(&id, executor, epoch, ok, code, Value::Null).err().unwrap_or_else(|| panic!("{name}: the outcome reported by {executor} at epoch {epoch} was committed"));
                assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
                assert!(err.message.contains("stale") && err.message.contains(executor) && err.message.contains(&id), "{name}: {err}");
            }
        }
        assert_eq!(stale_rejections(x, &id), 6, "{name}: the agency recorded each refusal");
        assert_eq!(x.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("running"), "{name}: the intent is not completed");

        // The session, before the world is asked: the command that carries the intent out.
        for (executor, epoch) in revoked {
            let err = x.submit(&carry_out(&id, executor, epoch)).err().unwrap_or_else(|| panic!("{name}: the intent was handed to the world for {executor} at epoch {epoch}"));
            assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
            assert!(err.message.starts_with("STALE_EPOCH"), "{name}: {err}");
            assert_eq!(
                (err.details.get("executor").and_then(Value::as_str), err.details.get("epoch").and_then(Value::as_int), err.details.get("lease_holder").and_then(Value::as_str), err.details.get("lease_epoch").and_then(Value::as_int)),
                (Some(executor), Some(epoch as i64), Some("host:other"), Some(3)),
                "{name}: the refusal says who asked and whose the lease is: {:?}",
                err.details
            );
        }

        // The world was not asked and nothing changed.
        assert_eq!(standing(x), before, "{name}: the world, the agency, the narrative, the journal, the telemetry, the held intents, the authority map, the leases and the claims are as they were");

        // The world's own fence: the decision lease it granted (epoch 1), and no other epoch.
        assert!(x.edict_world().expect("EDICT is the world").validate_decision_epoch("individual:gil", "animus:example:alife", 1).is_ok(), "{name}: the world holds gil's decision lease");
        for (n, epoch) in [2u64, 3].into_iter().enumerate() {
            assert_eq!(x.edict_world().unwrap().validate_decision_epoch("individual:gil", "animus:example:alife", epoch).err().map(|e| e.code), Some(ErrorCode::NotAuthorised), "{name}: and refuses epoch {epoch}");
            let op = format!("host:view:stale:{n}");
            let stamped = x.submit(&json::parse(&format!(r#"{{"id":"{op}","type":"example:patrol","actor":"individual:gil","execution_epoch":{epoch},"params":{{"target":"site:north"}}}}"#)).unwrap());
            let refused = match &stamped {
                Err(e) => (e.code, e.message.clone()),
                Ok(r) => (ErrorCode::parse(r.get("code").and_then(Value::as_str).unwrap_or("")).unwrap_or(ErrorCode::Internal), format!("{} {}", r.get("status").and_then(Value::as_str).unwrap_or(""), r.get("message").and_then(Value::as_str).unwrap_or(""))),
            };
            assert_eq!(refused.0, ErrorCode::NotAuthorised, "{name}: the world refuses epoch {epoch}: {refused:?}");
            assert!(refused.1.contains("stale or revoked lease"), "{name}: {refused:?}");
            assert!(stamped.is_err() || stamped.as_ref().unwrap().get("status").and_then(Value::as_str) == Some("rejected"), "{name}: {stamped:?}");
        }

        // The world committed nothing (its journal is as it was; what it keeps is its refusal of those operations),
        // and everything else is as it was. Nothing is committed for the intent at the next tick either.
        let (after, mut expected) = (standing(x), before.clone());
        expected.0.insert("world".into(), after.0["world"].clone());
        assert_eq!(after, expected, "{name}: the world's journal, the agency, the narrative, the telemetry, the held intents, the authority map and the leases are as they were");
        let r = step(x);
        assert!(committed_for(x, &id).is_empty() && committed_for(x, "host:view:stale:0").is_empty() && committed_for(x, "host:view:stale:1").is_empty(), "{name}: the world commits nothing for the stale lease");
        assert!(!json::encode(r.get("world_events").unwrap()).contains("host:view:stale"));
        assert_eq!(records(x, &id), 0, "{name}: and no outcome of it is in the telemetry");
        // A release is refused while the intent is open, and the claim stands as it was.
        assert_eq!(x.release("agent:gil").err().map(|e| e.code), Some(ErrorCode::PreconditionFailed), "{name}");
        assert_eq!(x.save().unwrap().get("claimed").and_then(|c| c.get("agent:gil")).and_then(Value::as_str), Some("host:other"), "{name}: a refused release leaves the claim as it was");

        // The lease that stands commits: the executor that holds the actor now carries the same intent out.
        let receipt = x.submit(&carry_out(&id, "host:other", 3)).unwrap();
        assert_eq!((receipt.get("operation_id").and_then(Value::as_str), receipt.get("status").and_then(Value::as_str)), (Some(id.as_str()), Some("queued")), "{name}: {receipt:?}");
        let r = step(x);
        let answered = answers(&r, &id);
        assert_eq!(answered.len(), 1, "{name}: {:?}", r.get("host_receipts"));
        assert_eq!(answered[0].get("status").and_then(Value::as_str), Some("completed"), "{name}: {answered:?}");
        assert_eq!(patrols(x, &id), 1, "{name}: the world commits gil's action once");
        x.report_outcome_as(&id, "host:other", 3, true, "OK", Value::Null).unwrap();
        assert_eq!(x.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("committed"), "{name}: the outcome reaches the agency");
        assert_eq!(records(x, &id), 1, "{name}: and the telemetry, once");
        // A late report of the executor that lost the lease, contradicting the outcome: nothing changes.
        let settled = standing(x);
        assert!(x.report_outcome_as(&id, "host:view", 2, false, "BLOCKED", Value::Null).is_err(), "{name}: a late report of the revoked executor was taken");
        assert_eq!(x.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("committed"), "{name}");
        assert_eq!(standing(x), settled, "{name}");
        assert_eq!(x.release("agent:gil").unwrap().get("epoch").and_then(Value::as_int), Some(4), "{name}: the actor is given back at the next epoch");
    }
    assert_eq!(hashes(&l), hashes(&s), "and the two sessions are still one run");
}

/// The sequence the criterion names: claim, release, save, load. An epoch revoked by a release is as stale as one
/// revoked by a hand-over to another executor, also for the executor that held it and holds the actor again (NEXUS
/// §13: "grant a higher epoch"; I-14).
///
/// `host:view` claims gil (epoch 2) and gives him back before he has acted (epoch 3, the agency's own executor). The
/// session is saved and loaded. On both sessions `host:view` claims gil again and is granted epoch 4; gil's action is
/// held under it. The same executor under the epoch it released (2), and under the epoch that was never its own (3),
/// is refused by the agency (its report) and by the session (the command that carries the intent out); nothing
/// changes and the next tick commits nothing for the intent. Under epoch 4 it commits.
#[test]
fn an_epoch_revoked_by_a_release_cannot_commit_after_a_load() {
    let mut s = open(&["example:hearing"]);
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    assert_eq!(s.claim("agent:gil", "host:view").unwrap().get("epoch").and_then(Value::as_int), Some(2));
    assert_eq!(s.release("agent:gil").unwrap().get("epoch").and_then(Value::as_int), Some(3));
    let released = lease(&s);
    assert!(released.0 != "host:view" && released.1 == 3 && released.2, "gil is the agency's own executor's again, at epoch 3: {released:?}");

    let save = s.save().unwrap();
    let (mut l, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert!(strs(&loaded, "mismatched").is_empty(), "{loaded:?}");
    assert_eq!(lease(&l), released, "the lease is restored at its epoch");

    for (name, x) in [("the session that went on", &mut s), ("the loaded session", &mut l)] {
        assert_eq!(x.claim("agent:gil", "host:view").unwrap().get("epoch").and_then(Value::as_int), Some(4), "{name}: the same executor is granted a higher epoch");
        step(x);
        let next = x.host_intents().as_list().unwrap().iter().find(|i| i.get("actor").and_then(Value::as_str) == Some("agent:gil")).cloned().unwrap_or_else(|| panic!("{name}: gil's action is held for the host"));
        let id = next.get("id").and_then(Value::as_str).unwrap().to_string();
        assert_eq!((next.get("executor").and_then(Value::as_str), next.get("epoch").and_then(Value::as_int)), (Some("host:view"), Some(4)), "{name}: {next:?}");

        let before = standing(x);
        for epoch in [2u64, 3] {
            let err = x.report_outcome_as(&id, "host:view", epoch, true, "OK", Value::Null).err().unwrap_or_else(|| panic!("{name}: the outcome reported under epoch {epoch} was committed"));
            assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
            let err = x.submit(&carry_out(&id, "host:view", epoch)).err().unwrap_or_else(|| panic!("{name}: the intent was handed to the world under epoch {epoch}"));
            assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
            assert!(err.message.starts_with("STALE_EPOCH"), "{name}: {err}");
            assert_eq!(
                (err.details.get("epoch").and_then(Value::as_int), err.details.get("lease_holder").and_then(Value::as_str), err.details.get("lease_epoch").and_then(Value::as_int)),
                (Some(epoch as i64), Some("host:view"), Some(4)),
                "{name}: {:?}",
                err.details
            );
        }
        assert_eq!(stale_rejections(x, &id), 2, "{name}: the agency recorded each refusal");
        assert_eq!(standing(x), before, "{name}: nothing changed");
        step(x);
        assert!(committed_for(x, &id).is_empty(), "{name}: the world commits nothing for the intent");
        assert_eq!((x.explain(&id).unwrap().get("state").and_then(Value::as_str), records(x, &id)), (Some("running"), 0), "{name}");

        // The epoch that stands commits.
        x.submit(&carry_out(&id, "host:view", 4)).unwrap();
        let r = step(x);
        assert_eq!(answers(&r, &id).first().and_then(|a| a.get("status")).and_then(Value::as_str), Some("completed"), "{name}: {:?}", r.get("host_receipts"));
        assert!(!committed_for(x, &id).is_empty(), "{name}: the world commits the action of the lease that stands");
        x.report_outcome_as(&id, "host:view", 4, true, "OK", Value::Null).unwrap();
        assert_eq!((x.explain(&id).unwrap().get("state").and_then(Value::as_str), records(x, &id)), (Some("committed"), 1), "{name}");
    }
    assert_eq!(hashes(&l), hashes(&s), "and the two sessions are still one run");
}

/// A hand-over waits for the safe point (NEXUS §13: "request a safe point, reconcile committed effects, record a
/// checkpoint, revoke the old lease"; AUTH-006: "Transfer authority at a barrier, revoke the old lease, reconcile
/// outstanding work, and grant a new epoch"; NEXUS §9: "Validate an execution epoch at the actual commit boundary,
/// not only at dispatch").
///
/// `host:view` (epoch 2) carries gil's action out: the world takes the operation and commits it in its next advance.
/// Until the world has answered, the lease that dispatched it cannot be revoked, so that no revoked epoch's
/// operation is committed: a claim by another executor is refused, and so is a release once the executor has
/// reported its outcome (`PRECONDITION_FAILED`), and each refusal leaves the lease, the authority map, the claims,
/// the state hashes and the world's journal as they were. The record of what is at the world is in the save: the
/// loaded session refuses the same. After the tick in which the world commits the operation, once, under the lease
/// that still stands, the actor is handed over and nothing more is committed for the intent.
#[test]
fn a_hand_over_waits_for_the_world_to_answer_what_the_executor_dispatched() {
    let (mut s, held) = with_a_held_intent();
    let id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    assert!(s.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().is_empty());
    let receipt = s.submit(&carry_out(&id, "host:view", 2)).unwrap();
    assert_eq!(receipt.get("status").and_then(Value::as_str), Some("queued"), "the world has taken the operation and not committed it: {receipt:?}");
    let save = s.save().unwrap();
    assert_eq!(
        json::encode(save.get("dispatched").unwrap()),
        format!(r#"[{{"action_type":"example:patrol","actor":"agent:gil","epoch":2,"executor":"host:view","intent":"{id}"}}]"#),
        "the save says what the executor has at the world, its operation type, and under which lease"
    );
    let (mut l, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert!(strs(&loaded, "mismatched").is_empty(), "{loaded:?}");

    for (name, x) in [("the session that went on", &mut s), ("the loaded session", &mut l)] {
        let before = standing(x);
        assert_eq!(before.5, ("host:view".to_string(), 2, true));
        let err = x.claim("agent:gil", "host:other").err().unwrap_or_else(|| panic!("{name}: the actor was handed over while its executor's operation was at the world"));
        assert_eq!(err.code, ErrorCode::PreconditionFailed, "{name}: {err}");
        assert!(err.message.contains("safe point") && err.message.contains(&id) && err.message.contains("host:view"), "{name}: {err}");
        assert_eq!(standing(x), before, "{name}: a refused claim changes nothing");

        // The executor reports before the world has answered: the intent is closed at the agency, the operation is
        // still at the world, and the actor is still not at a safe point.
        x.report_outcome_as(&id, "host:view", 2, true, "OK", Value::Null).unwrap();
        assert!(x.host_intents().as_list().unwrap().is_empty(), "{name}: nothing is held for the host");
        let reported = standing(x);
        let release = x.release("agent:gil");
        let claim = x.claim("agent:gil", "host:other");
        for (what, r) in [("release", release), ("claim", claim)] {
            let err = r.err().unwrap_or_else(|| panic!("{name}: the {what} was accepted while the operation was at the world"));
            assert_eq!(err.code, ErrorCode::PreconditionFailed, "{name}: {what}: {err}");
            assert!(err.message.contains("safe point") && err.message.contains(&id), "{name}: {what}: {err}");
        }
        assert_eq!(standing(x), reported, "{name}: the refused hand-overs change nothing");
        assert!(committed_for(x, &id).is_empty(), "{name}: the world has not committed yet");

        // The world answers under the lease that stands.
        let r = step(x);
        let answered = answers(&r, &id);
        assert_eq!((answered.len(), answered.first().and_then(|a| a.get("status")).and_then(Value::as_str)), (1, Some("completed")), "{name}: {:?}", r.get("host_receipts"));
        assert_eq!(patrols(x, &id), 1, "{name}: the world commits gil's action once");
        assert_eq!(lease(x), ("host:view".to_string(), 2, true), "{name}: under the lease that dispatched it");
        assert!(x.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().is_empty(), "{name}: nothing of the executor's is at the world");

        // The safe point: the actor is handed over, and nothing more is committed for the intent.
        assert_eq!(x.release("agent:gil").unwrap().get("epoch").and_then(Value::as_int), Some(3), "{name}");
        assert_eq!(x.claim("agent:gil", "host:other").unwrap().get("epoch").and_then(Value::as_int), Some(4), "{name}");
        step(x);
        assert_eq!(patrols(x, &id), 1, "{name}: still once");
    }
    assert_eq!(hashes(&l), hashes(&s), "and the two sessions are still one run");
}

/// The save with gil's standing execution lease in the agency's component moved to `executor` at `epoch` and sealed
/// again: the agency's snapshot checksum and the manifest's are the changed bodies' own, so what the load meets is a
/// sound checkpoint that says something else, not a damaged file.
fn with_gils_lease_moved(save: &Value, agency: &str, executor: &str, epoch: i64) -> Value {
    manifest_with(save, |cp| {
        let Value::Map(snapshot) = &mut cp.components.get_mut(agency).unwrap().payload else { panic!("the agency's checkpoint is a map") };
        let mut moved = 0;
        {
            let Some(Value::Map(body)) = snapshot.get_mut("body") else { panic!("the agency's snapshot has a body") };
            let Some(Value::Map(state)) = body.get_mut("state") else { panic!("with its state") };
            let Some(Value::Map(fidelity)) = state.get_mut("fidelity") else { panic!("with its fidelity record") };
            let Some(Value::List(leases)) = fidelity.get_mut("leases") else { panic!("with the leases") };
            for l in leases.iter_mut() {
                if l.get("agent_id").and_then(Value::as_str) == Some("agent:gil") && l.get("active").and_then(Value::as_bool) == Some(true) {
                    let Value::Map(m) = l else { unreachable!() };
                    m.insert("executor_id".into(), executor.into());
                    m.insert("epoch".into(), epoch.into());
                    moved += 1;
                }
            }
        }
        assert_eq!(moved, 1, "gil's standing lease is in the snapshot once");
        let checksum = json::hash(snapshot.get("body").unwrap());
        snapshot.insert("checksum".into(), checksum.into());
    })
}

/// The commit boundary (NEXUS §9: "Validate an execution epoch at the actual commit boundary, not only at dispatch";
/// I-14: "Revoked epoch cannot commit effects").
///
/// The session's own calls do not move a lease while its executor's operation is at the world (the safe point,
/// above). The check at the commit boundary is what stands where the lease moved all the same: the session validates
/// the lease of every operation the world has not answered before each advance of the world, not only when the
/// operation was handed over.
///
/// `host:view` (epoch 2) carries gil's action out and the session is saved while the world holds the operation. That
/// save loads and the world commits the operation in its next advance, the lease standing (the control). The same
/// save, with the agency's component saying that gil's lease went to `host:other` at epoch 3, loads: the load says
/// that the agency is not in the state it was saved in (`mismatched`) and that `host:view`'s claim has no lease
/// behind it (`claims_lapsed`), and does not restore the claim. Before the world advances the session withdraws the
/// operation from it: the world answers `cancelled` with the reason and commits nothing for it, in that tick or
/// after.
#[test]
fn an_operation_whose_lease_no_longer_stands_is_withdrawn_before_the_world_commits_it() {
    let (mut s, held) = with_a_held_intent();
    let id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(s.submit(&carry_out(&id, "host:view", 2)).unwrap().get("status").and_then(Value::as_str), Some("queued"));
    let save = s.save().unwrap();
    let agency = s.slots().get("agency").and_then(Value::as_str).unwrap().to_string();

    // The control: the lease stands at the commit boundary.
    let (mut c, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert!(strs(&loaded, "mismatched").is_empty() && strs(&loaded, "claims_lapsed").is_empty(), "{loaded:?}");
    assert_eq!(lease(&c), ("host:view".to_string(), 2, true));
    let r = step(&mut c);
    assert_eq!(answers(&r, &id).first().and_then(|a| a.get("status")).and_then(Value::as_str), Some("completed"), "{:?}", r.get("host_receipts"));
    assert_eq!(patrols(&c, &id), 1);

    // The lease moved while the operation was at the world.
    let (mut l, loaded) = Session::load(&export(), "alife", &with_gils_lease_moved(&save, &agency, "host:other", 3), None, false).unwrap();
    assert_eq!(lease(&l), ("host:other".to_string(), 3, true));
    let mismatched: Vec<&str> = loaded.get("mismatched").and_then(Value::as_list).unwrap().iter().filter_map(|m| m.get("slot").and_then(Value::as_str)).collect();
    assert_eq!(mismatched, ["agency"], "the load says the agency is not in the state it was saved in: {loaded:?}");
    assert_eq!(strs(&loaded, "claims_lapsed"), ["agent:gil"], "and whose claim has no lease behind it: {loaded:?}");
    let block = l.save().unwrap();
    assert_eq!(json::encode(block.get("claimed").unwrap()), "{}", "the claim is not restored");
    assert_eq!(block.get("dispatched").and_then(Value::as_list).map(|d| d.len()), Some(1), "the operation is still the world's to answer");
    assert!(committed_for(&l, &id).is_empty());

    let r = step(&mut l);
    let answered = answers(&r, &id);
    assert_eq!(answered.len(), 1, "{:?}", r.get("host_receipts"));
    assert_eq!(answered[0].get("status").and_then(Value::as_str), Some("cancelled"), "the world withdrew it: {answered:?}");
    assert_eq!(l.host_intent_receipts(), Value::List(vec![answered[0].clone()]));
    assert!(answered[0].get("message").and_then(Value::as_str).map_or(false, |m| m.starts_with("STALE_EPOCH") && m.contains("host:view") && m.contains("host:other") && m.contains(&id)), "and says why: {answered:?}");
    assert!(committed_for(&l, &id).is_empty(), "the world commits nothing for the lease that no longer stands");
    assert!(l.save().unwrap().get("dispatched").and_then(Value::as_list).unwrap().is_empty());
    step(&mut l);
    assert!(committed_for(&l, &id).is_empty(), "nor in the tick after");
}

/// The host's commands that act as gil, with no execution epoch: the one naming his world entity and the one naming
/// the actor.
fn as_gil(n: &str, params: &Value) -> [(String, Value); 2] {
    ["individual:gil", "agent:gil"].map(|actor| {
        let id = format!("host:as_gil:{n}:{actor}");
        (id.clone(), Value::map([("id", id.as_str().into()), ("type", "example:patrol".into()), ("actor", actor.into()), ("params", params.clone())]))
    })
}

/// NX-01.T2: "An unauthorized or rejected intent does not mutate the world. The caller receives a defined outcome."
/// (NEXUS 7 AUTH-001, AUTH-005; NEXUS 9: "Validate an execution epoch at the actual commit boundary"; I-14.)
///
/// A host command that acts as one of the agency's actors and names no execution epoch is an action in that actor's
/// name with no lease behind it. Whether it names the actor's world entity or the actor, it is refused
/// `NOT_AUTHORISED` by the session before the world is asked, and the world commits nothing for it: for gil while the
/// agency decides for him and nobody has claimed him, and, after gil was claimed by `host:view` and handed to
/// `host:other`, on the session that went on and on the loaded one alike. Nothing changes: the state hashes, the
/// world's journal, the telemetry, the held intents, the authority map, the leases and the claims are as they were,
/// and the next tick commits nothing for them. The refusal says whose gil's decisions and lease are.
///
/// The control: where the host itself holds gil's execution lease (it claimed him for `host:game`), the same command
/// goes to the world as gil's own, under the decision lease the world granted, and the world commits it once.
#[test]
fn a_host_command_acting_as_an_actor_without_its_lease_is_refused_before_the_world_is_asked() {
    let (mut s, held) = with_a_held_intent();
    let params = held.get("params").cloned().expect("gil's held action has its world command's parameters");
    let agency = s.slots().get("agency").and_then(Value::as_str).unwrap().to_string();

    let refused = |x: &mut Session, n: &str, name: &str, executor: &str, holder: &str, epoch: i64| {
        let before = standing(x);
        for (id, command) in as_gil(n, &params) {
            let err = x.submit(&command).err().unwrap_or_else(|| panic!("{name}: {id} was handed to the world"));
            assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
            assert_eq!(
                (err.details.get("actor").and_then(Value::as_str), err.details.get("decision_controller").and_then(Value::as_str), err.details.get("executor").and_then(Value::as_str), err.details.get("lease_holder").and_then(Value::as_str), err.details.get("lease_epoch").and_then(Value::as_int)),
                (Some("agent:gil"), Some(agency.as_str()), Some(executor), Some(holder), Some(epoch)),
                "{name}: the refusal says whose gil's decisions and lease are: {:?}",
                err.details
            );
        }
        assert_eq!(standing(x), before, "{name}: the world was not asked and nothing changed");
        step(x);
        for (id, _) in as_gil(n, &params) {
            assert!(committed_for(x, &id).is_empty(), "{name}: the world commits nothing for {id}");
        }
    };

    // The agency decides for gil and nobody has claimed him.
    let mut free = open(&["example:hearing"]);
    free.set_action_route("performs").unwrap();
    free.perceive_setup().unwrap();
    step(&mut free);
    refused(&mut free, "free", "the agency's gil", "nobody", "executor:default", 1);

    // Claimed by host:view, then handed to host:other: on the session that went on and on the loaded one.
    s.claim("agent:gil", "host:other").unwrap();
    let (mut l, _) = Session::load(&export(), "alife", &s.save().unwrap(), None, false).unwrap();
    refused(&mut s, "went_on", "the session that went on", "host:other", "host:other", 3);
    refused(&mut l, "loaded", "the loaded session", "host:other", "host:other", 3);

    // The control: the host holds gil's lease itself.
    let mut own = open(&["example:hearing"]);
    own.set_action_route("performs").unwrap();
    own.perceive_setup().unwrap();
    assert_eq!(own.claim("agent:gil", blackaxiom_host::HOST_ISSUER).unwrap().get("epoch").and_then(Value::as_int), Some(2));
    step(&mut own);
    let [(id, command), _] = as_gil("own", &params);
    let receipt = own.submit(&command).unwrap();
    assert_eq!(receipt.get("status").and_then(Value::as_str), Some("queued"), "the world takes gil's action from the host that holds his lease: {receipt:?}");
    let r = step(&mut own);
    assert_eq!(answers(&r, &id).first().and_then(|a| a.get("status")).and_then(Value::as_str), Some("completed"), "{:?}", r.get("host_receipts"));
    assert_eq!(patrols(&own, &id), 1, "the world commits it once");
    assert!(committed_for(&own, &id).iter().all(|e| e.get("actor_id").and_then(Value::as_str) == Some("individual:gil")), "as gil's own");
}

/// NX-03.T3: "A stale execution lease cannot commit an outcome." `report_outcome` names no executor: it is the report
/// of the executor the intent was given to, and stands only while the intent is held under that lease. gil's action
/// is held for `host:view` (epoch 2). Before any hand-over the unfenced report commits the outcome (the control).
/// After gil is handed to `host:other` (epoch 3), on the session that went on and on the loaded one, the unfenced
/// report, a success or a failure, with or without measures, is refused `NOT_AUTHORISED` (`STALE_EPOCH`) and nothing
/// changes: the intent is still running, nothing is in the telemetry, the state hashes, the world's journal, the held
/// intents, the authority map, the leases and the claims are as they were. The executor that holds the lease reports
/// under its name and the outcome is committed, once.
#[test]
fn an_outcome_reported_without_its_executor_after_a_hand_over_is_refused() {
    // The control: no hand-over.
    let (mut c, held) = with_a_held_intent();
    let id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(held.get("given_under"), Some(&json::parse(r#"{"epoch":2,"executor":"host:view"}"#).unwrap()), "{held:?}");
    c.report_outcome(&id, true, "OK").unwrap();
    assert_eq!(c.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("committed"));
    assert_eq!(records(&c, &id), 1);

    let (mut s, _) = with_a_held_intent();
    s.claim("agent:gil", "host:other").unwrap();
    assert_eq!(held_under(&s, &id), Some(("host:other".to_string(), 3)));
    let (mut l, _) = Session::load(&export(), "alife", &s.save().unwrap(), None, false).unwrap();
    for (name, x) in [("the session that went on", &mut s), ("the loaded session", &mut l)] {
        let before = standing(x);
        for (ok, code) in [(true, "OK"), (false, "BLOCKED")] {
            let err = x.report_outcome(&id, ok, code).err().unwrap_or_else(|| panic!("{name}: the unfenced report was taken"));
            assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
            assert!(err.message.starts_with("STALE_EPOCH") && err.message.contains("host:view") && err.message.contains("host:other"), "{name}: {err}");
            let err = x.report_outcome_measured(&id, ok, code, json::parse(r#"{"time":3}"#).unwrap()).err().unwrap_or_else(|| panic!("{name}: the unfenced measured report was taken"));
            assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
        }
        assert_eq!(x.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("running"), "{name}");
        assert_eq!(records(x, &id), 0, "{name}");
        assert_eq!(standing(x), before, "{name}: nothing changed");
        x.report_outcome_as(&id, "host:other", 3, true, "OK", Value::Null).unwrap();
        assert_eq!(x.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("committed"), "{name}");
        assert_eq!(records(x, &id), 1, "{name}");
    }
}

/// NX-03.T3: "Restore with a missing component, incompatible schema, mismatched engine_type or inconsistent frontier
/// is rejected without a partial session restore." The agency cannot restart from the export: the world and the
/// composition keep what it decided under its operation ids, and a restarted kernel would issue those ids again for
/// other decisions. A save without the agency's component is refused, with `restart_unsaved` as without it, so no load
/// is accepted that cannot then step; a save without the narrative's component is still restarted from the export as
/// the host accepts, and that session steps.
#[test]
fn a_save_without_the_agency_s_component_is_refused_even_with_restart_unsaved() {
    let mut s = open(&["example:hearing"]);
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    for _ in 0..3 {
        step(&mut s);
    }
    let save = s.save().unwrap();
    let agency = s.slots().get("agency").and_then(Value::as_str).unwrap().to_string();
    let narrative = s.slots().get("narrative").and_then(Value::as_str).unwrap().to_string();
    let mut cp = decode(&save);
    assert!(cp.components.remove(&agency).is_some());
    let without_agency = with(&save, "checkpoint", encode(&cp));
    for restart in [false, true] {
        let err = refuse(Session::load(&export(), "alife", &without_agency, None, restart));
        assert_eq!(err.code, ErrorCode::MissingCapability, "restart_unsaved {restart}: {err}");
        assert!(err.message.starts_with("INCOMPLETE_SAVE") && err.message.contains("agency"), "restart_unsaved {restart}: {err}");
    }

    let mut cp = decode(&save);
    assert!(cp.components.remove(&narrative).is_some());
    let (mut b, loaded) = Session::load(&export(), "alife", &with(&save, "checkpoint", encode(&cp)), None, true).unwrap();
    assert_eq!(strs(&loaded, "restarted"), ["narrative"], "{loaded:?}");
    for _ in 0..3 {
        step(&mut b);
    }
}

/// GEN-05 / SYS-R04.T5 (NEXUS §18):
/// Every save-block field (version, schedules, wake_policy, due_commands, host_commands,
/// representation_changes, recording, pending_decision_authorities) and every reference is validated
/// strictly before any component — especially the caller's external `HostWorld` — is asked to restore.
/// Any unsupported version, malformed block, or invalid reference is refused with `restores.get() == 0`.
#[test]
fn gen05_sys_r04_t5_refused_load_validates_all_save_blocks_and_references_before_restoring_host_world() {
    let restores = Rc::new(Cell::new(0u32));
    let mut h = Session::open(&export(), "alife", 1, Some(CountingWorld::boxed(restores.clone())), &["example:hearing".to_string()]).unwrap();
    h.set_schedule("agency", 2, 0).unwrap();
    h.set_wake_policy("narrative", &["example:brawl".to_string()]).unwrap();
    h.submit_at(5, &json::parse(r#"{"id":"host:due:1","type":"core:emit","params":{"event_type":"example:ping"}}"#).unwrap()).unwrap();
    h.start_recording().unwrap();
    h.step_tick(1, 1000).unwrap();
    let save = h.save().unwrap();
    assert_eq!(restores.get(), 0);

    let load_host = |block: &Value| {
        Session::load(&export(), "alife", block, Some(CountingWorld::boxed(restores.clone())), false)
    };

    // 1. Version checks: missing, malformed, and unsupported schema versions.
    let without_version = {
        let mut m = save.as_map().unwrap().clone();
        m.remove("version");
        Value::Map(m.into())
    };
    let cases: Vec<(&str, Value, ErrorCode)> = vec![
        ("missing version", without_version, ErrorCode::InvalidSchema),
        ("string version", with(&save, "version", "1".into()), ErrorCode::InvalidSchema),
        ("unsupported version 2", with(&save, "version", 2.into()), ErrorCode::IncompatibleVersion),
        ("unsupported version 0", with(&save, "version", 0.into()), ErrorCode::IncompatibleVersion),
        // 2. Malformed schedules.
        ("schedules not map", with(&save, "schedules", "bad".into()), ErrorCode::InvalidSchema),
        ("schedules zero interval", with(&save, "schedules", json::parse(r#"{"agency":{"every_n_ticks":0,"offset":0}}"#).unwrap()), ErrorCode::InvalidSchema),
        ("schedules unknown part world", with(&save, "schedules", json::parse(r#"{"world":{"every_n_ticks":2,"offset":0}}"#).unwrap()), ErrorCode::InvalidSchema),
        // 3. Malformed wake_policy.
        ("wake_policy not map", with(&save, "wake_policy", Value::List(vec![])), ErrorCode::InvalidSchema),
        ("wake_policy unknown part world", with(&save, "wake_policy", json::parse(r#"{"world":["example:brawl"]}"#).unwrap()), ErrorCode::InvalidSchema),
        ("wake_policy non-string event", with(&save, "wake_policy", json::parse(r#"{"agency":[123]}"#).unwrap()), ErrorCode::InvalidSchema),
        // 4. Malformed representation_changes.
        ("representation_changes not list", with(&save, "representation_changes", "bad".into()), ErrorCode::InvalidSchema),
        ("representation_changes bogus kind", with(&save, "representation_changes", json::parse(r#"[{"kind":"bogus","cohort":"c","operation_id":"op","account":"a"}]"#).unwrap()), ErrorCode::InvalidSchema),
        // 5. Malformed recording.
        ("recording wrong format", with(&save, "recording", json::parse(r#"{"format":"wrong","version":2}"#).unwrap()), ErrorCode::InvalidSchema),
        ("recording wrong version", with(&save, "recording", json::parse(r#"{"format":"blackaxiom.session_recording","version":99}"#).unwrap()), ErrorCode::IncompatibleVersion),
        ("recording malformed run", with(&save, "recording", json::parse(r#"{"format":"blackaxiom.session_recording","version":2,"start":{},"run":"bad"}"#).unwrap()), ErrorCode::InvalidSchema),
        // 6. Invalid pending_decision_authorities references (never silently dropped).
        ("pending_decision_authorities not list", with(&save, "pending_decision_authorities", "agent:gil".into()), ErrorCode::InvalidSchema),
        ("pending_decision_authorities non-string", with(&save, "pending_decision_authorities", Value::List(vec![Value::Int(7)])), ErrorCode::InvalidSchema),
        ("pending_decision_authorities unknown actor", with(&save, "pending_decision_authorities", Value::List(vec!["agent:nonexistent_ghost".into()])), ErrorCode::UnknownReference),
        // 7. Invalid host_commands (never silently dropped).
        ("host_commands not list", with(&save, "host_commands", "bad".into()), ErrorCode::InvalidSchema),
        ("host_commands missing receipt", with(&save, "host_commands", json::parse(r#"[{"id":"op:1"}]"#).unwrap()), ErrorCode::InvalidSchema),
        ("host_commands bad receipt status", with(&save, "host_commands", json::parse(r#"[{"id":"op:1","receipt":{"status":"bogus"}}]"#).unwrap()), ErrorCode::InvalidSchema),
        // 8. Invalid due_commands (never silently dropped).
        ("due_commands not list", with(&save, "due_commands", "bad".into()), ErrorCode::InvalidSchema),
        ("due_commands missing tick", with(&save, "due_commands", json::parse(r#"[{"command":{"type":"core:emit"}}]"#).unwrap()), ErrorCode::InvalidSchema),
        ("due_commands malformed command", with(&save, "due_commands", json::parse(r#"[{"tick":5,"command":{"type":"core:emit","execution_epoch":-1}}]"#).unwrap()), ErrorCode::InvalidSchema),
    ];

    for (label, bad_block, expected_code) in cases {
        let err = refuse(load_host(&bad_block));
        assert_eq!(err.code, expected_code, "{label}: {err}");
        assert_eq!(restores.get(), 0, "{label}: refused load must not call HostWorld::restore_checkpoint");
    }

    // Control: the valid save loads cleanly and restores HostWorld exactly once.
    let (_loaded, _) = load_host(&save).expect("valid save must load");
    assert_eq!(restores.get(), 1, "valid save restores HostWorld once");
}

/// INT-02.T1 (NEXUS §13; I-14; ANIMUS 12.2, A4.2):
/// Confirmed progress on both a held intent and a persistent `ActivityInstance` transfers across
/// `Session::claim` handoff under the new epoch; late progress and outcome reports from the old executor
/// are refused `NOT_AUTHORISED` (`STALE_EPOCH`) without mutation, while the new executor continues from
/// confirmed progress and completes the work.
#[test]
fn int_02_t1_confirmed_progress_continues_across_handoff_under_new_epoch_and_refuses_late_old_executor() {
    let (mut s, held) = with_a_held_intent();
    let intent_id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(lease(&s), ("host:view".into(), 2, true));

    // Start a persistent activity for agent:gil under the active lease and record non-zero confirmed progress
    // on both the held intent and the active activity.
    let mut act = animus::ActivityInstance::new("activity:gil_patrol", "act:patrol", "agent:gil", 10, s.tick());
    act.status = animus::ActivityStatus::Active;
    act.goal_refs.push("goal:patrol".into());
    act.conflict_scope = "patrol".into();
    act.executor_id = Some("host:view".into());
    act.execution_epoch = Some(2);
    let act_id = s.start_activity(act).unwrap();
    let p_intent = s.report_progress_as(&intent_id, "host:view", 2, 450).unwrap();
    assert_eq!(p_intent.get("progress").and_then(Value::as_int), Some(450));
    let p_act = s.report_progress_as(&act_id, "host:view", 2, 3).unwrap();
    assert_eq!(p_act.get("confirmed_units").and_then(Value::as_int), Some(3));

    // Hand off agent:gil to host:other -> epoch 3.
    let claim = s.claim("agent:gil", "host:other").unwrap();
    assert_eq!(claim.get("epoch").and_then(Value::as_int), Some(3));
    assert_eq!(lease(&s), ("host:other".into(), 3, true));

    // Execution checkpoint and host_intents carry confirmed progress under the new epoch.
    let cp = s.execution_checkpoint("agent:gil").unwrap();
    assert_eq!(cp.get("executor").and_then(Value::as_str), Some("host:other"));
    assert_eq!(cp.get("execution_epoch").and_then(Value::as_int), Some(3));
    let cp_intent = cp.get("intents").and_then(Value::as_list).unwrap().iter().find(|i| i.get("id").and_then(Value::as_str) == Some(intent_id.as_str())).unwrap();
    assert_eq!(cp_intent.get("progress").and_then(Value::as_int), Some(450));
    let cp_act = cp.get("activities").and_then(Value::as_list).unwrap().iter().find(|a| a.get("activity_id").and_then(Value::as_str) == Some(act_id.as_str())).unwrap();
    assert_eq!(cp_act.get("confirmed_units").and_then(Value::as_int), Some(3));
    assert_eq!(cp_act.get("executor").and_then(Value::as_str), Some("host:other"));
    assert_eq!(cp_act.get("execution_epoch").and_then(Value::as_int), Some(3));

    let restamped = s.host_intents().as_list().unwrap().iter().find(|h| h.get("id").and_then(Value::as_str) == Some(intent_id.as_str())).unwrap().clone();
    assert_eq!(restamped.get("executor").and_then(Value::as_str), Some("host:other"));
    assert_eq!(restamped.get("epoch").and_then(Value::as_int), Some(3));
    assert_eq!(restamped.get("progress").and_then(Value::as_int), Some(450));

    // Late old-executor ("host:view", epoch 2) progress AND outcome reports are refused without mutating state.
    let before_tel = json::encode(&s.telemetry());
    assert_eq!(s.report_progress_as(&intent_id, "host:view", 2, 700).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(s.report_progress_as(&act_id, "host:view", 2, 2).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(s.report_outcome_as(&intent_id, "host:view", 2, true, "OK", Value::Null).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!(json::encode(&s.telemetry()), before_tel, "late old executor must not emit telemetry");
    assert_eq!(s.execution_checkpoint("agent:gil").unwrap().get("intents").and_then(Value::as_list).unwrap()[0].get("progress").and_then(Value::as_int), Some(450));

    // New executor ("host:other", epoch 3) continues from confirmed progress and completes the work.
    assert_eq!(s.report_progress_as(&intent_id, "host:other", 3, 850).unwrap().get("progress").and_then(Value::as_int), Some(850));
    assert_eq!(s.report_progress_as(&act_id, "host:other", 3, 4).unwrap().get("confirmed_units").and_then(Value::as_int), Some(7));
    let done = s.report_outcome_as(&intent_id, "host:other", 3, true, "OK", json::parse(r#"{"steps":2}"#).unwrap()).unwrap();
    assert_eq!(done.get("status").and_then(Value::as_str), Some("completed"));
    assert_eq!(records(&s, &intent_id), 1);
}

/// INT-02.T2 (NEXUS §9; I-12):
/// Duplicate delivery of the identical host outcome is idempotent (live and across `save`/`load`) without
/// duplicate telemetry or state mutation; conflicting payload delivery with the same identity is refused
/// with `DUPLICATE_CONFLICT` and zero mutation; a revoked executor is still refused `NOT_AUTHORISED`.
#[test]
fn int_02_t2_host_outcome_delivery_is_idempotent_and_refuses_conflicting_payloads_across_save_load() {
    let (mut s, held) = with_a_held_intent();
    let id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    let measures = json::parse(r#"{"elapsed_ms":12}"#).unwrap();

    // First delivery commits outcome and records one telemetry entry.
    let first = s.report_outcome_as(&id, "host:view", 2, true, "OK", measures.clone()).unwrap();
    assert_eq!(first.get("status").and_then(Value::as_str), Some("completed"));
    assert_eq!(records(&s, &id), 1);
    let after_first = standing(&s);

    // Live identical duplicate delivery is idempotent and mutates nothing.
    let dup = s.report_outcome_as(&id, "host:view", 2, true, "OK", measures.clone()).unwrap();
    assert_eq!(dup, first, "identical duplicate returns original receipt");
    assert_eq!(records(&s, &id), 1, "no duplicate telemetry entry");
    assert_eq!(standing(&s), after_first, "identical duplicate mutates nothing");

    // Live conflicting payloads (status/ok, code, or measures) are refused DuplicateConflict with zero mutation.
    for (label, ok, code, m) in [
        ("conflicting ok=false", false, "OK", measures.clone()),
        ("conflicting code", true, "FAILED", measures.clone()),
        ("conflicting measures", true, "OK", json::parse(r#"{"elapsed_ms":99}"#).unwrap()),
    ] {
        let err = s.report_outcome_as(&id, "host:view", 2, ok, code, m).expect_err(label);
        assert_eq!(err.code, ErrorCode::DuplicateConflict, "{label}: {err}");
        assert_eq!(standing(&s), after_first, "{label} mutated session state");
    }

    // Revoked/wrong executor still receives NotAuthorised even after completion.
    assert_eq!(
        s.report_outcome_as(&id, "host:other", 1, true, "OK", measures.clone()).unwrap_err().code,
        ErrorCode::NotAuthorised
    );
    assert_eq!(standing(&s), after_first);

    // Save and load: idempotency and conflict rejection persist across checkpoint restore!
    let save = s.save().unwrap();
    let (mut loaded, _) = Session::load(&export(), "alife", &save, None, false).unwrap();
    let after_load = standing(&loaded);
    let dup_after_load = loaded.report_outcome_as(&id, "host:view", 2, true, "OK", measures.clone()).unwrap();
    assert_eq!(dup_after_load, first, "identical duplicate after load is idempotent");
    assert_eq!(records(&loaded, &id), 1);
    assert_eq!(standing(&loaded), after_load);

    let conflict_after_load = loaded
        .report_outcome_as(&id, "host:view", 2, false, "ABORTED", measures.clone())
        .expect_err("conflicting payload after load must fail DuplicateConflict");
    assert_eq!(conflict_after_load.code, ErrorCode::DuplicateConflict);
    assert_eq!(standing(&loaded), after_load);

    // Also verify unnamed `report_outcome` on a narrative host request (idempotent vs DuplicateConflict across save/load).
    let mut sn = at_the_frontier();
    let req_id = sn
        .host_requests()
        .as_list()
        .unwrap()
        .first()
        .and_then(|r| r.get("request_id"))
        .and_then(Value::as_str)
        .expect("hearing host request open")
        .to_string();
    let nr1 = sn.report_outcome(&req_id, true, "OK").unwrap();
    let sn_after = standing(&sn);
    assert_eq!(sn.report_outcome(&req_id, true, "OK").unwrap(), nr1, "identical duplicate narrative report is idempotent");
    assert_eq!(standing(&sn), sn_after);
    assert_eq!(sn.report_outcome(&req_id, false, "FAILED").unwrap_err().code, ErrorCode::DuplicateConflict);
    assert_eq!(standing(&sn), sn_after);
    let (mut sn_loaded, _) = Session::load(&export(), "alife", &sn.save().unwrap(), None, false).unwrap();
    assert_eq!(sn_loaded.report_outcome(&req_id, true, "OK").unwrap(), nr1);
    assert_eq!(sn_loaded.report_outcome(&req_id, false, "FAILED").unwrap_err().code, ErrorCode::DuplicateConflict);
}

/// INT-02.T3 (NEXUS §13; AUTH-006):
/// `Session::handover` populates `HandoffRequest::resource_claims` from the actor's active resource
/// reservations (world and agency), and an unsuccessful handoff (safe-point violation, stale epoch,
/// unsupported checkpoint version, or destination/checkpoint refusal) preserves prior execution authority,
/// lease, confirmed progress, and active reservations without leaking any reservation.
#[test]
fn int_02_t3_handoff_populates_active_resource_claims_and_failed_handoff_preserves_state_without_leaking_reservations() {
    let (mut s, held) = with_a_held_intent();
    let intent_id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    s.report_progress_as(&intent_id, "host:view", 2, 300).unwrap();

    // Acquire an authoritative world reservation for gil's account AND record a reservation ref on an active activity.
    let res_world_id = "res:gil:food:1";
    let res_req = nexus::Reservation {
        reservation_id: res_world_id.into(),
        intent_id: intent_id.clone(),
        owner: "account:individual:gil".into(),
        resource: "example:food".into(),
        quantity: 1,
        expiry_tick: Some(s.tick() + 50),
        lease_epoch: 1, // the world fences by the agency's decision lease on gil, not by the host's execution lease
    };
    let res_receipt = s.acquire_reservation(res_req).unwrap();
    assert_ne!(res_receipt.get("status").and_then(Value::as_str), Some("rejected"), "{res_receipt:?}");
    step(&mut s); // the world holds it back when it commits the tick
    let mut act = animus::ActivityInstance::new("activity:gil_escort", "act:patrol", "agent:gil", 10, s.tick());
    act.status = animus::ActivityStatus::Active;
    act.goal_refs.push("goal:patrol".into());
    act.confirmed_units = 2;
    act.estimated_units = 2;
    act.reservation_refs = vec!["res:gil:act:1".into()];
    act.executor_id = Some("host:view".into());
    act.execution_epoch = Some(2);
    let act_id = s.start_activity(act).unwrap();
    let _ = &act_id;

    let world_reservations = |s: &Session| -> Vec<String> {
        s.query("world", &Value::map([("kind", "records".into()), ("collection", "reservations".into())]))
            .unwrap()
            .get("items")
            .and_then(Value::as_list)
            .unwrap()
            .iter()
            .filter_map(|r| r.get("reservation_id").and_then(Value::as_str).map(str::to_string))
            .collect()
    };
    assert!(world_reservations(&s).contains(&res_world_id.to_string()), "world reservation acquired");

    let before_fail = (standing(&s), world_reservations(&s), s.execution_checkpoint("agent:gil").unwrap());

    // Failure (a): stale epoch handoff refused -> prior lease, authority, progress, reservations intact.
    let valid_cp = s.execution_checkpoint("agent:gil").unwrap();
    let stale_req = nexus::HandoffRequest {
        actor_id: "agent:gil".into(),
        operation_id: "host:fail:stale".into(),
        from_executor: "host:view".into(),
        to_executor: "host:other".into(),
        revoked_epoch: 1,
        granted_epoch: 2,
        checkpoint_version: animus::CHECKPOINT_VERSION,
        checkpoint: valid_cp.clone(),
        resource_claims: vec![res_world_id.into(), "res:gil:act:1".into()],
    };
    assert_eq!(s.hand_off(stale_req).unwrap_err().code, ErrorCode::NotAuthorised);
    assert_eq!((standing(&s), world_reservations(&s), s.execution_checkpoint("agent:gil").unwrap()), before_fail);

    // Failure (b): unsupported checkpoint version -> IncompatibleVersion, zero leak/mutation.
    let bad_ver_req = nexus::HandoffRequest {
        actor_id: "agent:gil".into(),
        operation_id: "host:fail:ver".into(),
        from_executor: "host:view".into(),
        to_executor: "host:other".into(),
        revoked_epoch: 2,
        granted_epoch: 3,
        checkpoint_version: 99,
        checkpoint: valid_cp.clone(),
        resource_claims: vec![res_world_id.into(), "res:gil:act:1".into()],
    };
    assert_eq!(s.hand_off(bad_ver_req).unwrap_err().code, ErrorCode::IncompatibleVersion);
    assert_eq!((standing(&s), world_reservations(&s), s.execution_checkpoint("agent:gil").unwrap()), before_fail);

    // Failure (c): checkpoint progress regression (destination refusal) -> RevisionConflict, zero leak/mutation.
    let mut regressed_cp = valid_cp.clone();
    if let Value::Map(ref mut m) = regressed_cp {
        if let Some(Value::List(ref mut ints)) = m.get_mut("intents") {
            if let Some(Value::Map(ref mut i0)) = ints.first_mut() {
                i0.insert("progress".into(), 100.into());
            }
        }
    }
    let regress_req = nexus::HandoffRequest {
        actor_id: "agent:gil".into(),
        operation_id: "host:fail:regress".into(),
        from_executor: "host:view".into(),
        to_executor: "host:other".into(),
        revoked_epoch: 2,
        granted_epoch: 3,
        checkpoint_version: animus::CHECKPOINT_VERSION,
        checkpoint: regressed_cp,
        resource_claims: vec![res_world_id.into(), "res:gil:act:1".into()],
    };
    assert_eq!(s.hand_off(regress_req).unwrap_err().code, ErrorCode::RevisionConflict);
    assert_eq!((standing(&s), world_reservations(&s), s.execution_checkpoint("agent:gil").unwrap()), before_fail);

    // Failure (d): safe-point violation (operation queued at world for agent:gil) -> PreconditionFailed, zero leak/mutation.
    assert_eq!(s.submit(&carry_out(&intent_id, "host:view", 2)).unwrap().get("status").and_then(Value::as_str), Some("queued"));
    let before_sp = (standing(&s), world_reservations(&s));
    assert_eq!(s.claim("agent:gil", "host:other").unwrap_err().code, ErrorCode::PreconditionFailed);
    assert_eq!((standing(&s), world_reservations(&s)), before_sp, "safe-point refusal preserves state and reservations");

    // Step tick so world answers the dispatched command and safe point clears, then perform valid handoff!
    step(&mut s);
    let handed = s.claim("agent:gil", "host:other").unwrap();
    let claims = handed
        .get("receipt")
        .and_then(|r| r.get("details"))
        .and_then(|d| d.get("resource_claims"))
        .and_then(Value::as_list)
        .expect("handoff receipt carries resource_claims")
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    assert!(claims.contains(&res_world_id), "handoff resource_claims must include world reservation: {claims:?}");
    assert!(claims.contains(&"res:gil:act:1"), "handoff resource_claims must include activity reservation: {claims:?}");
    assert!(world_reservations(&s).contains(&res_world_id.to_string()), "active reservation preserved across handoff");
}

/// INT-02.T5 / SYS-R03.T2 (NEXUS §13, §18; I-17):
/// End-to-end `Session::save()`/`Session::load()` parity while ALL FIVE in-flight states are active
/// simultaneously: (1) outstanding trade/negotiation offer, (2) non-zero in-flight persistent activity
/// progress, (3) active resource reservations, (4) execution handoff under a new epoch, and (5) collective
/// delegation — verifying identical authorized continuation (hashes, journals, negotiations, activities,
/// reservations, and telemetry) to the uninterrupted run.
#[test]
fn int_02_t5_save_restore_parity_across_trade_activity_reservations_handoff_and_delegation() {
    let mut s = open(&["example:hearing"]);
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    give_gil_food(&mut s);

    // 1. Step to activate collective:watch delegation (captain delegates to watch members).
    s.claim("agent:gil", "host:view").unwrap();
    brawl(&mut s);
    step(&mut s);
    step(&mut s);

    // Confirm collective delegation is active in the agency kernel.
    assert!(
        !s.animus_kernel().unwrap().assignments.is_empty(),
        "collective delegation must be active before save"
    );

    // 2. Obtain gil's held intent, record non-zero intent progress, start an active persistent activity with
    //    confirmed progress and reservation ref, and acquire an authoritative world reservation.
    let held = s
        .host_intents()
        .as_list()
        .unwrap()
        .iter()
        .find(|h| h.get("actor").and_then(Value::as_str) == Some("agent:gil"))
        .cloned()
        .expect("gil has a held intent");
    let intent_id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    s.report_progress_as(&intent_id, "host:view", 2, 400).unwrap();

    let mut act = animus::ActivityInstance::new("activity:gil_watch", "act:patrol", "agent:gil", 10, s.tick());
    act.status = animus::ActivityStatus::Active;
    act.goal_refs.push("goal:patrol".into());
    act.reservation_refs = vec!["res:gil:activity:1".into()];
    act.executor_id = Some("host:view".into());
    act.execution_epoch = Some(2);
    let act_id = s.start_activity(act).unwrap();
    s.report_progress_as(&act_id, "host:view", 2, 4).unwrap();

    let res_id = "res:gil:combined:1";
    let res_req = nexus::Reservation {
        reservation_id: res_id.into(),
        intent_id: intent_id.clone(),
        owner: "account:individual:gil".into(),
        resource: "example:food".into(),
        quantity: 1,
        expiry_tick: Some(s.tick() + 40),
        lease_epoch: 1, // the world fences by the agency's decision lease on gil, not by the host's execution lease
    };
    assert_ne!(s.acquire_reservation(res_req).unwrap().get("status").and_then(Value::as_str), Some("rejected"));
    step(&mut s); // the world holds it back when it commits the tick

    // 3. Open an outstanding trade/negotiation offer from agent:ada to agent:ben via the provider contract.
    let prop_intent = Intent {
        operation_id: "host:neg:propose:1".into(),
        issuer_id: "host:game".into(),
        actor_ref: Some("agent:ada".into()),
        action_type: animus::vocabulary::negotiation::PROPOSE.into(),
        schema_version: 1,
        effective_tick: Some(s.tick()),
        expected_revisions: Default::default(),
        execution_epoch: Some(1),
        parameters: json::parse(r#"{"counterparty":"agent:ben","terms":{"price":5,"qty":1},"expires_tick":50}"#).unwrap(),
    };
    assert_ne!(s.submit_agency(&prop_intent).unwrap().get("status").and_then(Value::as_str), Some("rejected"));
    // Step one tick so run_negotiations opens the proposal in kernel.negotiations while it remains Proposed.
    step(&mut s);
    let open_proposals = |sess: &Session| -> Vec<String> {
        sess.animus_kernel()
            .unwrap()
            .negotiations
            .proposals
            .values()
            .filter(|p| p.status == animus::agency::ProposalStatus::Proposed)
            .map(|p| p.proposal_id.clone())
            .collect()
    };
    let proposals_before = open_proposals(&s);
    assert!(!proposals_before.is_empty(), "outstanding negotiation offer must be open before save");

    // 4. Hand off agent:gil to host:other (epoch 3) carrying confirmed progress and active resource_claims.
    let handed = s.claim("agent:gil", "host:other").unwrap();
    assert_eq!(handed.get("epoch").and_then(Value::as_int), Some(3));

    // Save at this combined in-flight point and restore into a fresh Session.
    let save = s.save().unwrap();
    let (mut loaded, _) = Session::load(&export(), "alife", &save, None, false).unwrap();

    // Immediate post-restore parity of all five states.
    assert_eq!(loaded.state_hashes(), s.state_hashes(), "immediate state hash parity");
    assert_eq!(open_proposals(&loaded), proposals_before, "outstanding negotiation preserved across load");
    assert_eq!(loaded.execution_checkpoint("agent:gil").unwrap(), s.execution_checkpoint("agent:gil").unwrap(), "handoff progress & checkpoint preserved");
    assert_eq!(loaded.animus_kernel().unwrap().assignments.len(), s.animus_kernel().unwrap().assignments.len(), "delegation preserved");
    let world_res = |sess: &Session| {
        sess.query("world", &Value::map([("kind", "records".into()), ("collection", "reservations".into())])).unwrap()
    };
    assert_eq!(world_res(&loaded), world_res(&s), "active world reservations preserved");

    // Drive IDENTICAL authorized continuation on both uninterrupted (`s`) and restored (`loaded`).
    let continue_run = |sess: &mut Session| {
        // Stale epoch 2 refused identically on both.
        assert_eq!(sess.report_progress_as(&intent_id, "host:view", 2, 900).unwrap_err().code, ErrorCode::NotAuthorised);
        assert_eq!(sess.report_outcome_as(&intent_id, "host:view", 2, true, "OK", Value::Null).unwrap_err().code, ErrorCode::NotAuthorised);
        // New epoch 3 advances confirmed progress and completes the held intent.
        assert_eq!(sess.report_progress_as(&intent_id, "host:other", 3, 900).unwrap().get("progress").and_then(Value::as_int), Some(900));
        assert_eq!(sess.report_progress_as(&act_id, "host:other", 3, 3).unwrap().get("confirmed_units").and_then(Value::as_int), Some(7));
        sess.report_outcome_as(&intent_id, "host:other", 3, true, "OK", json::parse(r#"{"units":3}"#).unwrap()).unwrap();
        // Release the world reservation under its recorded lease epoch.
        sess.release_reservation(res_id, 1).unwrap();
        // Step 3 more ticks.
        for _ in 0..3 {
            step(sess);
        }
    };
    continue_run(&mut s);
    continue_run(&mut loaded);

    assert_eq!(loaded.state_hashes(), s.state_hashes(), "continued state hashes match uninterrupted run");
    assert_eq!(json::encode(&loaded.telemetry()), json::encode(&s.telemetry()), "continued telemetry matches");
    assert_eq!(
        json::encode(&loaded.provider_events("world", 0, 100_000).unwrap()),
        json::encode(&s.provider_events("world", 0, 100_000).unwrap()),
        "continued world journal matches"
    );
    assert_eq!(
        json::encode(&loaded.provider_events("narrative", 0, 100_000).unwrap()),
        json::encode(&s.provider_events("narrative", 0, 100_000).unwrap()),
        "continued narrative journal matches"
    );
    assert_eq!(loaded.execution_checkpoint("agent:gil").unwrap(), s.execution_checkpoint("agent:gil").unwrap());
    assert_eq!(world_res(&loaded), world_res(&s));
}

/// INT-03.T5 (NEXUS §8, §10, §20; I-06, I-20):
/// Bounded deferred-event and deferred-observation queues (`AnimusKernel::deferred_events`/
/// `deferred_observations` under a small `max_queue_depth` plus coordinator `max_queue_depth`) carry
/// deferred work across ticks, restricted observer boundaries, and `Session::save()`/`Session::load()`
/// without silent loss, reordering, or unauthorized disclosure, and produce identical delivery semantics
/// across save/restore.
#[test]
fn int_03_t5_bounded_deferred_event_and_observation_queues_survive_save_load_without_loss_reordering_or_disclosure() {
    let mut s = open(&["example:hearing"]);
    s.set_action_route("performs").unwrap();
    // Configure tight bounded agency observation queue and coordinator queue depth.
    s.set_agency_queue_depth(2).unwrap();
    s.set_coordinator_limits(8, 2).unwrap();

    // Emit a burst of 6 public attribute events interspersed with 2 restricted private events in one tick
    // so the burst exceeds `max_queue_depth = 2` and forces deferred queueing.
    for i in 1..=6 {
        s.submit(&json::parse(&format!(
            r#"{{"id":"host:pub:{i}","type":"core:set_attr","params":{{"entity":"site:north","key":"wave_{i}","value":{i}}}}}"#
        )).unwrap()).unwrap();
        if i == 2 || i == 5 {
            s.submit(&json::parse(&format!(
                r#"{{"id":"host:priv:{i}","type":"core:emit","params":{{"event_type":"example:brawl","payload":{{"place":"place:market","culprit":"individual:secret_{i}"}},"visibility":"host:private_only"}}}}"#
            )).unwrap()).unwrap();
        }
    }

    // Step one tick: B4 delivers the burst into the agency's bounded queue, leaving deferred work in flight.
    step(&mut s);
    let diag = s.animus_kernel().unwrap().inspect();
    assert!(
        diag.deferred_events > 0 || diag.deferred_observations > 0,
        "tight max_queue_depth=2 must hold deferred events or observations in flight: {diag:?}"
    );

    // Save mid-drain while deferred queues are non-empty, then restore into a fresh session.
    let save = s.save().unwrap();
    let (mut loaded, _) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert_eq!(loaded.state_hashes(), s.state_hashes(), "mid-drain hashes match on load");
    let loaded_diag = loaded.animus_kernel().unwrap().inspect();
    assert_eq!(
        (loaded_diag.deferred_events, loaded_diag.deferred_observations),
        (diag.deferred_events, diag.deferred_observations),
        "deferred queue depths restored identically"
    );

    // Step both uninterrupted and restored sessions until all deferred queues (events, observations, and
    // backpressured B3 belief intents) drain completely.
    for _ in 0..35 {
        step(&mut s);
        step(&mut loaded);
    }
    let end_s = s.animus_kernel().unwrap().inspect();
    let end_l = loaded.animus_kernel().unwrap().inspect();
    assert_eq!((end_s.deferred_events, end_s.deferred_observations), (0, 0), "all deferred work drained");
    assert_eq!((end_l.deferred_events, end_l.deferred_observations), (0, 0), "all restored deferred work drained");

    // Verify exact parity between uninterrupted and save/loaded delivery.
    assert_eq!(loaded.state_hashes(), s.state_hashes(), "post-drain hashes identical across save/load");
    assert_eq!(
        json::encode(&loaded.provider_events("agency", 0, 100_000).unwrap()),
        json::encode(&s.provider_events("agency", 0, 100_000).unwrap()),
        "agency journals match in exact order across save/load"
    );

    // Verify zero silent loss and FIFO preservation of permitted events: every wave_1..wave_6 reached actor beliefs.
    let kernel_l = loaded.animus_kernel().unwrap();
    for i in 1..=6 {
        let key = format!("wave_{i}");
        let seen = kernel_l.beliefs.values().any(|bs| {
            bs.belief("site:north", &key)
                .is_some_and(|b| b.value == Value::Int(i))
        });
        assert!(seen, "deferred event {key} must not be silently dropped");
    }

    // Verify zero unauthorized disclosure of private events.
    let agency_dump = json::encode(&loaded.provider_events("agency", 0, 100_000).unwrap());
    assert!(!agency_dump.contains("secret_2") && !agency_dump.contains("secret_5"), "restricted events leaked into agency journal");
    let secret_believed = kernel_l.beliefs.values().any(|bs| {
        bs.beliefs().iter().any(|b| json::encode(&b.value).contains("secret_"))
    });
    assert!(!secret_believed, "restricted events leaked into actor beliefs");
}




#[test]
fn step_cannot_skip_scheduled_work_or_consume_a_future_command() {
    let mut s = open(&["example:hearing"]);
    s.set_schedule("narrative", 3, 0).unwrap();
    s.set_wake_policy("narrative", &["example:brawl".to_owned()]).unwrap();
    s.submit_at(3, &json::parse(r#"{"id":"host:jump","type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market"}}}"#).unwrap()).unwrap();
    let before = s.save().unwrap();
    let err = s.step_tick(5, 1000).unwrap_err();
    assert_eq!(err.code, ErrorCode::PreconditionFailed);
    assert!(err.message.contains("advance_to"));
    assert_eq!(before, s.save().unwrap());
    let (mut other, _) = Session::load(EXPORT, "alife", &before, None, false).unwrap();
    let reports = s.advance_to(5, 1000).unwrap();
    let expected = (2..=5).map(|t| other.step_tick(t, 1000).unwrap()).collect();
    assert_eq!(reports, Value::List(expected));
    assert_eq!(s.state_hashes(), other.state_hashes());
}

#[test]
fn history_windows_restore_before_configuration_validation_and_keep_the_same_next_tick() {
    for keep in [0, 2] {
        let mut s = open(&[]);
        let policy = s.set_history_retention(Some(keep), Some(keep)).unwrap();
        assert!(s.set_history_retention(Some(u64::MAX), None).is_err());
        s.advance_to(6, 1000).unwrap();
        let save = s.save().unwrap();
        assert_eq!(save.get("history_retention"), Some(&policy));
        let (mut restored, report) = Session::load(EXPORT, "alife", &save, None, false).unwrap();
        assert!(report.get("mismatched").unwrap().as_list().unwrap().is_empty());
        assert_eq!(restored.state_hashes(), s.state_hashes());
        let backlog = restored.actor_backlog().unwrap();
        assert_eq!(backlog, s.actor_backlog().unwrap());
        assert!(backlog.get("oldest_due_decision_tick").is_some());
        assert_eq!(backlog.get("decision_starvation_risk"), Some(&Value::Bool(backlog.get("missed_decision_windows").unwrap().as_int().unwrap() != 0)));
        assert_eq!(restored.save().unwrap().get("history_retention"), Some(&policy));
        assert_eq!(step(&mut restored), step(&mut s));
        assert_eq!(restored.state_hashes(), s.state_hashes());
    }
}

#[test]
fn only_an_explicit_archived_narrative_pack_unlocks_the_matching_export() {
    let mut s = open(&["example:hearing"]);
    brawl(&mut s);
    step(&mut s);
    let save = s.save().unwrap();
    let dir = std::env::temp_dir().join(format!("host-narrative-migration-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for suffix in ["symbols", "edictpack", "animuspack", "actorbindings"] {
        let file = format!("alife.{suffix}.json");
        std::fs::copy(format!("{EXPORT}/{file}"), dir.join(file)).unwrap();
    }
    let name = "alife.cngpack.json";
    let old = std::fs::read_to_string(format!("{EXPORT}/{name}")).unwrap();
    let new = old.replace("example:hearing", "example:hearing_v2");
    std::fs::write(dir.join(name), &new).unwrap();
    let path = dir.to_str().unwrap();
    assert!(Session::load(path, "alife", &save, None, false).is_err());
    let rules = |pack: &str| Value::map([
        ("previous_pack", json::parse(pack).unwrap()),
        ("graph_replacements", Value::map([("example:hearing", "example:hearing_v2".into())])),
    ]);
    assert!(Session::load_migrated(path, "alife", &save, None, false, &rules(&new)).is_err());
    let (migrated, report) = Session::load_migrated(path, "alife", &save, None, false, &rules(&old)).unwrap();
    assert_eq!(strs(&report, "restored").iter().filter(|s| *s == "narrative").count(), 1);
    for key in ["world", "agency"] {
        assert_eq!(s.state_hashes().get(key), migrated.state_hashes().get(key));
    }
    let next_save = migrated.save().unwrap();
    assert_eq!(strs(&next_save, "graphs"), ["example:hearing_v2"]);
    let (loaded, _) = Session::load(path, "alife", &next_save, None, false).unwrap();
    assert_eq!(loaded.state_hashes(), migrated.state_hashes());
    let symbols = dir.join("alife.symbols.json");
    let mut map = json::parse(&std::fs::read_to_string(&symbols).unwrap()).unwrap().as_map().unwrap().clone();
    map.insert("extra".into(), Value::Int(1));
    std::fs::write(symbols, json::encode(&Value::Map(map.into()))).unwrap();
    assert!(Session::load_migrated(path, "alife", &save, None, false, &rules(&old)).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn zero_history_still_keeps_what_a_suspended_consumer_has_not_read() {
    for part in ["agency", "narrative"] {
        let mut s = open(&["example:hearing"]);
        s.set_history_retention(Some(0), Some(0)).unwrap();
        s.suspend_part(part).unwrap();
        brawl(&mut s);
        step(&mut s);
        let (mut restored, _) = Session::load(EXPORT, "alife", &s.save().unwrap(), None, false).unwrap();
        restored.resume_part(part).unwrap();
        s.resume_part(part).unwrap();
        assert_eq!(step(&mut restored), step(&mut s));
        assert_eq!(restored.state_hashes(), s.state_hashes());
    }
}

fn saved_world(s: &Session) -> Value {
    let slots = s.slots();
    let id = slots.get("world").unwrap().as_str().unwrap();
    decode(&s.save().unwrap()).components[id].payload.clone()
}

#[test]
fn retention_discards_read_journal_entries_without_changing_the_frontier() {
    let mut s = open(&[]);
    for _ in 0..5 {
        brawl(&mut s);
        step(&mut s);
    }
    let count = |w: &Value| w.get("journal").unwrap().as_list().unwrap().len();
    let full = saved_world(&s);
    s.set_history_retention(Some(2), None).unwrap();
    let recent = saved_world(&s);
    s.set_history_retention(Some(0), None).unwrap();
    let trimmed = saved_world(&s);
    assert!(count(&full) > count(&recent));
    assert!(count(&recent) > count(&trimmed));
    assert_eq!(count(&trimmed), 0);
    assert_eq!(full.get("journal_cursor"), trimmed.get("journal_cursor"));
    assert_eq!(full.get("state_hash"), trimmed.get("state_hash"));
}

#[test]
fn a_budget_limited_epoch_keeps_its_frontier_through_a_later_save() {
    // The same graph instances all qualify at the brawl. A large budget must
    // allow more than the standalone domain's default 64 selections.
    let mut s = open(&["example:hearing"; 66]);
    s.set_history_retention(Some(0), None).unwrap();
    brawl(&mut s);
    let (mut roomy, _) = Session::load(EXPORT, "alife", &s.save().unwrap(), None, false).unwrap();
    let high = step(&mut roomy);
    let epoch = high.get("narrative_epoch").unwrap();
    assert_eq!(epoch.get("occurrences_selected").and_then(Value::as_int), Some(66));
    assert_eq!(epoch.get("continuation"), Some(&Value::Null));

    let low = s.step_tick(2, 32).unwrap();
    let epoch = low.get("narrative_epoch").unwrap();
    assert_eq!(epoch.get("occurrences_selected").and_then(Value::as_int), Some(32));
    assert!(epoch.get("continuation").and_then(Value::as_str).is_some());
    s.suspend_part("narrative").unwrap();
    step(&mut s);
    assert!(saved_world(&s).get("pinned_state").is_some());
    let (mut loaded, _) = Session::load(EXPORT, "alife", &s.save().unwrap(), None, false).unwrap();
    for run in [&mut s, &mut loaded] {
        run.resume_part("narrative").unwrap();
        let next = step(run);
        let epoch = next.get("narrative_epoch").unwrap();
        assert_eq!(epoch.get("occurrences_selected").and_then(Value::as_int), Some(34));
        assert_eq!(epoch.get("continuation"), Some(&Value::Null));
        assert_eq!(epoch.get("history_gap"), Some(&Value::Bool(false)));
        assert!(saved_world(run).get("pinned_state").is_none());
    }
    assert_eq!(s.state_hashes(), loaded.state_hashes());
}

#[test]
fn a_world_without_optional_consumers_can_trim_its_read_journal() {
    let dir = std::env::temp_dir().join(format!("host-world-only-retention-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for suffix in ["symbols", "edictpack"] {
        let file = format!("alife.{suffix}.json");
        std::fs::copy(format!("{EXPORT}/{file}"), dir.join(file)).unwrap();
    }
    let path = dir.to_str().unwrap();
    let mut s = Session::open(path, "alife", 1, None, &[]).unwrap();
    assert_eq!(s.slots().get("agency"), Some(&Value::Null));
    assert_eq!(s.slots().get("narrative"), Some(&Value::Null));
    brawl(&mut s);
    step(&mut s);
    let cursor = s.world_frontier().unwrap().cursor;
    assert!(cursor > 0);
    s.set_history_retention(Some(0), None).unwrap();
    let world = saved_world(&s);
    assert_eq!(world.get("journal_base").and_then(Value::as_int), Some(cursor as i64));
    assert!(world.get("journal").unwrap().as_list().unwrap().is_empty());
    let (mut loaded, _) = Session::load(path, "alife", &s.save().unwrap(), None, false).unwrap();
    assert_eq!(step(&mut s), step(&mut loaded));
    std::fs::remove_dir_all(dir).unwrap();
}
