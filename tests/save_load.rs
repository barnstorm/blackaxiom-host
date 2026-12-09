//! A save restores to the same frontier (NEXUS §18: "On restore, validate the complete manifest, restore all
//! components without executing decisions, reconcile pending operations, restore cursors and barriers, then enable
//! dispatch"), a tampered, foreign, incomplete or older-version save is refused with nothing restored (I-22), as is
//! one whose component is of another engine than its slot's or whose components do not stand at one frontier, and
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
    // The load registers the actors' decision authorities with the world again (ED-A020: the world's leases are not in
    // its checkpoint). That is the load's doing and its receipts are the load's result, one for each actor; they are
    // not a host command's, and no tick's report carries them.
    let authorities = loaded.get("decision_authorities").and_then(Value::as_list).expect("the load says which decision authorities it registered with the world");
    let registered: Vec<(String, String, String)> = authorities.iter().map(|a| (a.get("actor").and_then(Value::as_str).unwrap().to_string(), a.get("receipt").and_then(|r| r.get("operation_id")).and_then(Value::as_str).unwrap().to_string(), a.get("receipt").and_then(|r| r.get("status")).and_then(Value::as_str).unwrap().to_string())).collect();
    let expected: Vec<(String, String, String)> = ["ada", "ben", "cal", "eve", "gil"].iter().map(|n| (format!("agent:{n}"), format!("host:decides:agent:{n}"), "completed".to_string())).collect();
    assert_eq!(registered, expected, "the five actors, each granted by the world");
    for a in authorities {
        assert_eq!(a.get("receipt").and_then(|r| r.get("authority_revision")).and_then(Value::as_str), Some("epoch:1"), "the world grants the lease afresh: {a:?}");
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
    assert_eq!(s.claim("agent:gil", "host:view").unwrap().get("epoch").and_then(Value::as_int), Some(2));
    step(&mut s);
    let held = s.host_intents().as_list().unwrap().iter().find(|i| i.get("actor").and_then(Value::as_str) == Some("agent:gil")).cloned().expect("gil's action is held for the host");
    (s, held)
}

/// The world events that carry `operation_id` as their correlation id.
fn committed_for(s: &Session, operation_id: &str) -> Vec<Value> {
    s.provider_events("world", 0, 100_000).unwrap().get("events").and_then(Value::as_list).unwrap().iter().filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some(operation_id)).cloned().collect()
}

/// NX-03.T3: "A stale execution lease cannot commit an outcome." (I-14: "Revoked epoch cannot commit effects";
/// NEXUS §9: "Validate an execution epoch at the actual commit boundary, not only at dispatch".) Through a save and a
/// load, end to end.
///
/// gil is the host's to carry out (`host:view`, execution epoch 2) and holds an action for it. While that lease
/// stands, the host carries the action out: the command that names the held intent goes to the world as gil's own
/// intent, the world commits it once, and the outcome the host reports reaches the agency (the control). Then the
/// actor is handed to another executor (`host:other`, epoch 3): the first executor's lease is revoked, its held intent
/// is of a stale epoch, and the session is saved and loaded. On the session that went on and on the loaded one alike:
///
/// - the agency refuses the stale executor's outcome (`NOT_AUTHORISED`, recorded as `outcome.rejected`
///   `STALE_EPOCH`): the intent is not completed, no outcome is recorded in the telemetry;
/// - the command that names the stale intent is refused before the world is asked (`NOT_AUTHORISED`,
///   `STALE_EPOCH`): by the authority map, where execution authority over gil moved with the hand-over, and by the
///   agency's lease;
/// - a command for gil stamped with the stale epoch is refused by the world itself, which after the load holds the
///   decision lease again (the load registers it) and validates the epoch at its admission;
/// - nothing changed: where the world is not asked, the world's, the agency's and the narrative's state hashes,
///   the world's journal, the telemetry, the held intents, the leases and the authority map are as they were; where
///   the world itself refuses, it keeps the receipt of the operation it refused (its answer to that operation id,
///   NEXUS §9) and commits nothing: its journal and everything else are as they were, and the next tick commits
///   nothing for the stale lease.
#[test]
fn stale_execution_lease_cannot_commit_after_restore() {
    // The control: the lease that stands commits.
    let (mut c, held) = with_a_held_intent();
    let id = held.get("id").and_then(Value::as_str).unwrap().to_string();
    assert_eq!((held.get("executor").and_then(Value::as_str), held.get("performs").and_then(Value::as_str)), (Some("host:view"), Some("example:patrol")), "{held:?}");
    let receipt = c.submit(&json::parse(&format!(r#"{{"intent":"{id}"}}"#)).unwrap()).unwrap();
    assert_eq!(receipt.get("operation_id").and_then(Value::as_str), Some(id.as_str()), "the held intent goes to the world under its own operation id: {receipt:?}");
    assert!(matches!(receipt.get("status").and_then(Value::as_str), Some("queued" | "completed")), "the world takes it: {receipt:?}");
    let r = step(&mut c);
    let answered: Vec<&Value> = r.get("host_receipts").and_then(Value::as_list).unwrap().iter().filter(|x| x.get("operation_id").and_then(Value::as_str) == Some(id.as_str())).collect();
    assert_eq!(answered.len(), 1, "{:?}", r.get("host_receipts"));
    assert_eq!(answered[0].get("status").and_then(Value::as_str), Some("completed"), "{answered:?}");
    let events = committed_for(&c, &id);
    assert_eq!(events.iter().filter(|e| e.get("type").and_then(Value::as_str) == Some("example:patrol")).count(), 1, "the world commits gil's action once: {events:?}");
    assert!(events.iter().any(|e| e.get("type").and_then(Value::as_str) == Some("entity.attribute_set")), "with its effect: {events:?}");
    assert!(events.iter().all(|e| e.get("actor_id").and_then(Value::as_str) == Some("individual:gil")), "as gil's own: {events:?}");
    let records = |s: &Session| s.telemetry().get("records").and_then(Value::as_list).unwrap().iter().filter(|x| x.get("intent").and_then(Value::as_str) == Some(id.as_str())).count();
    assert_eq!(records(&c), 0);
    c.report_outcome(&id, true, "OK").unwrap();
    assert_eq!(c.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("committed"), "and the outcome reaches the agency");
    assert_eq!(records(&c), 1, "and the telemetry");

    // The lease is revoked: the actor goes to another executor at a higher epoch.
    let (mut s, held) = with_a_held_intent();
    assert_eq!(held.get("id").and_then(Value::as_str), Some(id.as_str()), "the same run so far");
    let lease = |s: &Session| s.animus_kernel().unwrap().fidelity.leases.current("agent:gil").map(|l| (l.holder.clone(), l.epoch, l.active)).unwrap();
    assert_eq!(lease(&s), ("host:view".to_string(), 2, true));
    assert_eq!(s.claim("agent:gil", "host:other").unwrap().get("epoch").and_then(Value::as_int), Some(3));
    assert_eq!(lease(&s), ("host:other".to_string(), 3, true));
    let i = &s.animus_kernel().unwrap().intents[&id];
    assert_eq!((i.executor_id.as_str(), i.execution_epoch), ("host:view", 2), "the held intent is the revoked lease's");

    let save = s.save().unwrap();
    let (mut l, loaded) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert!(strs(&loaded, "mismatched").is_empty(), "{loaded:?}");
    assert_eq!(lease(&l), ("host:other".to_string(), 3, true), "the lease is restored at its epoch");
    assert_eq!(hashes(&l), hashes(&s));

    for (name, x) in [("the session that went on", &mut s), ("the loaded session", &mut l)] {
        let standing = |x: &Session| (hashes(x), json::encode(&x.provider_events("world", 0, 100_000).unwrap()), json::encode(&x.telemetry()), json::encode(&x.host_intents()), json::encode(&x.ownership()), lease(x), json::encode(x.save().unwrap().get("claimed").unwrap()));
        let rejections = |x: &Session| x.provider_events("agency", 0, 100_000).unwrap().get("events").and_then(Value::as_list).unwrap().iter().filter(|e| e.get("type").and_then(Value::as_str) == Some("outcome.rejected") && e.get("correlation_id").and_then(Value::as_str) == Some(id.as_str()) && e.get("payload").and_then(|p| p.get("reason")).and_then(Value::as_str) == Some("STALE_EPOCH")).count();
        let before = standing(x);
        assert_eq!(rejections(x), 0);

        // The agency: the stale executor's outcome, a success and a failure alike.
        for (ok, code) in [(true, "OK"), (false, "BLOCKED")] {
            let err = x.report_outcome(&id, ok, code).err().unwrap_or_else(|| panic!("{name}: the stale executor's outcome was committed"));
            assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
            assert!(err.message.contains("stale") && err.message.contains("host:view") && err.message.contains(&id), "{name}: {err}");
        }
        assert_eq!(rejections(x), 2, "{name}: the agency recorded each refusal");
        assert_eq!(x.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("running"), "{name}: the intent is not completed");

        // The world, through the session: the command that names the stale intent.
        let err = x.submit(&json::parse(&format!(r#"{{"intent":"{id}"}}"#)).unwrap()).err().unwrap_or_else(|| panic!("{name}: the stale intent was handed to the world"));
        assert_eq!(err.code, ErrorCode::NotAuthorised, "{name}: {err}");
        assert!(err.message.starts_with("STALE_EPOCH"), "{name}: {err}");
        assert_eq!((err.details.get("executor").and_then(Value::as_str), err.details.get("epoch").and_then(Value::as_int), err.details.get("lease_holder").and_then(Value::as_str), err.details.get("lease_epoch").and_then(Value::as_int)), (Some("host:view"), Some(2), Some("host:other"), Some(3)), "{name}: the refusal says whose lease it was and whose it is: {:?}", err.details);

        // So far the world was not asked: everything is as it was, the world's state hash with it.
        assert_eq!(standing(x), before, "{name}: the world, the agency, the narrative, the journal, the telemetry, the held intents, the authority map and the leases are as they were");

        // The world itself: a command for gil stamped with the revoked epoch.
        let world = x.edict_world().expect("EDICT is the world");
        assert!(world.validate_decision_epoch("individual:gil", "animus:example:alife", 1).is_ok(), "{name}: the world holds gil's decision lease");
        assert_eq!(world.validate_decision_epoch("individual:gil", "animus:example:alife", 2).err().map(|e| e.code), Some(ErrorCode::NotAuthorised), "{name}: and refuses another epoch");
        let stamped = x.submit(&json::parse(r#"{"id":"host:view:stale","type":"example:patrol","actor":"individual:gil","execution_epoch":2,"params":{"target":"site:north"}}"#).unwrap());
        let refused = match &stamped {
            Err(e) => (e.code, e.message.clone()),
            Ok(r) => (ErrorCode::parse(r.get("code").and_then(Value::as_str).unwrap_or("")).unwrap_or(ErrorCode::Internal), format!("{} {}", r.get("status").and_then(Value::as_str).unwrap_or(""), r.get("message").and_then(Value::as_str).unwrap_or(""))),
        };
        assert_eq!(refused.0, ErrorCode::NotAuthorised, "{name}: the world refuses the revoked epoch: {refused:?}");
        assert!(refused.1.contains("stale or revoked lease"), "{name}: {refused:?}");
        assert!(stamped.is_err() || stamped.as_ref().unwrap().get("status").and_then(Value::as_str) == Some("rejected"), "{name}: {stamped:?}");

        // The world committed nothing (its journal is as it was; what it keeps is its refusal of that operation), and
        // everything else is as it was. Nothing is committed for the stale lease at the next tick either.
        let (after, mut expected) = (standing(x), before.clone());
        expected.0.insert("world".into(), after.0["world"].clone());
        assert_eq!(after, expected, "{name}: the world's journal, the agency, the narrative, the telemetry, the held intents, the authority map and the leases are as they were");
        let r = step(x);
        assert!(committed_for(x, &id).is_empty() && committed_for(x, "host:view:stale").is_empty(), "{name}: the world commits nothing for the stale lease");
        assert!(!json::encode(r.get("world_events").unwrap()).contains("host:view:stale"));
        assert_eq!(records(x), 0, "{name}: and no outcome of it is in the telemetry");
        // A release is refused while the stale intent is open, and the claim stands as it was.
        assert_eq!(x.release("agent:gil").err().map(|e| e.code), Some(ErrorCode::PreconditionFailed), "{name}");
        assert_eq!(x.save().unwrap().get("claimed").and_then(|c| c.get("agent:gil")).and_then(Value::as_str), Some("host:other"), "{name}: a refused release leaves the claim as it was");
    }
    assert_eq!(hashes(&l), hashes(&s), "and the two sessions are still one run");
}
