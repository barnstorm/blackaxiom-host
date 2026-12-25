//! NX-02: multi-rate scheduling through the session (NEXUS §11). The world advances every logical tick the clock
//! owner authorizes; the agency and the narrative each take part at their own configured interval, or earlier when a
//! committed change the wake policy names requires it; and the authoritative results do not depend on how many
//! logical ticks the host covers in one of its frames.
//!
//! The run-time path is the session's public surface only: `set_schedule`, `set_wake_policy`, `wake`, `submit_at`,
//! `advance_to`, `step_tick`, `step_tick_as`, `save`, `load`. Run on the alife export
//! (tests/fixtures/alife/dist) with EDICT, ANIMUS and OMEN, and over the tests' own board world
//! (tests/support) where the world must misbehave.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

mod support;

use blackaxiom_host::Session;
use nexus::{json, ErrorCode, Tick, Value};
use support::Board;

const EXPORT: &str = "tests/fixtures/alife/dist";

fn export() -> String {
    let symbols = format!("{EXPORT}/alife.symbols.json");
    assert!(std::path::Path::new(&symbols).exists(), "the alife export is absent: {symbols}");
    EXPORT.to_string()
}

/// A session on the export with EDICT as the world, the actors' actions routed by their definitions' `performs`,
/// perceiving the setup, and the hearing as the narrative's graph.
fn open() -> Session {
    let mut s = Session::open(&export(), "alife", 1, None, &["example:hearing".to_string()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s
}

/// A session over the board: ANIMUS and OMEN from the alife export, the world slot the host's own.
fn open_board(board: &Board) -> Session {
    Session::open(&export(), "alife", 1, Some(board.world()), &["example:hearing".to_string()]).unwrap()
}

const FACT: &str = r#"{"id":"host:fact","type":"core:assert_fact","params":{"id":"fact:market_brawl","subject":"place:market","predicate":"brawl_by","value":"individual:ben"}}"#;
const BRAWL: &str = r#"{"id":"host:brawl","type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}}"#;
const BOARD_BRAWL: &str = r#"{"id":"host:brawl","type":"example:brawl","params":{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}"#;

fn command(text: &str) -> Value {
    json::parse(text).unwrap()
}

fn list<'a>(r: &'a Value, key: &str) -> &'a [Value] {
    r.get(key).and_then(Value::as_list).unwrap_or_else(|| panic!("the report holds {key}"))
}

fn part<'a>(r: &'a Value, name: &str) -> &'a Value {
    r.get("ran").and_then(|x| x.get(name)).unwrap_or_else(|| panic!("the report says what the {name} did: {:?}", r.get("ran")))
}

fn ran(r: &Value, name: &str) -> bool {
    part(r, name).get("ran").and_then(Value::as_bool).unwrap()
}

/// The sequences of the world events the agency was handed at B4 of a tick.
fn shown(r: &Value) -> Vec<i64> {
    part(r, "agency").get("shown").and_then(Value::as_list).unwrap().iter().filter_map(Value::as_int).collect()
}

/// What woke a part ahead of its interval at this tick, as the report says it.
fn woken_by(r: &Value, name: &str) -> Vec<String> {
    part(r, name).get("woken_by").and_then(Value::as_list).unwrap_or_else(|| panic!("the report says what woke the {name}: {:?}", part(r, name))).iter().filter_map(Value::as_str).map(str::to_string).collect()
}

fn sequences(r: &Value) -> Vec<i64> {
    list(r, "world_events").iter().filter_map(|e| e.get("sequence").and_then(Value::as_int)).collect()
}

fn epoch<'a>(r: &'a Value) -> Option<&'a Value> {
    r.get("narrative_epoch").filter(|e| **e != Value::Null)
}

fn epoch_int(r: &Value, key: &str) -> i64 {
    epoch(r).and_then(|e| e.get(key)).and_then(Value::as_int).unwrap_or_else(|| panic!("the narrative's epoch says {key}: {:?}", r.get("narrative_epoch")))
}

/// The world's whole journal through the contract: `(sequence, tick, type, event id)`.
fn journal(s: &Session) -> Vec<(i64, i64, String, String)> {
    let page = s.provider_events("world", 0, 100_000).unwrap();
    page.get("events").and_then(Value::as_list).unwrap().iter().map(|e| (e.get("sequence").and_then(Value::as_int).unwrap(), e.get("tick").and_then(Value::as_int).unwrap(), e.get("type").and_then(Value::as_str).unwrap().to_string(), e.get("event_id").and_then(Value::as_str).unwrap().to_string())).collect()
}

/// The actions a tick report shows the agency handing the world (the belief puts aside): `(operation id, action,
/// the status of the world's receipt)`.
fn submitted_actions(r: &Value) -> Vec<(String, String, String)> {
    list(r, "submitted")
        .iter()
        .filter_map(|x| {
            let i = x.get("intent")?;
            let action = i.get("action_type").and_then(Value::as_str)?;
            if action.starts_with("core:set_belief") {
                return None;
            }
            Some((i.get("operation_id").and_then(Value::as_str)?.to_string(), action.to_string(), x.get("receipt").and_then(|r| r.get("status")).and_then(Value::as_str)?.to_string()))
        })
        .collect()
}

/// NX-02.T1: "Three components with different configured intervals advance in one session without missing a
/// committed event or required boundary." The world (EDICT) advances every tick, the agency (ANIMUS) is configured to
/// take part every third and the narrative (OMEN) every second. Over the ticks after the export's setup up to the
/// first at which all three are due together again (the world stands at tick 1 when the session opens; ticks 2 to 12):
///
/// - every tick is authorized and committed by the world (B0, B1, B3), and the host is shown each committed event at
///   the tick that committed it, once;
/// - the agency is asked at B2 at its ticks and at no other, what it submits is committed by the world in that tick
///   (B3), and at each of its ticks it is handed at B4 every event committed since its last, in order, once: over the
///   run, the world's whole journal;
/// - the narrative's epoch runs at B5 at its ticks and at no other, at the world's committed tick, and over the run it
///   processes every committed event once; what it asks of the world is routed at B6 of the tick that made the
///   request, committed by the world at the next boundary, and the result returned to it at its next tick and not
///   before; its host task is published (B7).
///
/// A brawl is committed at tick 5, when neither the agency nor the narrative takes part: both must come to it at
/// their own next tick.
#[test]
fn three_components_with_different_intervals_advance_without_missing_events() {
    let mut s = open();
    assert_eq!(s.set_schedule("agency", 3, 0).unwrap().get("every_n_ticks").and_then(Value::as_int), Some(3));
    s.set_schedule("narrative", 2, 0).unwrap();
    assert_eq!(json::encode(&s.schedules()), r#"{"agency":{"every_n_ticks":3,"offset":0},"narrative":{"every_n_ticks":2,"offset":0}}"#);
    assert_eq!(s.set_schedule("agency", 0, 0).err().map(|e| e.code), Some(ErrorCode::InvalidSchema), "an interval is a positive number of ticks");
    assert_eq!(s.set_schedule("world", 2, 0).err().map(|e| e.code), Some(ErrorCode::InvalidSchema), "the world advances with the clock: only the agency and the narrative are scheduled");

    let (mut agency_ticks, mut narrative_ticks) = (Vec::new(), Vec::new());
    let (mut reported, mut all_shown): (Vec<i64>, Vec<i64>) = (Vec::new(), Vec::new());
    let mut processed = 0;
    let mut actions: Vec<(i64, String, String, String)> = Vec::new();
    let mut hold: Option<(String, i64)> = None; // the hold's operation id and the tick that routed it
    let mut hold_returned: Option<i64> = None;
    assert_eq!(s.tick(), 1, "the export's world has run its setup");
    for tick in 2..=12 {
        if tick == 5 {
            s.submit(&command(FACT)).unwrap();
            s.submit(&command(BRAWL)).unwrap();
        }
        let r = s.step_tick(tick, 1000).unwrap();
        // The world: every tick, to the authorized tick and no further.
        assert_eq!(r.get("tick").and_then(Value::as_int), Some(tick));
        assert_eq!(s.world_frontier().unwrap().tick, tick, "the world commits every authorized tick");
        let head = journal(&s);
        let committed_now: Vec<i64> = head.iter().filter(|e| e.0 > reported.last().copied().unwrap_or(0)).map(|e| e.0).collect();
        assert_eq!(sequences(&r), committed_now, "tick {tick}: the host is shown what this tick committed, once");
        reported.extend(sequences(&r));

        // The agency: every third tick.
        if ran(&r, "agency") {
            agency_ticks.push(tick);
            let owed: Vec<i64> = head.iter().filter(|e| e.0 > all_shown.last().copied().unwrap_or(0)).map(|e| e.0).collect();
            assert_eq!(shown(&r), owed, "tick {tick}: the agency is handed every event committed since its last tick, in order, once");
            all_shown.extend(shown(&r));
            for (id, action, status) in submitted_actions(&r) {
                actions.push((tick, id, action, status));
            }
        } else {
            assert!(shown(&r).is_empty() && list(&r, "submitted").is_empty() && list(&r, "refused").is_empty(), "tick {tick}: an agency that is not due is asked and shown nothing");
        }

        // The narrative: every second tick.
        if ran(&r, "narrative") {
            narrative_ticks.push(tick);
            assert_eq!(epoch_int(&r, "tick"), tick, "its epoch is at the world's committed tick");
            processed += epoch_int(&r, "events_processed");
            assert_eq!(processed, head.len() as i64, "tick {tick}: by now it has processed every committed event, once");
        } else {
            assert!(epoch(&r).is_none(), "tick {tick}: no epoch");
            assert!(list(&r, "routed_requests").is_empty() && list(&r, "narrative_requests").is_empty(), "tick {tick}: nothing is routed for a narrative that is not due");
        }
        for q in list(&r, "routed_requests") {
            let op = q.get("operation_id").and_then(Value::as_str).unwrap().to_string();
            match q.get("status").and_then(Value::as_str) {
                None => {
                    assert!(hold.is_none(), "one request");
                    assert!(epoch_int(&r, "requests_created") >= 1, "routed at B6 of the tick whose epoch made it");
                    hold = Some((op, tick));
                }
                Some(status) => {
                    assert_eq!((Some(op), status), (hold.as_ref().map(|h| h.0.clone()), "completed"));
                    hold_returned = Some(tick);
                }
            }
        }
    }
    assert_eq!(agency_ticks, [3, 6, 9, 12], "the agency's interval");
    assert_eq!(narrative_ticks, [2, 4, 6, 8, 10, 12], "the narrative's interval");
    let whole: Vec<i64> = journal(&s).iter().map(|e| e.0).collect();
    assert!(whole.len() > 10, "the run committed events at the world: {}", whole.len());
    assert_eq!(reported, whole, "the host missed no committed event and saw none twice");
    assert_eq!(all_shown, whole, "nor did the agency");
    assert_eq!(processed, whole.len() as i64, "nor did the narrative");

    // The brawl of tick 5, when neither took part: each came to it at its own next tick.
    let brawl = journal(&s).into_iter().find(|e| e.2 == "example:brawl").expect("the brawl is in the journal");
    assert_eq!(brawl.1, 5);
    let (routed_op, routed_tick) = hold.expect("the hearing asked for its witness to be held");
    assert_eq!(routed_tick, 6, "the narrative's next tick after the brawl");
    // (The export's setup places a hold of its own at tick 1; the hearing's is the one the world commits for the
    // routed request, which carries the request's operation id.)
    let page = s.provider_events("world", 0, 100_000).unwrap();
    let held: Vec<i64> = page.get("events").and_then(Value::as_list).unwrap().iter().filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some(routed_op.as_str())).map(|e| e.get("tick").and_then(Value::as_int).unwrap()).collect();
    assert_eq!(held, [7], "the world commits the hold at the next boundary, once");
    assert_eq!(journal(&s).iter().filter(|e| e.2 == "hold.placed" && e.1 > 1).count(), 1, "and no other hold is placed in the run");
    assert_eq!(hold_returned, Some(8), "and its result returns at the narrative's next tick, not before ({routed_op})");
    assert!(s.narrative_requests().iter().any(|q| q.get("target_adapter").and_then(Value::as_str) == Some("host") && q.get("graph_id").and_then(Value::as_str) == Some("example:hearing")), "the hearing's host task is published");

    // What the agency submitted at its ticks the world committed, and every outcome reached it.
    let intents: Vec<_> = actions.iter().filter(|a| a.1.starts_with("intent.")).collect();
    assert!(intents.len() >= 4 && intents.iter().any(|a| a.0 > 3), "the actors acted at the agency's ticks, the first and later ones: {actions:?}");
    let all = s.provider_events("world", 0, 100_000).unwrap();
    for (tick, id, action, status) in &actions {
        assert!([3, 6, 9, 12].contains(tick), "{id}: submitted at a tick of the agency's");
        assert!(status == "completed" || status == "failed", "{id} ({action}, tick {tick}): the world answered it in the tick it was submitted in: {status}");
        if !id.starts_with("intent.") {
            continue; // the kernel's own puts (goals): answered, with no intent for the actor to hold an outcome of
        }
        let state = s.explain(id).unwrap().get("state").and_then(Value::as_str).map(str::to_string);
        assert_eq!(state.as_deref(), Some(if status == "completed" { "committed" } else { "failed" }), "{id} ({action}, tick {tick}): the outcome reached the agency");
        let committed: Vec<i64> = all.get("events").and_then(Value::as_list).unwrap().iter().filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some(id.as_str())).map(|e| e.get("tick").and_then(Value::as_int).unwrap()).collect();
        if status == "completed" {
            assert!(!committed.is_empty() && committed.iter().all(|t| t == tick), "{id} ({action}): committed by the world in the tick it was submitted in: {committed:?}");
        } else {
            assert!(committed.is_empty(), "{id} ({action}): a failed action commits nothing");
        }
    }
}

/// NX-02.T2: "A change that requires an earlier evaluation wakes the affected component according to the policy."
/// Both parts are configured to take part every seventh tick. The policy says which committed world events require
/// an earlier evaluation of which part: a brawl requires the narrative's, an asserted fact the agency's. A brawl is
/// committed at tick 3 and the narrative, and not the agency, takes part at tick 4, where its epoch selects the
/// hearing three ticks before its interval would have; a fact is committed at tick 5 and the agency, and not the
/// narrative, takes part at tick 6, is handed every event it waited for and decides. An event the policy does not
/// name wakes nobody, a wake does not move the interval (both take part at 7), and the run without the policy has
/// neither part take part before tick 7. The host's own wake does the same for the next tick.
#[test]
fn a_change_requiring_earlier_evaluation_wakes_the_affected_component() {
    let configure = |s: &mut Session| {
        s.set_schedule("agency", 7, 0).unwrap();
        s.set_schedule("narrative", 7, 0).unwrap();
    };
    let (mut s, mut plain) = (open(), open());
    configure(&mut s);
    configure(&mut plain);
    s.set_wake_policy("narrative", &["example:brawl".to_string()]).unwrap();
    s.set_wake_policy("agency", &["fact.asserted".to_string()]).unwrap();
    assert_eq!(json::encode(&s.wake_policy()), r#"{"agency":["fact.asserted"],"narrative":["example:brawl"]}"#);
    assert_eq!(s.set_wake_policy("world", &[]).err().map(|e| e.code), Some(ErrorCode::InvalidSchema));

    let mut reports = Vec::new();
    let mut plain_reports = Vec::new();
    for tick in 2..=8 {
        for x in [&mut s, &mut plain] {
            if tick == 3 {
                x.submit(&command(BRAWL)).unwrap();
            }
            if tick == 5 {
                x.submit(&command(FACT)).unwrap();
            }
        }
        reports.push(s.step_tick(tick, 1000).unwrap());
        plain_reports.push(plain.step_tick(tick, 1000).unwrap());
    }
    let at = |tick: usize| &reports[tick - 2];
    let plain_at = |tick: usize| &plain_reports[tick - 2];
    let took_part = |rs: &[Value], name: &str| rs.iter().filter(|r| ran(r, name)).map(|r| r.get("tick").and_then(Value::as_int).unwrap()).collect::<Vec<_>>();
    assert_eq!(took_part(&plain_reports, "narrative"), [7], "without the policy the narrative waits for its interval");
    assert_eq!(took_part(&plain_reports, "agency"), [7], "and so does the agency");
    assert_eq!(took_part(&reports, "narrative"), [4, 7], "the brawl of tick 3 wakes the narrative for tick 4; its interval stands");
    assert_eq!(took_part(&reports, "agency"), [6, 7], "the fact of tick 5 wakes the agency for tick 6; its interval stands");

    // The narrative, woken by the brawl.
    let brawl = journal(&s).into_iter().find(|e| e.2 == "example:brawl").unwrap();
    assert_eq!(brawl.1, 3);
    assert_eq!(woken_by(at(4), "narrative"), [format!("example:brawl {}", brawl.3)], "the report names the change that woke it");
    assert!(epoch_int(at(4), "occurrences_selected") >= 1 && epoch_int(at(4), "requests_created") >= 1, "woken, it evaluates the hearing at tick 4: {:?}", at(4).get("narrative_epoch"));
    assert_eq!(epoch_int(at(4), "tick"), 4);
    assert!(epoch(plain_at(4)).is_none(), "the run without the policy has no epoch at tick 4");
    assert_eq!(epoch_int(plain_at(7), "occurrences_selected"), epoch_int(at(4), "occurrences_selected"), "it comes to the same hearing only at its interval");
    assert!(woken_by(at(7), "narrative").is_empty() && woken_by(at(7), "agency").is_empty(), "at 7 both take part on their interval, woken by nothing");

    // The agency, woken by the fact.
    let fact = journal(&s).into_iter().find(|e| e.2 == "fact.asserted").unwrap();
    assert_eq!(fact.1, 5);
    assert_eq!(woken_by(at(6), "agency"), [format!("fact.asserted {}", fact.3)]);
    let owed: Vec<i64> = journal(&s).iter().filter(|e| e.1 <= 6).map(|e| e.0).collect();
    assert_eq!(shown(at(6)), owed, "woken, it is handed every event committed up to tick 6, in order, once");
    assert!(!list(at(6), "submitted").is_empty(), "and decides: {:?}", at(6).get("submitted"));
    assert!(list(plain_at(6), "submitted").is_empty(), "the run without the policy decides nothing at tick 6");

    // Each wake reaches the part the policy names for the change, and no other.
    assert!(!ran(at(4), "agency"), "the brawl is not the agency's to be woken by");
    assert!(!ran(at(6), "narrative"), "nor the fact the narrative's");
    for quiet in [2, 3, 5, 8] {
        assert!(!ran(at(quiet), "agency") && !ran(at(quiet), "narrative"), "tick {quiet}: what the policy does not name wakes nobody");
    }
    let other: Vec<_> = journal(&s).into_iter().filter(|e| e.2 != "example:brawl" && e.2 != "fact.asserted" && e.1 >= 2).collect();
    assert!(!other.is_empty(), "(the world did commit events of other types, which woke nobody)");

    // The host's own wake: the part takes part at the next tick, whatever its interval.
    s.wake("agency", "the player spoke to a guard").unwrap();
    assert_eq!(s.wake("world", "no").err().map(|e| e.code), Some(ErrorCode::InvalidSchema));
    let r9 = s.step_tick(9, 1000).unwrap();
    assert!(ran(&r9, "agency") && !ran(&r9, "narrative"));
    assert_eq!(woken_by(&r9, "agency"), ["the player spoke to a guard"]);
    let r10 = s.step_tick(10, 1000).unwrap();
    assert!(!ran(&r10, "agency"), "one wake, one tick");
}

/// NX-02.T2, the wake as session state: a wake the policy raised is owed to the part until the tick it is for
/// commits. It survives a save made before that tick (the loaded session wakes the part as the original does) and a
/// tick that fails (the retry wakes it).
#[test]
fn a_wake_is_owed_through_a_save_and_a_failed_tick() {
    let board = Board::new();
    let mut s = open_board(&board);
    s.set_schedule("agency", 6, 0).unwrap();
    s.set_schedule("narrative", 6, 0).unwrap();
    s.set_wake_policy("narrative", &["example:brawl".to_string()]).unwrap();
    s.step_tick(1, 1000).unwrap();
    s.submit(&command(BOARD_BRAWL)).unwrap();
    let r2 = s.step_tick(2, 1000).unwrap();
    assert!(!ran(&r2, "narrative"));
    assert_eq!(board.notes("example:brawl").len(), 1);

    // A save between the change and the tick it wakes the narrative for.
    let twin = Board::new();
    let (mut l, _) = Session::load(&export(), "alife", &s.save().unwrap(), Some(twin.world()), false).unwrap();
    assert_eq!(json::encode(&l.schedules()), json::encode(&s.schedules()), "the intervals are in the save");
    assert_eq!(json::encode(&l.wake_policy()), json::encode(&s.wake_policy()), "and the policy");
    let rl = l.step_tick(3, 1000).unwrap();
    assert!(ran(&rl, "narrative") && !ran(&rl, "agency"), "the loaded session owes the narrative its wake");
    assert_eq!(epoch_int(&rl, "occurrences_selected"), 1);

    // The tick the wake is for fails: the retry wakes it all the same.
    board.fail_next_advance();
    assert_eq!(s.step_tick(3, 1000).err().map(|e| e.code), Some(ErrorCode::ProviderUnavailable));
    let r3 = s.step_tick(3, 1000).unwrap();
    assert!(ran(&r3, "narrative") && !ran(&r3, "agency"), "the wake was not spent on the tick that failed");
    assert_eq!(woken_by(&r3, "narrative").len(), 1);
    assert_eq!(r3.get("narrative_epoch"), rl.get("narrative_epoch"), "the same evaluation as the loaded session's");
    assert_eq!(s.state_hashes().get("narrative"), l.state_hashes().get("narrative"));
    let r4 = s.step_tick(4, 1000).unwrap();
    assert!(!ran(&r4, "narrative"), "one wake, one tick");
}

/// NX-02.T2 and rule 2 (one copy of a state): the wakes owed are the composition's alone (`Composition::wake`, kept
/// through a failed tick and in its checkpoint). A save holds them once, in the coordinator's component, and the
/// session's own block names none; a save written while the session kept its own copy (`pending_wakes` beside the
/// coordinator's) reads as before, and each wake is owed once, not twice.
#[test]
fn a_save_holds_the_wakes_owed_once_in_the_coordinator_component() {
    let board = Board::new();
    let mut s = open_board(&board);
    s.set_schedule("agency", 6, 0).unwrap();
    s.set_schedule("narrative", 6, 0).unwrap();
    s.set_wake_policy("narrative", &["example:brawl".to_string()]).unwrap();
    s.step_tick(1, 1000).unwrap();
    s.submit(&command(BOARD_BRAWL)).unwrap();
    s.step_tick(2, 1000).unwrap();
    s.wake("narrative", "host:look").unwrap();
    s.wake("agency", "host:look").unwrap();
    let save = s.save().unwrap();

    assert!(save.get("pending_wakes").is_none(), "the session keeps no copy of the wakes owed: {:?}", save.get("pending_wakes"));
    let manifest = json::parse(save.get("checkpoint").and_then(Value::as_str).unwrap()).unwrap();
    let components = manifest.get("body").and_then(|b| b.get("components")).and_then(Value::as_map).unwrap();
    let coordinator = components.get("host:alife").expect("the coordinator's component, under the session id");
    let wakes = coordinator.get("payload").and_then(|p| p.get("wakes")).and_then(Value::as_map).unwrap();
    let reasons = |part: &str| -> Vec<String> { wakes.get(part).and_then(Value::as_list).unwrap_or(&[]).iter().filter_map(Value::as_str).map(str::to_string).collect() };
    let narrative = reasons("narrative");
    assert_eq!(narrative.len(), 2, "the policy's wake and the host's, each once: {narrative:?}");
    assert!(narrative[0].starts_with("example:brawl ") && narrative[1] == "host:look", "{narrative:?}");
    assert_eq!(reasons("agency"), vec!["host:look".to_string()]);
    // No other component holds a wake.
    for (id, c) in components {
        if id != "host:alife" {
            assert!(!json::encode(c).contains("host:look"), "{id} holds no wake");
        }
    }

    // A save from before, whose block named the same wakes again: each is owed once, and spent by one tick.
    let mut older = save.clone();
    if let Value::Map(m) = &mut older {
        m.insert("pending_wakes".into(), Value::map([("narrative", Value::List(narrative.iter().map(|r| r.as_str().into()).collect())), ("agency", Value::List(vec!["host:look".into()]))]));
    }
    for block in [&save, &older] {
        let twin = Board::new();
        let (mut l, _) = Session::load(&export(), "alife", block, Some(twin.world()), false).unwrap();
        let r3 = l.step_tick(3, 1000).unwrap();
        assert!(ran(&r3, "narrative") && ran(&r3, "agency"), "both woken at the next tick");
        assert_eq!(woken_by(&r3, "narrative"), narrative, "each reason once");
        assert_eq!(woken_by(&r3, "agency"), vec!["host:look".to_string()]);
        let r4 = l.step_tick(4, 1000).unwrap();
        assert!(!ran(&r4, "narrative") && !ran(&r4, "agency"), "one wake, one tick");
        let after = json::parse(l.save().unwrap().get("checkpoint").and_then(Value::as_str).unwrap()).unwrap();
        let left = after.get("body").and_then(|b| b.get("components")).and_then(|c| c.get("host:alife")).and_then(|c| c.get("payload")).and_then(|p| p.get("wakes")).cloned();
        assert_eq!(left.map(|w| json::encode(&w)), Some("{}".to_string()), "nothing owed once spent");
    }
}

/// NX-02.T2 and rule 2: a wake owed to a part the host holds out (NEXUS §20; I-23) is the composition's to keep until a
/// tick the part takes part in. The session owes nothing again of its own: the policy's wake for the brawl and the
/// host's wake, owed to the narrative while it is suspended, stay owed in the coordinator's checkpoint through every
/// tick it is held out (none journaled as spent, `woken_by` empty), through a save and a load, and are spent at its first
/// tick back, each once; the agency, held out of nothing, is woken by its own wake at the tick it is given for.
#[test]
fn a_wake_owed_to_a_held_out_narrative_is_spent_at_its_first_tick_back() {
    let board = Board::new();
    let mut s = open_board(&board);
    s.set_schedule("agency", 10, 0).unwrap();
    s.set_schedule("narrative", 10, 0).unwrap();
    s.set_wake_policy("narrative", &["example:brawl".to_string()]).unwrap();
    s.step_tick(1, 1000).unwrap();
    s.submit(&command(BOARD_BRAWL)).unwrap();
    let r2 = s.step_tick(2, 1000).unwrap();
    assert!(!ran(&r2, "narrative") && board.notes("example:brawl").len() == 1, "the brawl is committed at tick 2, which the narrative is not due for");
    s.wake("narrative", "host:look").unwrap();
    s.suspend_part("narrative").unwrap();
    let owed = |x: &Session, part: &str| -> Vec<String> {
        let cp = json::parse(x.save().unwrap().get("checkpoint").and_then(Value::as_str).unwrap()).unwrap();
        let wakes = cp.get("body").and_then(|b| b.get("components")).and_then(|c| c.get("host:alife")).and_then(|c| c.get("payload")).and_then(|p| p.get("wakes")).cloned().unwrap_or(Value::Null);
        wakes.get(part).and_then(Value::as_list).unwrap_or(&[]).iter().filter_map(Value::as_str).map(str::to_string).collect()
    };
    let narrative = owed(&s, "narrative");
    assert_eq!(narrative.len(), 2, "the policy's wake and the host's: {narrative:?}");
    assert!(narrative[0].starts_with("example:brawl ") && narrative[1] == "host:look", "{narrative:?}");
    // Each tick's `woken_by` is what the composition journaled as spent at it (`coordinator.part_woken`).
    let mut spent: Vec<(String, Tick)> = Vec::new();
    let note = |spent: &mut Vec<(String, Tick)>, r: &Value, t: Tick| {
        for p in ["agency", "narrative"] {
            if !woken_by(r, p).is_empty() {
                spent.push((p.to_string(), t));
            }
        }
    };
    for t in 3..=5 {
        if t == 4 {
            s.wake("agency", "host:look").unwrap();
        }
        let r = s.step_tick(t, 1000).unwrap();
        note(&mut spent, &r, t);
        assert!(!ran(&r, "narrative") && woken_by(&r, "narrative").is_empty(), "tick {t}: the narrative is held out and not woken");
        assert_eq!(ran(&r, "agency"), t == 4, "tick {t}: the agency runs only when woken");
        if t == 4 {
            assert_eq!(woken_by(&r, "agency"), vec!["host:look".to_string()], "its own wake, at the next tick");
        }
        assert_eq!(owed(&s, "narrative"), narrative, "tick {t}: the narrative's wakes are still owed, each once");
    }
    assert_eq!(spent, vec![("agency".to_string(), 4)], "no wake of the narrative's is journaled as spent while it is out");

    // Through a save and a load, and back: the first tick it takes part in spends them, each once.
    let twin = Board::new();
    let (mut l, _) = Session::load(&export(), "alife", &s.save().unwrap(), Some(twin.world()), false).unwrap();
    for x in [&mut s, &mut l] {
        assert_eq!(x.suspended_parts(), ["narrative"]);
        x.resume_part("narrative").unwrap();
        let r6 = x.step_tick(6, 1000).unwrap();
        note(&mut spent, &r6, 6);
        assert!(ran(&r6, "narrative"), "woken at its first tick back");
        assert_eq!(woken_by(&r6, "narrative"), narrative, "by both wakes, each once");
        assert_eq!(epoch_int(&r6, "tick"), 6, "its epoch evaluates the world at tick 6: {:?}", r6.get("narrative_epoch"));
        let r7 = x.step_tick(7, 1000).unwrap();
        note(&mut spent, &r7, 7);
        assert!(!ran(&r7, "narrative"), "one wake, one tick");
        assert!(owed(x, "narrative").is_empty(), "nothing owed once spent");
    }
    assert_eq!(spent, vec![("agency".to_string(), 4), ("narrative".to_string(), 6), ("narrative".to_string(), 6)], "the original and the loaded session each spend the narrative's wakes at tick 6 and nothing at 7");
}

/// The commands of the input schedule of the frame-rate test: `(due tick, command)`.
fn input_schedule() -> Vec<(i64, Value)> {
    vec![
        (4, command(FACT)),
        (4, command(BRAWL)),
        (9, command(r#"{"id":"host:fact:2","type":"core:assert_fact","params":{"id":"fact:yard_quiet","subject":"place:yard","predicate":"quiet","value":true}}"#)),
        (13, command(r#"{"id":"host:brawl:2","type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:ada","record":"fact:market_brawl"}}}"#)),
    ]
}

/// The last tick of the frame-rate runs: twenty logical ticks after the export's setup (ticks 2 to 21).
const LAST: i64 = 21;

/// A run to tick 21 in frames of the given numbers of logical ticks (the last frame cut at 21): every per-tick
/// report, in order, and the session.
fn run_in_frames(frames: &[i64], configure: &dyn Fn(&mut Session)) -> (Vec<Value>, Session) {
    let mut s = open();
    configure(&mut s);
    for (tick, c) in input_schedule() {
        s.submit_at(tick, &c).unwrap();
    }
    let mut reports = Vec::new();
    let mut frame = frames.iter().cycle();
    while s.tick() < LAST {
        let from = s.tick();
        let target = (from + frame.next().unwrap()).min(LAST);
        let page = s.advance_to(target, 1000).unwrap();
        let page = page.as_list().expect("one report for each logical tick of the frame").to_vec();
        assert_eq!(page.iter().map(|r| r.get("tick").and_then(Value::as_int).unwrap()).collect::<Vec<_>>(), (from + 1..=target).collect::<Vec<_>>(), "a frame runs every logical tick it covers, in order");
        reports.extend(page);
    }
    (reports, s)
}

/// NX-02.T3, first sentence: "Different host frame rates and equivalent input schedules produce equivalent
/// authoritative results." One export, one seed, one input schedule (commands due at logical ticks 4, 9 and 13), and
/// five hosts: one that covers one logical tick a frame, one two, one five, one whose frames are uneven and one that
/// covers the whole run in a single frame. Each runs twenty ticks, with the agency and the narrative at every tick, and again with the agency every third tick, the
/// narrative every second and a wake policy. Every host's run is the same run: the same report for each logical
/// tick, the same world journal, the same state of the world, the agency and the narrative, the same outcomes. And a
/// host that gives the same commands by hand, each just before the tick it is due at, has that run too.
///
/// Second sentence: "The scheduler does not permit a component to read beyond its authorized frontier." In every
/// report of every run the world's frontier is the authorized tick, no event of a later tick is reported or handed to
/// the agency, and the narrative's epoch is at the authorized tick.
#[test]
fn different_host_step_schedules_produce_equivalent_authoritative_results() {
    let every_tick: &dyn Fn(&mut Session) = &|_| {};
    let multi_rate: &dyn Fn(&mut Session) = &|s| {
        s.set_schedule("agency", 3, 0).unwrap();
        s.set_schedule("narrative", 2, 1).unwrap();
        s.set_wake_policy("narrative", &["example:brawl".to_string()]).unwrap();
        s.set_wake_policy("agency", &["fact.asserted".to_string()]).unwrap();
    };
    for (name, configure) in [("every tick", every_tick), ("multi-rate", multi_rate)] {
        let (reports, one) = run_in_frames(&[1], configure);
        assert_eq!(reports.len(), 20);
        let authoritative = |s: &Session| (json::encode(&s.state_hashes()), json::encode(&s.provider_events("world", 0, 100_000).unwrap()), json::encode(&s.provider_events("narrative", 0, 100_000).unwrap()), json::encode(&s.telemetry()), s.tick());
        let reference = authoritative(&one);
        assert!(journal(&one).iter().filter(|e| e.2 == "example:brawl").map(|e| e.1).collect::<Vec<_>>() == [4, 13], "{name}: the scheduled commands were committed at their ticks");
        assert!(journal(&one).iter().any(|e| e.2 == "hold.placed"), "{name}: the run has a development in it");
        assert!(reports.iter().any(|r| !list(r, "submitted").is_empty()), "{name}: and decisions");
        for frames in [&[2][..], &[5], &[3, 1, 4, 1, 5, 9, 2, 6], &[20]] {
            let (other, session) = run_in_frames(frames, configure);
            assert_eq!(other.len(), reports.len());
            for (i, (a, b)) in reports.iter().zip(&other).enumerate() {
                assert_eq!(json::encode(a), json::encode(b), "{name}, frames of {frames:?}: the report of tick {}", i + 2);
            }
            assert_eq!(authoritative(&session), reference, "{name}, frames of {frames:?}: the same world, agency and narrative, the same journals and outcomes");
        }

        // The same input schedule given by hand: each command submitted just before the tick it is due at.
        let mut by_hand = open();
        configure(&mut by_hand);
        let mut hand_reports = Vec::new();
        for tick in 2..=LAST {
            for (_, c) in input_schedule().into_iter().filter(|(due, _)| *due == tick) {
                by_hand.submit(&c).unwrap();
            }
            hand_reports.push(by_hand.step_tick(tick, 1000).unwrap());
        }
        assert_eq!(json::encode(&Value::List(hand_reports)), json::encode(&Value::List(reports.clone())), "{name}: an equivalent input schedule, the same reports");
        assert_eq!(authoritative(&by_hand), reference, "{name}: and the same authoritative results");

        // A host that stops in the middle of the run, saves and loads: the intervals, the wake policy, the wakes owed
        // and the commands still waiting for their tick are in the save, and the loaded run ends where the others do.
        let mut first_half = open();
        configure(&mut first_half);
        for (tick, c) in input_schedule() {
            first_half.submit_at(tick, &c).unwrap();
        }
        first_half.advance_to(8, 1000).unwrap();
        assert_eq!(first_half.due_commands().as_list().map(|l| l.iter().map(|d| d.get("tick").and_then(Value::as_int).unwrap()).collect::<Vec<_>>()), Some(vec![9, 13]), "{name}: two commands still wait for their ticks");
        let (mut loaded, _) = Session::load(&export(), "alife", &first_half.save().unwrap(), None, false).unwrap();
        assert_eq!(json::encode(&loaded.due_commands()), json::encode(&first_half.due_commands()));
        assert_eq!(json::encode(&loaded.schedules()), json::encode(&first_half.schedules()));
        loaded.advance_to(LAST, 1000).unwrap();
        assert_eq!(authoritative(&loaded), reference, "{name}: saved at tick 8 and loaded, the run ends as every other");

        // No component reads beyond the authorized frontier.
        let ticks: std::collections::BTreeMap<i64, i64> = journal(&one).iter().map(|e| (e.0, e.1)).collect();
        for (i, r) in reports.iter().enumerate() {
            let tick = i as i64 + 2;
            assert_eq!(r.get("world_frontier").and_then(|f| f.get("tick")).and_then(Value::as_int), Some(tick), "{name}: the world is at the authorized tick");
            assert!(sequences(r).iter().chain(shown(r).iter()).all(|q| ticks[q] <= tick), "{name}, tick {tick}: no event of a later tick is reported or handed to the agency");
            if let Some(e) = epoch(r) {
                assert_eq!(e.get("tick").and_then(Value::as_int), Some(tick), "{name}: the narrative evaluates at the authorized tick");
            }
        }
    }
}

/// NX-02.T3, second sentence, where a component tries: "The scheduler does not permit a component to read beyond
/// its authorized frontier." NEXUS §11: "The clock owner shall authorize each target logical tick. Other services
/// shall not advance it independently."
///
/// - Only the clock owner authorizes a tick: a tick called for in another service's name is refused and nothing
///   moves.
/// - A command scheduled for a tick is not given to the world before the clock authorizes that tick.
/// - A world that runs past the authorized tick is refused: the tick does not commit, the agency and the narrative
///   are asked nothing more, shown nothing of what lies beyond, and keep their state, their cursors and the authority
///   map; when the clock authorizes the tick the world has reached, they are shown each event once and go on.
#[test]
fn no_component_advances_or_reads_beyond_the_authorized_tick() {
    let board = Board::new();
    let mut s = open_board(&board);
    assert_eq!(s.describe().get("clock").and_then(Value::as_str), Some("host:clock"), "the session's clock owner");
    s.advance_to(2, 1000).unwrap();
    let standing = |s: &Session| (json::encode(&s.state_hashes()), json::encode(&s.ownership()), s.tick());

    // Another service calls for a tick.
    let before = standing(&s);
    for caller in ["omen:alife", "animus:example:alife", "host:board"] {
        let err = s.step_tick_as(caller, 3, 1000).err().expect("only the clock owner authorizes a tick");
        assert_eq!(err.code, ErrorCode::NotAuthorised, "{caller}: {err}");
    }
    assert_eq!(standing(&s), before, "nothing moved");
    assert_eq!(board.0.borrow().tick, 2);

    // A scheduled command waits for its tick.
    s.submit_at(5, &command(BOARD_BRAWL)).unwrap();
    assert_eq!(s.submit_at(2, &command(BOARD_BRAWL)).err().map(|e| e.code), Some(ErrorCode::PreconditionFailed), "a tick already committed is not a tick to schedule for");
    s.advance_to(4, 1000).unwrap();
    assert!(board.handed_by("host:game").iter().all(|i| i.action_type != "example:brawl"), "the board is not handed the command before tick 5 is authorized");

    // The world runs past the authorized tick.
    let before = standing(&s);
    let (reads, queries) = (board.0.borrow().reads.len(), board.0.borrow().queries.len());
    board.overshoot_next_advance(2);
    let err = s.advance_to(5, 1000).err().expect("a world beyond the authorized tick is refused");
    assert_eq!(err.code, ErrorCode::InvalidTransition, "{err}");
    assert_eq!(board.0.borrow().tick, 7, "the board ran on to tick 7");
    let beyond: Vec<i64> = board.0.borrow().journal.iter().filter(|e| e.tick > 5).map(|e| e.sequence as i64).collect();
    assert!(!beyond.is_empty(), "and committed events there");
    let agency_reads_at_b2 = board.0.borrow().reads.len() - reads;
    assert!(board.0.borrow().reads[reads..].iter().all(|(_, at)| *at <= 4) && board.0.borrow().queries[queries..].iter().all(|(_, at)| *at <= 4), "nothing was read from the board once it stood beyond the authorized tick ({agency_reads_at_b2} reads before it)");
    let after = standing(&s);
    assert_eq!((after.0.clone(), after.1.clone()), ({
        // The board's own state moved (it ran on); the agency's and the narrative's did not.
        let mut h = json::parse(&before.0).unwrap();
        if let Value::Map(m) = &mut h {
            m.insert("world".into(), s.state_hashes().get("world").cloned().unwrap());
        }
        json::encode(&h)
    }, before.1.clone()), "the agency, the narrative and the authority map are as they were");

    // The clock authorizes the tick the world has reached: each event once, and the session goes on.
    let page = s.advance_to(8, 1000).unwrap();
    let page = page.as_list().unwrap();
    assert_eq!(page.iter().map(|r| r.get("tick").and_then(Value::as_int).unwrap()).collect::<Vec<_>>(), [7, 8], "the next tick that can commit is the world's own, then the clock's");
    let all: Vec<i64> = board.0.borrow().journal.iter().map(|e| e.sequence as i64).collect();
    let shown_now: Vec<i64> = page.iter().flat_map(|r| shown(r)).collect();
    assert!(beyond.iter().all(|q| shown_now.iter().filter(|x| *x == q).count() == 1), "the agency is shown what the world committed beyond, once it is authorized, once: {shown_now:?}");
    assert_eq!(page.iter().map(epoch_processed).sum::<i64>() + processed_before(&board, &shown_now, &all), all.len() as i64, "and the narrative processes each event once");
    assert_eq!(s.tick(), 8);
}

fn epoch_processed(r: &Value) -> i64 {
    epoch(r).and_then(|e| e.get("events_processed")).and_then(Value::as_int).unwrap_or(0)
}

/// The events committed before the first of `shown_now`: what the narrative had processed before the recovery.
fn processed_before(_board: &Board, shown_now: &[i64], all: &[i64]) -> i64 {
    let first = shown_now.first().copied().unwrap_or(i64::MAX);
    all.iter().filter(|q| **q < first).count() as i64
}

/// SYS-R02.T5 (NEXUS §11, §20; I-20):
/// A long-running mixed-rate session (world every tick, agency every 3 ticks, narrative every 5 ticks, wake
/// policy active, periodic due/host commands and outcomes) enforces retention, queue depth, and work budgets
/// without runaway growth or silent drops.
#[test]
fn sys_r02_t5_long_running_mixed_rate_run_stays_within_retention_queue_work_and_memory_budgets() {
    use blackaxiom_host::SessionLimits;

    let mut s = open();
    s.set_schedule("agency", 3, 0).unwrap();
    s.set_schedule("narrative", 5, 0).unwrap();
    s.set_wake_policy("narrative", &["example:brawl".to_string()]).unwrap();
    let limits = SessionLimits {
        max_due_commands: 16,
        max_host_commands: 16,
        max_retained_outcomes: 32,
    };
    s.set_limits(limits).unwrap();
    s.set_coordinator_limits(64, 64).unwrap();
    assert_eq!(s.limits(), limits);

    let total_ticks: Tick = 600;
    let mut mid_save_len = 0usize;
    let mut agency_runs = 0u64;
    let mut narrative_runs = 0u64;
    let mut prev_cursor = 0i64;

    for tick in 2..=total_ticks {
        if tick % 25 == 0 {
            s.submit(&command(&format!(
                r#"{{"id":"host:long:{tick}","type":"core:set_attr","params":{{"entity":"place:market","key":"pulse","value":{tick}}}}}"#
            )))
            .unwrap();
        }
        if tick + 3 <= total_ticks && tick % 40 == 0 {
            s.submit_at(
                tick + 3,
                &command(&format!(
                    r#"{{"id":"host:due:{tick}","type":"core:set_attr","params":{{"entity":"place:market","key":"scheduled","value":{tick}}}}}"#
                )),
            )
            .unwrap();
        }
        let r = s.step_tick(tick, 256).unwrap();
        if ran(&r, "agency") {
            agency_runs += 1;
        }
        if ran(&r, "narrative") {
            narrative_runs += 1;
        }
        let cursor = s.world_frontier().unwrap().cursor as i64;
        assert!(cursor >= prev_cursor, "world cursor monotonic at tick {tick}");
        prev_cursor = cursor;

        // Enforce queue & retention bounds throughout the run.
        let due_len = s.due_commands().as_list().unwrap().len();
        assert!(due_len <= limits.max_due_commands, "tick {tick}: due_commands {due_len} exceeded budget");
        let rec_len = s.telemetry().get("records").and_then(Value::as_list).unwrap().len();
        assert!(rec_len <= limits.max_retained_outcomes, "tick {tick}: retained outcomes {rec_len} exceeded budget");

        if tick == 300 {
            mid_save_len = json::encode(&s.save().unwrap()).len();
        }
    }

    assert!(agency_runs >= 190 && agency_runs <= 210, "agency ran at 3-tick cadence: {agency_runs}");
    assert!(narrative_runs >= 115 && narrative_runs <= 130, "narrative ran at 5-tick cadence: {narrative_runs}");
    let final_rec_len = s.telemetry().get("records").and_then(Value::as_list).unwrap().len();
    assert!(final_rec_len <= limits.max_retained_outcomes, "final telemetry bounded: {final_rec_len}");
    assert!(s.due_commands().as_list().unwrap().is_empty(), "all due commands drained cleanly without silent drop");

    // Verify excess due_commands are rejected with WORK_LIMIT_REACHED without silent drop.
    for i in 0..limits.max_due_commands {
        s.submit_at(
            total_ticks + 10 + i as i64,
            &command(&format!(r#"{{"id":"host:cap:{i}","type":"core:set_attr","params":{{"entity":"place:market","key":"k","value":{i}}}}}"#)),
        )
        .unwrap();
    }
    let overflow = s.submit_at(
        total_ticks + 100,
        &command(r#"{"id":"host:cap:overflow","type":"core:set_attr","params":{"entity":"place:market","key":"k","value":999}}"#),
    );
    assert_eq!(overflow.unwrap_err().code, ErrorCode::WorkLimitReached);
    assert_eq!(s.due_commands().as_list().unwrap().len(), limits.max_due_commands, "no silent drop on overflow");

    // Save size growth between tick 300 and tick 600 remains bounded (no runaway telemetry/queue growth).
    let end_save_len = json::encode(&s.save().unwrap()).len();
    assert!(mid_save_len > 0 && end_save_len > 0);
    assert!(
        end_save_len < mid_save_len * 3,
        "checkpoint size grew disproportionately from {mid_save_len} bytes at tick 300 to {end_save_len} bytes at tick 600"
    );
}

/// SYS-R02.T3 (NEXUS §11, §18):
/// Restored schedules (world 1, agency 2, narrative 5), restored agency AND narrative suspensions, and restored
/// non-default clock ownership (`step_tick_as` refusing non-owners and accepting the owner) produce identical
/// multi-tick continuation (reports, journals, and canonical state hashes) after `Session::save()`/`Session::load()`.
#[test]
fn sys_r02_t3_restored_schedules_suspensions_and_clock_ownership_produce_identical_continuation() {
    let mut live = open();
    live.set_clock_owner("clock:master").unwrap();
    assert_eq!(live.clock_owner(), Some("clock:master"));
    live.set_schedule("agency", 2, 0).unwrap();
    live.set_schedule("narrative", 5, 0).unwrap();

    // Step ticks 2..=3 under clock:master; non-owner refused.
    assert_eq!(live.step_tick_as("host:clock", 2, 1000).unwrap_err().code, ErrorCode::NotAuthorised);
    live.submit(&command(FACT)).unwrap();
    live.submit(&command(BRAWL)).unwrap();
    live.step_tick_as("clock:master", 2, 1000).unwrap();
    live.step_tick_as("clock:master", 3, 1000).unwrap();

    // Suspend BOTH agency and narrative before saving.
    live.suspend_part("agency").unwrap();
    live.suspend_part("narrative").unwrap();
    assert_eq!(live.suspended_parts(), vec!["agency".to_string(), "narrative".to_string()]);

    let save = live.save().unwrap();
    let (mut loaded, _) = Session::load(&export(), "alife", &save, None, false).unwrap();

    // Restored clock ownership, schedules, and both suspensions must match immediately.
    assert_eq!(loaded.clock_owner(), Some("clock:master"), "restored clock_owner must not be overwritten with host:clock");
    assert_eq!(loaded.schedules(), live.schedules(), "restored schedules must match");
    assert_eq!(loaded.suspended_parts(), vec!["agency".to_string(), "narrative".to_string()], "both suspensions restored");
    assert_eq!(loaded.state_hashes(), live.state_hashes());

    // Non-owners refused on both live and loaded.
    for bad_caller in ["host:clock", "rogue:clock"] {
        assert_eq!(live.step_tick_as(bad_caller, 4, 1000).unwrap_err().code, ErrorCode::NotAuthorised);
        assert_eq!(loaded.step_tick_as(bad_caller, 4, 1000).unwrap_err().code, ErrorCode::NotAuthorised);
    }

    // Step ticks 4..=5 while both parts remain suspended.
    for t in 4..=5 {
        let rl = live.step_tick_as("clock:master", t, 1000).unwrap();
        let rr = loaded.step_tick_as("clock:master", t, 1000).unwrap();
        assert!(!ran(&rl, "agency") && !ran(&rl, "narrative"), "tick {t}: both held suspended");
        assert_eq!(json::encode(&rr), json::encode(&rl), "tick {t}: reports match while suspended");
        assert_eq!(loaded.state_hashes(), live.state_hashes(), "tick {t}: hashes match");
    }

    // Resume agency at tick 6 (narrative remains suspended through tick 7), then resume narrative at tick 8.
    live.resume_part("agency").unwrap();
    loaded.resume_part("agency").unwrap();
    for t in 6..=12 {
        if t == 8 {
            live.resume_part("narrative").unwrap();
            loaded.resume_part("narrative").unwrap();
        }
        let rl = live.step_tick_as("clock:master", t, 1000).unwrap();
        let rr = loaded.step_tick_as("clock:master", t, 1000).unwrap();
        assert_eq!(json::encode(&rr), json::encode(&rl), "tick {t}: reports match after resume");
        assert_eq!(loaded.state_hashes(), live.state_hashes(), "tick {t}: hashes match after resume");
    }

    assert_eq!(journal(&loaded), journal(&live), "world journals match");
    assert_eq!(
        json::encode(&loaded.provider_events("agency", 0, 100_000).unwrap()),
        json::encode(&live.provider_events("agency", 0, 100_000).unwrap()),
        "agency journals match"
    );
    assert_eq!(
        json::encode(&loaded.provider_events("narrative", 0, 100_000).unwrap()),
        json::encode(&live.provider_events("narrative", 0, 100_000).unwrap()),
        "narrative journals match"
    );
}

/// SYS-R02.T4 (NEXUS §11; ANIMUS AN-06; EDICT phase 3; OMEN §17):
/// Deadline boundaries across ANIMUS (`earliest_tick` / `deadline_tick`), EDICT (`core:create_external_task`
/// `expires_tick`), and OMEN (obligation `deadline_ticks`) under mixed-rate scheduling (world interval 1,
/// agency interval 3, narrative interval 5) with deadlines falling both on and between part intervals:
/// exact-tick world expiry, `INFEASIBLE_TEMPORAL` / stale-action refusal past deadlines, obligation deadline
/// expiry, and identical outcomes across host frame sizes `[1]`, `[2]`, and `[5]`.
#[test]
fn sys_r02_t4_mixed_rate_deadline_boundaries_across_animus_edict_and_omen_match_across_frame_sizes() {
    let ref_export = "tests/fixtures/reference/dist";
    let dir = std::env::temp_dir().join(format!("ba-sys-r02-t4-deadlines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(ref_export).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            std::fs::copy(&p, dir.join(p.file_name().unwrap())).unwrap();
        }
    }
    // 1. Set ANIMUS goal:respond deadline_tick = 5 (falls BETWEEN agency interval-3 ticks 3 and 6 when alert hits at tick 4!).
    let mut bindings = json::parse(&std::fs::read_to_string(dir.join("reference.actorbindings.json")).unwrap()).unwrap();
    if let Value::Map(ref mut m) = bindings {
        m.insert(
            "goals".into(),
            Value::map([(
                "goal:respond",
                Value::map([("earliest_tick", Value::Null), ("deadline_tick", 5.into())]),
            )]),
        );
    }
    std::fs::write(dir.join("reference.actorbindings.json"), json::encode(&bindings)).unwrap();

    // 2. Add an OMEN graph whose obligation opens at narrative tick 5 with deadline_ticks = 2 (deadline = tick 7,
    //    falling BETWEEN narrative interval-5 ticks 5 and 10 -> expires as broken at tick 10!).
    let mut cng = json::parse(&std::fs::read_to_string(dir.join("reference.cngpack.json")).unwrap()).unwrap();
    let obl_graph = json::parse(
        r#"{
          "arcs": ["main"], "edges": [], "roles": [], "version": 1,
          "obligations": [
            {
              "id": "obl:mixed_deadline",
              "open_on": "example:open_obl",
              "permitted_dispositions": ["fulfilled", "expired"],
              "deadline_ticks": 2,
              "deadline_disposition": {"disposition": "expired", "status": "broken"},
              "escalation": [],
              "closure_required": true
            }
          ],
          "nodes": [
            {
              "arc_id": "main", "id": "example:open_obl", "kind": "narrative", "priority": 10, "roles": [],
              "eligibility": {"op": "lit", "value": "true"},
              "start_effects": [],
              "outcomes": [{"id": "opened", "order": 1, "when": {"op": "lit", "value": "true"}, "effects": []}]
            }
          ]
        }"#,
    )
    .unwrap();
    if let Value::Map(ref mut m) = cng {
        // `deadline_disposition` is in version 2 of OMEN's content schema; the pack declares the version it uses.
        m.insert("schema_version".into(), 2.into());
        if let Some(Value::Map(ref mut graphs)) = m.get_mut("graphs") {
            graphs.insert("example:deadline_arc".into(), obl_graph);
        }
    }
    std::fs::write(dir.join("reference.cngpack.json"), json::encode(&cng)).unwrap();

    let dir_str = dir.to_str().unwrap();
    let run_frames = |frame_step: Tick| -> (Value, Value, Value, Value) {
        let mut s = Session::open(dir_str, "reference", 1, None, &["example:deadline_arc".into()]).unwrap();
        s.set_action_route("performs").unwrap();
        s.perceive_setup().unwrap();
        s.set_schedule("agency", 3, 0).unwrap();
        s.set_schedule("narrative", 5, 0).unwrap();

        // Schedule EDICT external task at tick 2 with expires_tick = 4 (falls BETWEEN agency tick 3 and narrative tick 5!).
        s.submit_at(
            2,
            &command(r#"{"id":"host:task:create","type":"core:create_external_task","params":{"id":"task:mid_window","kind":"patrol_check","expires_tick":4}}"#),
        )
        .unwrap();
        // Schedule alert at tick 4 so w1 learns of it at agency's next due tick 6 (past goal:respond deadline_tick 5!).
        s.submit_at(
            4,
            &command(r#"{"id":"host:alert:attr","type":"core:set_attr","params":{"entity":"site:north","key":"alert","value":true}}"#),
        )
        .unwrap();
        s.submit_at(
            4,
            &command(r#"{"id":"host:alert:emit","type":"core:emit","params":{"event_type":"example:alert","payload":{"place":"place:a","site":"site:north"}}}"#),
        )
        .unwrap();
        // Schedule a stale resolution of task:mid_window at tick 5 (after its exact expiry at tick 4!).
        s.submit_at(
            5,
            &command(r#"{"id":"host:task:late_resolve","type":"core:resolve_external_task","params":{"task":"task:mid_window","idempotency_key":"late:1","result":{"ok":true}}}"#),
        )
        .unwrap();

        let mut cur = s.tick();
        while cur < 12 {
            let next = (cur + frame_step).min(12);
            s.advance_to(next, 1000).unwrap();
            cur = next;
        }
        (
            s.state_hashes(),
            s.provider_events("world", 0, 100_000).unwrap(),
            s.provider_events("agency", 0, 100_000).unwrap(),
            s.provider_events("narrative", 0, 100_000).unwrap(),
        )
    };

    let (h1, w1, a1, n1) = run_frames(1);
    let (h2, w2, a2, n2) = run_frames(2);
    let (h5, w5, a5, n5) = run_frames(5);

    // 1. Frame-size equivalence across [1], [2], and [5].
    assert_eq!((&h2, &w2, &a2, &n2), (&h1, &w1, &a1, &n1), "frame size 2 must match frame size 1");
    assert_eq!((&h5, &w5, &a5, &n5), (&h1, &w1, &a1, &n1), "frame size 5 must match frame size 1");

    // 2. EDICT external task expired at EXACT tick 4 (between agency interval 3 and narrative interval 5),
    //    and late resolution at tick 5 committed zero task.resolved events.
    let world_evs = w1.get("events").and_then(Value::as_list).unwrap();
    let expired_task = world_evs
        .iter()
        .find(|e| e.get("type").and_then(Value::as_str) == Some("task.expired"))
        .expect("EDICT external task must expire on its exact deadline tick");
    assert_eq!(expired_task.get("tick").and_then(Value::as_int), Some(4), "task.expired landed at exact tick 4");
    assert!(
        world_evs.iter().all(|e| e.get("type").and_then(Value::as_str) != Some("task.resolved")),
        "late resolution past deadline 4 must not resolve expired task"
    );

    // 3. ANIMUS goal:respond past deadline_tick=5 at skipped-interval agency ticks 6/9/12 rejected INFEASIBLE_TEMPORAL,
    //    and zero stale example:respond actions were committed.
    let agency_evs = a1.get("events").and_then(Value::as_list).unwrap();
    let infeasible: Vec<i64> = agency_evs
        .iter()
        .filter(|e| {
            e.get("actor_id").and_then(Value::as_str) == Some("agent:w1")
                && e.get("type").and_then(Value::as_str) == Some("plan.rejected")
                && e.get("payload").and_then(|p| p.get("reason")).and_then(Value::as_str) == Some("INFEASIBLE_TEMPORAL")
        })
        .filter_map(|e| e.get("tick").and_then(Value::as_int))
        .collect();
    assert_eq!(infeasible.len(), 3, "w1 rejects goal:respond with INFEASIBLE_TEMPORAL on each of the 3 due agency cycles past deadline 5 (world ticks 6, 9, 12): {infeasible:?}");
    assert!(
        world_evs.iter().all(|e| e.get("type").and_then(Value::as_str) != Some("example:respond")),
        "no stale action past deadline may commit"
    );

    // 4. OMEN obligation opened at narrative tick 5 with deadline_ticks=2 (deadline tick 7, between narrative
    //    ticks 5 and 10) expired on narrative's next interval evaluation at tick 10.
    let narr_evs = n1.get("events").and_then(Value::as_list).unwrap();
    let obl_expired = narr_evs
        .iter()
        .find(|e| {
            let ty = e.get("type").and_then(Value::as_str).unwrap_or_default();
            ty.contains("obligation") && (ty.contains("expired") || ty.contains("disposed") || ty.contains("broken"))
        })
        .expect("OMEN obligation must expire past its between-interval deadline");
    assert_eq!(obl_expired.get("tick").and_then(Value::as_int), Some(10), "obligation expiry processed at narrative tick 10");

    let _ = std::fs::remove_dir_all(&dir);
}


