//! A save restores to the same frontier (NEXUS §18: "On restore, validate the complete manifest, restore all
//! components without executing decisions, reconcile pending operations, restore cursors and barriers, then enable
//! dispatch"), a tampered, foreign, incomplete or older-version save is refused with nothing restored (I-22), and
//! the week after a load is the uninterrupted week. Run on the alife export the baseline writes (baseline/runs-phase9c/alife-export/dist); the
//! tests fail where it is absent.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

use blackaxiom_host::{HostWorld, Session};
use nexus::provider::{EventFilter, EventPage, ProjectionPage};
use nexus::{cap, json, Advance, Checkpoint, CoordinatedCheckpoint, Cursor, ErrorCode, Frontier, Intent, Observer, Provider, Receipt, Result, Revision, ServiceDescriptor, Status, Tick, Value};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const EXPORT: &str = "../baseline/runs-phase9c/alife-export/dist";

/// The export folder. The other tests of this package return early where the fixture is absent; these fail.
fn export() -> String {
    let symbols = format!("{EXPORT}/alife.symbols.json");
    assert!(std::path::Path::new(&symbols).exists(), "the alife export is absent: {symbols} (the baseline writes it)");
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
    s.state_hashes().as_map().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()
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
    let expected: BTreeMap<String, String> = block.get("content_hashes").and_then(Value::as_map).unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect();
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
    let without = |r: &Value, key: &str| Value::Map(r.as_map().unwrap().iter().filter(|(k, _)| *k != key).map(|(k, v)| (k.clone(), v.clone())).collect());
    let decides = |r: &Value| Value::List(r.get("host_receipts").and_then(Value::as_list).unwrap().iter().filter(|x| x.get("operation_id").and_then(Value::as_str).map_or(false, |id| id.starts_with("host:decides:"))).cloned().collect());
    let answered = |r: &Value| Value::List(r.get("host_receipts").and_then(Value::as_list).unwrap().iter().filter(|x| !x.get("operation_id").and_then(Value::as_str).map_or(false, |id| id.starts_with("host:decides:"))).cloned().collect());
    for i in 0..7 {
        let (ra, rb) = (step(&mut s), step(&mut b));
        assert_eq!(b.world_hash(), s.world_hash(), "tick {}: the world", first + i as Tick);
        assert_eq!(hashes(&b), hashes(&s), "tick {}: the state hashes", first + i as Tick);
        if i == 0 {
            // The first tick after a load carries the receipts of the decision authorities the load registers with
            // the world again (ED-A020); nothing else of the report differs.
            let (da, db) = (decides(&ra), decides(&rb));
            assert!(da.as_list().map_or(false, |l| l.is_empty()) && db.as_list().map_or(false, |l| l.len() == 5), "the original asked the world for nobody, the restored session for its five actors: {da:?} {db:?}");
            assert_eq!(answered(&ra), answered(&rb), "the first tick: the host's receipts");
            assert_eq!(json::encode(&without(&ra, "host_receipts")), json::encode(&without(&rb, "host_receipts")), "the first tick: the rest of the report");
        } else {
            assert_eq!(json::encode(&ra), json::encode(&rb), "tick {}: the whole report", first + i as Tick);
        }
    }
    assert_eq!(s.narrative_requests(), b.narrative_requests());
    assert!(s.narrative_requests().is_empty(), "the hearing resolved and nothing else is outstanding: {:?}", s.narrative_requests());
    let journal = |x: &Session| json::encode(&x.provider_events("narrative", 0, 500).unwrap());
    assert_eq!(journal(&s), journal(&b), "the narrative's journal, from its first event");
    let (ta, tb) = (s.telemetry(), b.telemetry());
    assert_eq!(json::encode(&ta), json::encode(&tb), "the outcome telemetry");
    assert!(!ta.get("records").and_then(Value::as_list).unwrap_or(&[]).is_empty(), "the actors acted and the world answered: {}", json::encode(&ta));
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

