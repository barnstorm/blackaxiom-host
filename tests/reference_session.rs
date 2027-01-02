//! The reference session on the alife export (BA-CAR-001 NX-01, SYS-01, SYS-04; NEXUS §8, §9, §11, §12.3; I-06,
//! I-07, I-10, I-12): a permitted observation leads to a decision, a committed action and an evaluated development; a
//! witnessed event changes its witness's decisions and nobody else's; a failed action changes its actor's plan and
//! nothing is committed twice; a refused intent changes nothing and its actor receives the refusal. Through the
//! session's public surface only; no engine is reached or changed. Run on the alife export
//! (tests/fixtures/alife/dist); the tests fail where it is absent.
//!
//! And NX-01.T3: the same contracts carry a host's own world in EDICT's place (tests/support: a board of posted
//! notes, with no space in it), and a component that fails (the world's advance; the agency, held suspended by the
//! host) recovers at the frontier it had reached, with the authority map and the leases as they were.

#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

mod support;

use blackaxiom_host::Session;
use nexus::{json, ErrorCode, Value};
use support::{Board, BOARD};

const EXPORT: &str = "tests/fixtures/alife/dist";

fn export() -> String {
    let symbols = format!("{EXPORT}/alife.symbols.json");
    assert!(std::path::Path::new(&symbols).exists(), "the alife export is absent: {symbols}");
    EXPORT.to_string()
}

/// A session on the export with the actors' actions routed by their definitions' `performs`, perceiving the setup
/// (the project's `perceive_setup` flag: the actors learn who is where and what each place offers).
fn open_at(dir: &str, graphs: &[&str]) -> Session {
    let graphs: Vec<String> = graphs.iter().map(|g| g.to_string()).collect();
    let mut s = Session::open(dir, "alife", 1, None, &graphs).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s
}

fn open(graphs: &[&str]) -> Session {
    open_at(&export(), graphs)
}

fn step(s: &mut Session) -> Value {
    let t = s.tick() + 1;
    s.step_tick(t, 1000).unwrap()
}

/// The actions submitted in a tick report, the belief puts aside: `(actor, action, status, operation id, receipt)`.
fn actions(r: &Value) -> Vec<(String, String, String, String, Value)> {
    r.get("submitted")
        .and_then(Value::as_list)
        .unwrap_or(&[])
        .iter()
        .filter_map(|x| {
            let i = x.get("intent")?;
            let action = i.get("action_type").and_then(Value::as_str)?;
            if action.starts_with("core:set_belief") {
                return None;
            }
            let receipt = x.get("receipt")?.clone();
            Some((
                i.get("actor_ref").and_then(Value::as_str).unwrap_or("").to_string(),
                action.to_string(),
                receipt.get("status").and_then(Value::as_str).unwrap_or("").to_string(),
                i.get("operation_id").and_then(Value::as_str).unwrap_or("").to_string(),
                receipt,
            ))
        })
        .collect()
}

/// The subjects and predicates an actor believes.
fn beliefs(s: &Session, actor: &str) -> Vec<String> {
    s.animus_kernel().unwrap().beliefs.get(actor).map(|b| b.beliefs().iter().map(|b| format!("{}.{}", b.subject, b.predicate)).collect()).unwrap_or_default()
}

fn believes(s: &Session, actor: &str, fact: &str) -> bool {
    beliefs(s, actor).iter().any(|f| f == fact)
}

/// The tick's world events that carry `operation_id` as their correlation id: what the world committed for it.
fn events_for(r: &Value, operation_id: &str) -> usize {
    r.get("world_events").and_then(Value::as_list).unwrap_or(&[]).iter().filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some(operation_id)).count()
}

/// A slot's journal, through the contract.
fn events(s: &Session, target: &str) -> Vec<Value> {
    s.provider_events(target, 0, 500).unwrap().get("events").and_then(Value::as_list).unwrap().to_vec()
}

fn types(evs: &[Value]) -> Vec<String> {
    evs.iter().filter_map(|e| e.get("type").and_then(Value::as_str).map(str::to_string)).collect()
}

fn cmd(s: &mut Session, command: &str) -> Value {
    s.submit(&json::parse(command).unwrap()).unwrap()
}

/// alife's brawl at the market: a witnessed event (only those present may read it), with the fact that names the
/// culprit as its record, so that what was seen is worth telling.
fn fact(s: &mut Session) {
    cmd(s, r#"{"type":"core:assert_fact","params":{"id":"fact:market_brawl","subject":"place:market","predicate":"brawl_by","value":"individual:ben"}}"#);
}

fn brawl(s: &mut Session) {
    cmd(s, r#"{"type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}}"#);
}

/// alife's promotion declaration, as the project writes it: whoever sees a brawl becomes a resident, knowing that eve
/// hears news.
fn promotion_rule() -> Value {
    json::parse(
        r#"{"id":"promotion:witness","label":"Whoever sees a brawl is remembered","event_type":"example:brawl","individual":"$witnesses","archetype":"archetype:resident","agent_prefix":"agent","cap":10,"when_full":"refuse","needs":{"hunger":321},"beliefs":[{"subject":"agent","predicate":"saw_trouble","value":true},{"subject":"individual:eve","predicate":"hears_news","value":true}]}"#,
    )
    .unwrap()
}

/// The export copied to a temp dir with one action's `performs` naming a command the world does not know.
fn export_with_unknown_performs(tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("host-reference-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["alife.symbols.json", "alife.edictpack.json", "alife.animuspack.json", "alife.actorbindings.json"] {
        std::fs::copy(format!("{EXPORT}/{name}"), dir.join(name)).unwrap();
    }
    // The trade action's definition, changed to perform a command the world does not know, as SCRIBE would write it:
    // the symbol is made again through NEXUS, so its hash is its definition's.
    let mut file = json::parse(&std::fs::read_to_string(format!("{EXPORT}/alife.symbols.json")).unwrap()).unwrap();
    let mut changed = 0;
    if let Value::Map(m) = &mut file {
        let Some(Value::List(symbols)) = m.get_mut("symbols") else { panic!("a symbol file holds its symbols") };
        for v in symbols.iter_mut() {
            let symbol = nexus::vocabulary::Symbol::from_value(v).unwrap();
            let text = json::encode(&symbol.definition);
            let edited = text.replace(
                "\"command\":\"example:trade\"",
                "\"command\":\"example:none\"",
            );
            if edited != text {
                let mut def = json::parse(&edited).unwrap();
                // ARC-02: Session::open fails closed on undeclared `performs` targets unless explicitly marked
                // `host_deferred: true`; mark it here so this runtime-rejection test exercises EDICT's B3 refusal path.
                if let Value::Map(ref mut dm) = def {
                    dm.insert("host_deferred".into(), Value::Bool(true));
                }
                let remade = nexus::vocabulary::Symbol::new(symbol.kind, &symbol.id, &symbol.owner, &symbol.version, def).unwrap();
                *v = remade.with_label(symbol.label.as_deref().unwrap_or("")).to_value();
                changed += 1;
            }
        }
    }
    assert_eq!(changed, 1, "the trade action's performs is in the symbol file");
    std::fs::write(dir.join("alife.symbols.json"), json::encode(&file)).unwrap();
    dir.to_str().unwrap().to_string()
}

/// A permitted observation leads to a decision, a committed action and an evaluated development (NX-01; NEXUS §8, §9,
/// §11, §12.3; I-06, I-07, I-10): the host asks that the setup be perceived, so ada, who is in the market, comes to
/// know that the stall offers work; she decides to take it and the world commits her action once, answering with its
/// event; and the narrative, reading the committed state at B5, evaluates the hearing when a brawl opens it.
#[test]
fn a_permitted_observation_leads_to_a_decision_a_committed_action_and_an_evaluated_development() {
    let mut s = open(&["example:hearing"]);
    assert!(beliefs(&s, "agent:ada").is_empty(), "nothing is perceived before the first tick");
    let r = step(&mut s);
    assert!(believes(&s, "agent:ada", "offer:stall.available"), "ada perceived the setup's offer once the host asked for the setup to be perceived: {:?}", beliefs(&s, "agent:ada"));
    // The decision, and the committed action: routed by its definition to the world command, committed once.
    let (_, action, status, id, receipt) = actions(&r).into_iter().find(|(who, a, ..)| who == "individual:ada" && a == "core:take_offer").expect("ada took the work");
    assert_eq!(action, "core:take_offer");
    assert_eq!(status, "completed", "{receipt:?}");
    let refs = receipt.get("event_refs").and_then(Value::as_list).expect("the receipt names its event");
    assert_eq!(refs.len(), 1, "{receipt:?}");
    assert_eq!(events_for(&r, &id), 1, "one event in the journal for the intent");
    let named = refs.first().cloned();
    assert!(r.get("world_events").and_then(Value::as_list).unwrap().iter().any(|e| e.get("event_id") == named.as_ref()), "the event the receipt names is in the journal: {refs:?}");
    // The evaluated development: a brawl opens the hearing, and its witness is held and asked to be heard.
    let before = s.state_hashes().get("narrative").cloned().unwrap();
    brawl(&mut s);
    let r2 = step(&mut s);
    let epoch = r2.get("narrative_epoch").expect("the narrative ran an epoch");
    assert_eq!(epoch.get("tick").and_then(Value::as_int), Some(s.tick()), "evaluated at the committed tick: {epoch:?}");
    assert!(epoch.get("occurrences_selected").and_then(Value::as_int).unwrap_or(0) >= 1 && epoch.get("requests_created").and_then(Value::as_int).unwrap_or(0) >= 1, "a node was selected and a request made: {epoch:?}");
    assert_ne!(s.state_hashes().get("narrative"), Some(&before), "the narrative's state moved");
    let requests = s.narrative_requests();
    assert!(requests.iter().any(|q| q.get("target_adapter").and_then(Value::as_str) == Some("host") && q.get("graph_id").and_then(Value::as_str) == Some("example:hearing") && q.get("status").and_then(Value::as_str) == Some("pending")), "the hearing's host task is outstanding: {requests:?}");
    assert!(requests.iter().any(|q| q.get("action_type").and_then(Value::as_str) == Some("core:place_hold")), "the witness is held: {requests:?}");
    let ts = types(&events(&s, "narrative"));
    for t in ["graph.instantiated", "role.hold_requested", "node.selected"] {
        assert!(ts.contains(&t.to_string()), "the narrative's journal holds {t}: {ts:?}");
    }
}

/// A witnessed event changes its witness's decisions and nobody else's (SYS-01; NEXUS §8; I-06): two runs of one seed
/// are the same until a brawl at the market; the bystander who saw it becomes an actor (the project's declaration),
/// comes to know who started it and that it is worth telling, and tells the captain; the guard in the yard never
/// learns of it, the captain learns it only when the word reaches her, and every other actor's decisions are those of
/// the run without the brawl.
#[test]
fn a_witnessed_event_changes_its_witnesses_decision_and_no_one_else_s() {
    let (mut a, mut b) = (open(&[]), open(&[]));
    a.set_promotion_rules(&[promotion_rule()]).unwrap();
    b.set_promotion_rules(&[promotion_rule()]).unwrap();
    let (r1, r2) = (step(&mut a), step(&mut b));
    assert_eq!(json::encode(&r1), json::encode(&r2), "one seed, the same week so far");
    assert_eq!(a.state_hashes(), b.state_hashes());
    // The same fact is asserted in both; only the witnessed event differs.
    fact(&mut a);
    brawl(&mut a);
    fact(&mut b);
    let (r3, r4) = (step(&mut a), step(&mut b));
    assert_eq!(r3.get("promoted").and_then(Value::as_list).map(|l| l.len()), Some(1), "the bystander who saw it becomes an actor: {}", json::encode(r3.get("promoted").unwrap()));
    assert_eq!(r4.get("promoted").and_then(Value::as_list).map(|l| l.len()), Some(0), "nobody saw anything in the other run");
    // The new actor's decision authority is registered with the world in the tick that promotes it (ED-A020), and
    // that tick's report says so; it is the session's registration, not a command of the host's.
    let promoted_actor = r3.get("promoted").and_then(Value::as_list).unwrap()[0].get("actor").and_then(Value::as_str).unwrap().to_string();
    let authorities = r3.get("decision_authorities").and_then(Value::as_list).unwrap();
    assert_eq!(authorities.len(), 1, "{authorities:?}");
    assert_eq!(authorities[0].get("actor").and_then(Value::as_str), Some(promoted_actor.as_str()));
    assert_eq!(authorities[0].get("receipt").and_then(|r| r.get("status")).and_then(Value::as_str), Some("completed"), "the world grants it: {authorities:?}");
    assert_eq!(authorities[0].get("receipt").and_then(|r| r.get("operation_id")).and_then(Value::as_str), Some(format!("host:decides:{promoted_actor}").as_str()));
    assert_eq!(r4.get("decision_authorities").and_then(Value::as_list).map(|l| l.len()), Some(0), "nobody was promoted in the other run");
    let dee_acts = |r: &Value| actions(r).into_iter().filter(|(who, ..)| who.starts_with("individual:dee") || who == "agent:dee").map(|(_, a, st, ..)| (a, st)).collect::<Vec<_>>();
    let others = |r: &Value| actions(r).into_iter().filter(|(who, ..)| !(who.starts_with("individual:dee") || who == "agent:dee")).map(|(who, a, st, ..)| (who, a, st)).collect::<Vec<_>>();
    assert!(dee_acts(&r3).is_empty() && dee_acts(&r4).is_empty(), "the tick of the brawl: {:?}", dee_acts(&r3));
    let mut told = 0;
    let mut eve_told_tick = None;
    let mut dee_knew_tick = None;
    for t in 0..6 {
        let (ra, rb) = (step(&mut a), step(&mut b));
        assert_eq!(others(&ra), others(&rb), "tick {}: nobody else decided otherwise", 4 + t);
        assert!(!json::encode(ra.get("host_receipts").unwrap()).contains("host:decides:") && ra.get("decision_authorities").and_then(Value::as_list).map_or(false, |l| l.is_empty()), "tick {}: the registration is not reported again as a host command's receipt", 4 + t);
        if dee_knew_tick.is_none() && believes(&a, "agent:dee", "place:market.brawl_by") {
            dee_knew_tick = Some(a.tick());
            assert!(believes(&a, "agent:dee", "fact:market_brawl.worth_telling") && believes(&a, "agent:dee", "agent.saw_trouble"), "the witness knows who started it and that it is worth telling: {:?}", beliefs(&a, "agent:dee"));
        }
        for (action, status) in dee_acts(&ra) {
            if action == "core:transmit_information" {
                assert_eq!(status, "completed", "tick {}: the word was carried", a.tick());
                told += 1;
            }
        }
        let delivered = events(&a, "world").iter().any(|e| e.get("type").and_then(Value::as_str) == Some("information.delivered"));
        if eve_told_tick.is_none() && believes(&a, "agent:eve", "place:market.brawl_by") {
            assert!(delivered, "the captain learned it only once the word reached her (tick {})", a.tick());
            eve_told_tick = Some(a.tick());
        }
        assert!(!believes(&a, "agent:cal", "place:market.brawl_by") && !believes(&b, "agent:cal", "place:market.brawl_by"), "tick {}: the guard in the yard did not see it and was not told", a.tick());
        assert!(!believes(&b, "agent:eve", "place:market.brawl_by"), "tick {}: nothing to pass on in the run without the brawl", a.tick());
    }
    let known = dee_knew_tick.expect("the witness came to know of the brawl");
    let heard = eve_told_tick.expect("the captain was told");
    assert!(known < heard, "the witness knew it at tick {known}, the captain heard it at {heard}");
    assert_eq!(told, 1, "the witness told the captain once");
    assert!(believes(&a, "agent:dee", "agent.told"), "and knows it passed it on: {:?}", beliefs(&a, "agent:dee"));
    assert!(a.actors().as_list().map_or(false, |l| l.iter().any(|x| x.get("actor").and_then(Value::as_str) == Some("agent:dee"))));
}

/// An unexpected outcome changes a plan without duplicate committed work (SYS-04; ANIMUS §10.3, §13; NEXUS §9, §10;
/// I-12): two traders take the one slot on offer in the same tick; the world fails the second, nothing is committed for
/// it, the kernel puts the action on cooldown and the trader does not take the work again, and no effect of any
/// intent is in the journal twice, each intent being one record in the telemetry.
#[test]
fn a_failed_action_changes_the_actor_s_plan_and_nothing_is_committed_twice() {
    let mut s = open(&[]);
    let r = step(&mut s);
    let takes: Vec<(String, String, String, String, Value)> = actions(&r).into_iter().filter(|(_, a, ..)| a == "core:take_offer").collect();
    let (done, failed): (Vec<_>, Vec<_>) = takes.iter().cloned().partition(|(_, _, st, ..)| st == "completed");
    assert_eq!(done.len(), 1, "one trader took the work: {done:?}");
    assert_eq!(failed.len(), 1, "the other's take failed: {failed:?}");
    let (who, _, status, id, receipt) = failed.into_iter().next().unwrap();
    assert_eq!(status, "failed");
    assert_eq!(receipt.get("code").and_then(Value::as_str), Some("PRECONDITION_FAILED"), "{receipt:?}");
    assert!(receipt.get("event_refs").and_then(Value::as_list).unwrap_or(&[]).is_empty(), "nothing was committed for it: {receipt:?}");
    assert_eq!(events_for(&r, &id), 0, "no event in the journal for it");
    let actor = format!("agent:{}", who.rsplit(':').next().unwrap());
    // The actor received the outcome: the intent is no longer open and reads failed.
    assert!(s.open_intents("action:").unwrap().as_list().unwrap_or(&[]).iter().all(|i| i.get("id").and_then(Value::as_str) != Some(id.as_str())), "{} is no longer open", id);
    assert_eq!(s.explain(&id).unwrap().get("state").and_then(Value::as_str), Some("failed"), "{}", json::encode(&s.explain(&id).unwrap()));
    // The plan changed: the kernel put the action on cooldown after the failure.
    let agency = events(&s, "agency");
    let cooldowns: Vec<&Value> = agency.iter().filter(|e| e.get("type").and_then(Value::as_str) == Some("action.cooldown") && e.get("actor_id").and_then(Value::as_str) == Some(actor.as_str())).collect();
    assert_eq!(cooldowns.len(), 1, "one cooldown for {actor}: {cooldowns:?}");
    assert_eq!(cooldowns[0].get("payload").and_then(|p| p.get("reason")).and_then(Value::as_str), Some("FAILED"), "after the failure");
    assert_eq!(cooldowns[0].get("tick").and_then(Value::as_int), Some(2));
    // Each committed intent is one event in the journal and one record in the telemetry, and the trader does not take
    // the work again.
    // Each committed intent is one event in the journal (a patrol two: its own event and the attribute its rule sets),
    // none twice, and one record in the telemetry; and the trader does not take the work again.
    let world = events(&s, "world");
    let ids: Vec<String> = actions(&r).iter().map(|(_, _, _, id, _)| id.clone()).collect();
    for id in &done.iter().map(|(_, _, _, id, _)| id.clone()).collect::<Vec<_>>() {
        assert_eq!(world.iter().filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some(id.as_str())).count(), 1, "one event for {id}");
    }
    for id in &ids {
        let evs: Vec<String> = world.iter().filter(|e| e.get("correlation_id").and_then(Value::as_str) == Some(id.as_str())).map(|e| json::encode(e)).collect();
        let mut distinct = evs.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(evs.len(), distinct.len(), "no effect of {id} is committed twice: {evs:?}");
    }
    // The telemetry holds each of the tick's actions once (the goal and belief puts are not actions).
    let telemetry = s.telemetry();
    let all = telemetry.get("records").and_then(Value::as_list).unwrap();
    let records: Vec<String> = all.iter().filter_map(|x| x.get("intent").and_then(Value::as_str).map(str::to_string)).collect();
    assert!(records.iter().all(|r| ids.contains(r)), "each record is of one of the tick's actions: {records:?}");
    let mut distinct = records.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(records.len(), distinct.len(), "one record per intent: {records:?}");
    let action_ids: Vec<String> = actions(&r).iter().filter(|(_, a, ..)| a != "core:set_goal").map(|(_, _, _, id, _)| id.clone()).collect();
    assert_eq!(records.len(), action_ids.len(), "every action of the tick: {records:?} against {action_ids:?}");
    let failed_record = all.iter().find(|x| x.get("intent").and_then(Value::as_str) == Some(id.as_str())).unwrap();
    assert_eq!(failed_record.get("ok"), Some(&Value::Bool(false)));
    for _ in 0..3 {
        let r = step(&mut s);
        assert!(actions(&r).iter().all(|(w, a, ..)| !(w == &who && a == "core:take_offer")), "{} did not take the work again while it is on cooldown: {:?}", who, actions(&r).iter().map(|(_, a, st, ..)| (a.clone(), st.clone())).collect::<Vec<_>>());
    }
}

/// A refused intent changes nothing and its actor receives the refusal (NX-01.T2; NEXUS §9; I-12). The world refuses an
/// intent at admission with a receipt, and the tick goes on: a host command it does not know leaves the journal where
/// it was, and an actor's action whose definition names a command the world does not know (an export with one
/// `performs` changed) is refused the same way. Nothing is committed for the intent, it is no longer open and reads
/// rejected, and the telemetry records the refusal once. Today the actor then plans again and tries once more on the
/// next tick: the refusal is its outcome, not a change of what it wants.
#[test]
fn a_rejected_intent_changes_nothing_and_its_actor_receives_the_rejection() {
    let mut s = open(&[]);
    step(&mut s);
    step(&mut s);
    // A host command the world does not know: refused at submit; the journal does not move.
    let (cursor, tick) = (s.world_frontier().unwrap().cursor, s.tick());
    let r = cmd(&mut s, r#"{"id":"host:unknown","type":"core:no_such_command","params":{}}"#);
    assert_eq!(r.get("status").and_then(Value::as_str), Some("rejected"), "{r:?}");
    assert_eq!(r.get("code").and_then(Value::as_str), Some("INVALID_SCHEMA"), "{r:?}");
    assert_eq!(s.world_frontier().unwrap().cursor, cursor, "nothing was committed for it");
    assert_eq!(s.tick(), tick);

    // An actor's action the world refuses: the composition does not abort the tick (a refusal is a receipt).
    let dir = export_with_unknown_performs("refused");
    let mut d = open_at(&dir, &[]);
    step(&mut d);
    let h = d.world_hash();
    let r3 = step(&mut d);
    let (who, action, status, id, receipt) = actions(&r3).into_iter().find(|(_, a, ..)| a == "example:none").expect("ada's trade reached the world as the unknown command");
    assert_eq!(action, "example:none");
    assert_eq!(status, "rejected", "{receipt:?}");
    assert_eq!(receipt.get("code").and_then(Value::as_str), Some("INVALID_SCHEMA"), "{receipt:?}");
    assert!(receipt.get("event_refs").and_then(Value::as_list).unwrap_or(&[]).is_empty(), "{receipt:?}");
    assert_eq!(events_for(&r3, &id), 0, "nothing is committed for it");
    assert!(!r3.get("world_events").and_then(Value::as_list).unwrap().is_empty(), "the tick went on: the other puts were committed");
    assert_ne!(d.world_hash(), h, "the tick committed the rest");
    assert!(d.open_intents("action:").unwrap().as_list().unwrap_or(&[]).iter().all(|i| i.get("id").and_then(Value::as_str) != Some(id.as_str())), "{id} is no longer open");
    let explained = d.explain(&id).unwrap();
    assert_eq!(explained.get("state").and_then(Value::as_str), Some("rejected"), "{}", json::encode(&explained));
    assert_eq!(explained.get("actor").and_then(Value::as_str).unwrap(), who.replace("individual:", "agent:"));
    let records = d.telemetry().get("records").and_then(Value::as_list).unwrap().to_vec();
    let mine: Vec<&Value> = records.iter().filter(|x| x.get("intent").and_then(Value::as_str) == Some(id.as_str())).collect();
    assert_eq!(mine.len(), 1, "one record: {mine:?}");
    assert_eq!((mine[0].get("ok"), mine[0].get("code").and_then(Value::as_str)), (Some(&Value::Bool(false)), Some("INVALID_SCHEMA")), "{:?}", mine[0]);
    // The plan changed: a refusal at admission is an outcome the owner refused, and the kernel cools the step down
    // as after a failure (ANIMUS 9.2, 10.3; animus 6327e44). The next tick runs and the actor does not send the
    // refused action again while its step is on cooldown.
    let actor = format!("agent:{}", who.rsplit(':').next().unwrap());
    let agency = events(&d, "agency");
    let cooldowns: Vec<&Value> = agency.iter().filter(|e| e.get("type").and_then(Value::as_str) == Some("action.cooldown") && e.get("actor_id").and_then(Value::as_str) == Some(actor.as_str())).collect();
    assert_eq!(cooldowns.len(), 1, "one cooldown for {actor}: {cooldowns:?}");
    assert_eq!(cooldowns[0].get("payload").and_then(|p| p.get("reason")).and_then(Value::as_str), Some("REJECTED"), "after the refusal");
    assert_eq!(cooldowns[0].get("tick"), r3.get("tick"), "the tick of the refusal");
    let r4 = step(&mut d);
    let again: Vec<_> = actions(&r4).into_iter().filter(|(_, a, ..)| a == "example:none").collect();
    assert!(again.is_empty(), "the refused action is not sent again while its step is on cooldown: {:?}", actions(&r4).iter().map(|(_, a, st, ..)| (a.clone(), st.clone())).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------------------------------------------ NX-01.T3

/// A session over the board: ANIMUS and OMEN from the alife export, the world slot the host's own.
fn open_board(board: &Board) -> Session {
    Session::open(&export(), "alife", 1, Some(board.world()), &["example:hearing".to_string()]).unwrap()
}

/// A transient gap in a provider's status index must not retire an executor's operation, permit
/// hand-over, or prompt a second submission. Its final receipt then survives the provider forgetting it.
#[test]
fn a_forwarded_intent_reconciles_across_a_status_gap_and_cold_restore() {
    let board = Board::new();
    let mut s = open_board(&board);
    s.set_action_route("performs").unwrap();
    s.claim("agent:gil", "host:view").unwrap();
    step(&mut s);
    step(&mut s);
    let held = s.host_intents();
    let intent = held.as_list().unwrap().first().expect("the guard has a patrol");
    let id = intent.get("id").and_then(Value::as_str).unwrap();
    let epoch = intent.get("epoch").and_then(Value::as_int).unwrap();
    let command = Value::map([
        ("intent", id.into()), ("executor", "host:view".into()), ("epoch", epoch.into()),
        ("effective_tick", (s.tick() + 2).into()),
    ]);
    let queued = s.submit(&command).unwrap();
    assert_eq!(s.host_intent_receipts(), Value::List(vec![queued]));
    // Keep the queued operation. Hide only the answer to status until the board commits it.
    board.0.borrow_mut().receipts.remove(id).unwrap();
    let waiting = step(&mut s);
    assert!(!waiting.get("host_receipts").unwrap().as_list().unwrap().iter().any(|r| r.get("operation_id") == intent.get("id")));
    let pending = s.host_intent_receipts();
    assert_eq!(pending.as_list().unwrap()[0].get("status").and_then(Value::as_str), Some("reconciling"));
    assert_eq!(s.claim("agent:gil", "host:other").unwrap_err().code, ErrorCode::PreconditionFailed);
    let twin = Board::new();
    let (mut loaded, _) = Session::load(&export(), "alife", &s.save().unwrap(), Some(twin.world()), false).unwrap();
    assert_eq!(loaded.host_intent_receipts(), pending);
    let delivered = step(&mut loaded);
    assert_eq!(events_for(&delivered, id), 1);
    assert!(twin.0.borrow().submitted.iter().all(|i| i.operation_id != id));
    let answer = twin.0.borrow_mut().receipts.remove(id).unwrap().to_value();
    assert!(delivered.get("host_receipts").unwrap().as_list().unwrap().contains(&answer));
    let (mut again, _) = Session::load(&export(), "alife", &loaded.save().unwrap(), Some(Board::new().world()), false).unwrap();
    assert_eq!(again.host_intent_receipts(), Value::List(vec![answer]));
    again.report_outcome_as(id, "host:view", epoch as u64, true, "OK", Value::Null).unwrap();
    assert_eq!(again.host_intent_receipts(), Value::List(vec![]));
    assert_eq!(events_for(&step(&mut again), id), 0);
}

/// Who holds write authority over a family in the session's ownership map.
fn owner(s: &Session, family: &str) -> Option<String> {
    s.ownership().as_list().unwrap().iter().find(|g| g.get("family").and_then(Value::as_str) == Some(family) && g.get("authority").and_then(Value::as_str) == Some("write")).and_then(|g| g.get("owner").and_then(Value::as_str).map(str::to_string))
}

/// The agency's execution leases: `(actor, holder, epoch, active)`.
fn leases(s: &Session) -> Vec<(String, String, u64, bool)> {
    s.animus_kernel().unwrap().fidelity.leases.iter().map(|l| (l.scope.clone(), l.holder.clone(), l.epoch, l.active)).collect()
}

/// What a part did in a tick: `ran.<part>.ran`.
fn ran(r: &Value, part: &str) -> bool {
    r.get("ran").and_then(|x| x.get(part)).and_then(|x| x.get("ran")).and_then(Value::as_bool).unwrap_or_else(|| panic!("the report says whether the {part} ran: {:?}", r.get("ran")))
}

/// The sequences of the world events the agency was shown in a tick.
fn shown(r: &Value) -> Vec<i64> {
    r.get("ran").and_then(|x| x.get("agency")).and_then(|x| x.get("shown")).and_then(Value::as_list).unwrap().iter().filter_map(Value::as_int).collect()
}

fn sequences(r: &Value) -> Vec<i64> {
    r.get("world_events").and_then(Value::as_list).unwrap().iter().filter_map(|e| e.get("sequence").and_then(Value::as_int)).collect()
}

fn patrols(r: &Value) -> Vec<(String, String, String, String, Value)> {
    actions(r).into_iter().filter(|(_, a, ..)| a == "action:patrol").collect()
}

/// NX-01.T3, first sentence: "The same contracts support a second host or environment representation." The world
/// slot is a board of posted notes, the host's own code and not EDICT; the session is opened, stepped, queried, saved
/// and loaded by the same calls. The captain's orders lead the guards to decide; their intents reach the board
/// through `Provider::submit` at B3 and are posted once; the notes are delivered to the agency at B4 and each intent's
/// outcome is the board's receipt; the narrative evaluates the hearing against the board at B5, and what it asks of
/// the world reaches the board at B6 as an intent of the narrative's, whose result returns at the next B4.
#[test]
fn a_host_s_own_world_runs_through_the_same_contracts() {
    let board = Board::new();
    let mut s = open_board(&board);
    assert_eq!(s.slots().get("world").and_then(Value::as_str), Some(BOARD));
    assert!(s.edict_world().is_none(), "no EDICT world stands in the slot");
    assert_eq!(s.describe().get("world").and_then(|w| w.get("engine_type")).and_then(Value::as_str), Some("host_world"));
    assert_eq!(owner(&s, "world.facts").as_deref(), Some(BOARD), "the world's families are the board's: {}", json::encode(&s.ownership()));
    assert!(owner(&s, "agent.motivation").map_or(false, |o| o.starts_with("animus:")), "and the agency's are ANIMUS's");

    // Decision, intent, commit, outcome.
    step(&mut s);
    let r2 = step(&mut s);
    let sent = patrols(&r2);
    assert_eq!(sent.len(), 2, "the two guards carry out the captain's orders: {:?}", actions(&r2));
    for (who, _, status, id, receipt) in &sent {
        assert_eq!(status, "completed", "{who}: {receipt:?}");
        assert_eq!(board.handed_by("animus:").iter().filter(|i| &i.operation_id == id).count(), 1, "the board was handed {id} once, by the agency");
        let notes: Vec<_> = board.notes("action:patrol").into_iter().filter(|e| e.correlation_id.as_deref() == Some(id.as_str())).collect();
        assert_eq!(notes.len(), 1, "and posted one note for it");
        assert_eq!(receipt.get("event_refs"), Some(&Value::List(vec![notes[0].event_id.as_str().into()])), "the receipt names the note");
        assert_eq!(events_for(&r2, id), 1, "the note is in the tick's events");
        assert!(shown(&r2).contains(&(notes[0].sequence as i64)), "and was delivered to the agency at B4: {:?}", shown(&r2));
        assert_eq!(s.explain(id).unwrap().get("state").and_then(Value::as_str), Some("committed"), "the agency holds the outcome");
    }
    assert!(ran(&r2, "agency") && ran(&r2, "narrative"));

    // A development evaluated against the board, which asks the board for what it wants changed.
    s.submit(&json::parse(r#"{"id":"host:brawl","type":"example:brawl","params":{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}"#).unwrap()).unwrap();
    let r3 = step(&mut s);
    let epoch = r3.get("narrative_epoch").expect("the narrative ran an epoch");
    assert_eq!(epoch.get("tick").and_then(Value::as_int), Some(board.0.borrow().tick), "evaluated at the board's committed tick: {epoch:?}");
    assert!(epoch.get("occurrences_selected").and_then(Value::as_int).unwrap_or(0) >= 1, "the hearing was selected on the board's note: {epoch:?}");
    let narrative_issuer = format!("{}:narrative", s.session_id);
    let asked = board.handed_by(&narrative_issuer);
    assert_eq!(asked.iter().filter(|i| i.action_type == "core:place_hold").count(), 1, "the hold is asked of the board, once: {:?}", asked.iter().map(|i| i.action_type.clone()).collect::<Vec<_>>());
    assert_eq!(asked[0].effective_tick, Some(s.tick() + 1), "for the next boundary (NEXUS §11)");
    assert!(board.notes("core:place_hold").is_empty(), "the narrative changed nothing itself");
    let r4 = step(&mut s);
    assert_eq!(board.notes("core:place_hold").len(), 1, "the board posted it");
    let routed = r4.get("routed_requests").and_then(Value::as_list).unwrap();
    assert!(routed.iter().any(|x| x.get("operation_id").and_then(Value::as_str) == Some(asked[0].operation_id.as_str()) && x.get("status").and_then(Value::as_str) == Some("completed")), "and its result returned to the narrative: {routed:?}");

    // The same query call reaches the board's own projection.
    let facts = s.query("world", &json::parse(r#"{"kind":"board"}"#).unwrap()).unwrap();
    assert_eq!(facts.get("items").and_then(Value::as_list).and_then(|l| l.first()).and_then(|f| f.get("action:patrol.count")).and_then(Value::as_int), Some(board.notes("action:patrol").len() as i64));

    // Saved and loaded by the same calls, the board a component of the checkpoint like any engine.
    let save = s.save().unwrap();
    let twin = Board::new();
    let (mut b, loaded) = Session::load(&export(), "alife", &save, Some(twin.world()), false).unwrap();
    assert_eq!(twin.0.borrow().restores, 1, "{loaded:?}");
    assert_eq!(b.state_hashes(), s.state_hashes(), "{loaded:?}");
    let (ra, rb) = (step(&mut s), step(&mut b));
    assert_eq!(b.state_hashes(), s.state_hashes(), "the next tick over the restored board is the original's");
    assert_eq!(ra.get("world_events"), rb.get("world_events"));
}

/// NX-01.T3, second sentence: "Component failure and recovery preserve the defined frontier and authority."
/// The world fails its advance: the tick does not commit, the intents the board had taken are cancelled, the world's
/// frontier and what it has committed, the agency's and the narrative's state, the ownership map and the leases are
/// as they were, and the same tick stepped again commits: the session goes on from the frontier it had, nothing is
/// posted for the failed attempt, nothing twice, and the guards act again. (The retried tick's intents carry the ids
/// of the cancelled ones, the kernel's counter being restored with the aborted transaction, and a world that keeps
/// its receipts by operation id answers them with its cancellation: the guards' next patrol is the one that is
/// posted. That is ANIMUS's and NEXUS §9's to settle, not the host's.) Then the agency fails and the host holds its scope
/// suspended (NEXUS §20: "Suspend dependent scopes when providers fail. Continue independent scopes"; I-23): the
/// world and the narrative complete their ticks, the agency's state and the authority over its actors stay as they
/// were, and on recovery it is shown every event it waited for, in order and once, and decides again.
#[test]
fn a_failed_component_recovers_at_its_frontier_with_its_authority() {
    let board = Board::new();
    let mut s = open_board(&board);
    step(&mut s);

    // The world fails at tick 2, after it has taken the guards' intents.
    // What must stand: the world's frontier and what it has committed (its notes and facts; the board also keeps the
    // receipts of what it cancelled, which is its record of the failed tick and not a committed change), the other
    // components' state, the authority map and the leases.
    let standing = |s: &Session, board: &Board| {
        let h = s.state_hashes();
        (s.world_frontier().unwrap(), json::encode(&Value::Map(board.0.borrow().facts.clone().into())), board.0.borrow().journal.len(), h.get("agency").cloned(), h.get("narrative").cloned(), json::encode(&s.ownership()), leases(s), s.tick())
    };
    let before = standing(&s, &board);
    board.fail_next_advance();
    let err = s.step_tick(2, 1000).err().expect("the tick fails with the board");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "{err}");
    let cancelled = err.details.get("cancelled").and_then(Value::as_list).expect("the error says what became of the intents the board had taken").to_vec();
    assert_eq!(cancelled.len(), 2, "{cancelled:?}");
    assert!(cancelled.iter().all(|c| c.get("cancel").and_then(Value::as_str) == Some("cancelled")), "{cancelled:?}");
    assert!(board.0.borrow().queued.is_empty(), "nothing of the failed tick is left queued at the board");
    assert_eq!(standing(&s, &board), before, "the frontier, what the world committed, the agency's and the narrative's state, the authority map and the leases are as they were");
    // Recovery: the same tick again commits, and the session goes on from the frontier it had.
    let failed: Vec<String> = cancelled.iter().filter_map(|c| c.get("operation_id").and_then(Value::as_str).map(str::to_string)).collect();
    let mut completed = 0;
    for tick in 2..=5 {
        let r = s.step_tick(tick, 1000).unwrap();
        assert_eq!((s.tick(), s.world_frontier().unwrap().tick), (tick, tick), "the frontier moves one authorized tick at a time");
        assert!(ran(&r, "agency") && ran(&r, "narrative"));
        completed += patrols(&r).iter().filter(|(_, _, status, ..)| status == "completed").count();
    }
    let notes = board.notes("action:patrol");
    assert!(notes.iter().all(|e| !failed.iter().any(|id| e.correlation_id.as_deref() == Some(id.as_str()))), "nothing is posted for the attempt that failed");
    let mut ids: Vec<_> = notes.iter().filter_map(|e| e.correlation_id.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), notes.len(), "no intent is posted twice");
    assert!(completed >= 2 && notes.len() == completed, "the guards act again after the recovery, each completed intent one note: {completed} completed, {} notes", notes.len());
    assert_eq!((json::encode(&s.ownership()), leases(&s)), (before.5.clone(), before.6.clone()), "the authority map and the leases never moved");

    // The agency fails: the host suspends its scope. The others continue.
    let held = (s.state_hashes().get("agency").cloned(), json::encode(&s.ownership()), leases(&s));
    let cursor = board.0.borrow().journal.len() as i64;
    s.suspend_part("agency").unwrap();
    assert_eq!(s.suspended_parts(), ["agency"]);
    // A save made while it is held out loads with it held out, at the frontier it had.
    {
        let twin = Board::new();
        let (mut l, _) = Session::load(&export(), "alife", &s.save().unwrap(), Some(twin.world()), false).unwrap();
        assert_eq!(l.suspended_parts(), ["agency"], "the suspension is in the save");
        assert_eq!(l.state_hashes(), s.state_hashes());
        let r = l.step_tick(6, 1000).unwrap();
        assert!(!ran(&r, "agency") && ran(&r, "narrative"), "and the loaded session's agency still takes no part");
        assert_eq!(l.state_hashes().get("agency").cloned(), held.0);
    }
    s.submit(&json::parse(r#"{"id":"host:brawl","type":"example:brawl","params":{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}"#).unwrap()).unwrap();
    let mut reported: Vec<i64> = Vec::new();
    for tick in 6..=8 {
        let r = s.step_tick(tick, 1000).unwrap();
        assert!(!ran(&r, "agency") && ran(&r, "narrative"), "tick {tick}: the agency takes no part, the narrative does");
        assert!(actions(&r).is_empty() && shown(&r).is_empty(), "tick {tick}: it is asked and shown nothing");
        assert_eq!(s.world_frontier().unwrap().tick, tick, "the world completes its tick");
        assert_eq!(r.get("narrative_epoch").and_then(|e| e.get("tick")).and_then(Value::as_int), Some(tick), "and the narrative evaluates it");
        reported.extend(sequences(&r));
    }
    assert!(reported.len() >= 2, "the host is shown what the world committed meanwhile (the brawl, the hold): {reported:?}");
    let mut once = reported.clone();
    once.dedup();
    assert_eq!(once, reported, "each event once");
    assert_eq!((s.state_hashes().get("agency").cloned(), json::encode(&s.ownership()), leases(&s)), held, "the agency's state, the authority over its actors and the leases are as they were when it failed");
    // Recovery: it is shown every event it waited for and this tick's, in order and once, and decides again.
    s.resume_part("agency").unwrap();
    assert!(s.suspended_parts().is_empty());
    let r = s.step_tick(9, 1000).unwrap();
    assert!(ran(&r, "agency"));
    let journal: Vec<i64> = board.0.borrow().journal.iter().map(|e| e.sequence as i64).filter(|q| *q > cursor).collect();
    assert_eq!(shown(&r), journal, "everything after the cursor it had reached, in order, once");
    assert!(journal.len() > sequences(&r).len(), "more than this tick's own events: the ones it waited for");
    assert!(sequences(&r).iter().all(|q| !reported.contains(q)), "the host is not shown again what it was shown while the agency waited");
    let mut decided = !patrols(&r).is_empty();
    for tick in 10..=11 {
        let r = s.step_tick(tick, 1000).unwrap();
        assert!(ran(&r, "agency"));
        decided |= !patrols(&r).is_empty();
    }
    assert!(decided, "the guards decide and act again after the recovery");
    assert_eq!(json::encode(&s.ownership()), held.1, "and the authority map never moved");
}

fn epoch_int(r: &Value, key: &str) -> i64 {
    r.get("narrative_epoch").and_then(|e| e.get(key)).and_then(Value::as_int).unwrap_or_else(|| panic!("the narrative's epoch says {key}: {:?}", r.get("narrative_epoch")))
}

/// NX-01.T3, second sentence, the narrative as the component that fails: "Component failure and recovery preserve
/// the defined frontier and authority." The host holds the failed narrative out of the ticks (NEXUS §20; I-23): the
/// world and the agency complete theirs, no epoch is asked of it, nothing is routed for it, its state and the
/// authority map stay as they were, and a save made meanwhile loads with it held out. On recovery its first epoch
/// processes every event the world committed while it was out, once, selects the development it had missed, and its
/// request reaches the world and returns. And when it is the world that fails the narrative's read of its events,
/// the narrative processes nothing, keeps the frontier it had, and the next epoch processes each event once.
#[test]
fn a_failed_narrative_is_held_out_and_catches_up_from_its_frontier() {
    let board = Board::new();
    let mut s = open_board(&board);
    let r1 = step(&mut s);
    let mut processed = epoch_int(&r1, "events_processed");
    let held = (s.state_hashes().get("narrative").cloned(), json::encode(&s.ownership()), leases(&s));
    let narrative_issuer = format!("{}:narrative", s.session_id);

    s.suspend_part("narrative").unwrap();
    assert_eq!(s.suspended_parts(), ["narrative"]);
    board_brawl(&mut s, "host:brawl");
    for tick in 2..=4 {
        let r = s.step_tick(tick, 1000).unwrap();
        assert!(ran(&r, "agency") && !ran(&r, "narrative"), "tick {tick}: the agency takes part, the narrative does not");
        assert_eq!(r.get("narrative_epoch"), Some(&Value::Null), "tick {tick}: no epoch is asked of it");
        assert!(r.get("routed_requests").and_then(Value::as_list).unwrap().is_empty() && r.get("narrative_requests").and_then(Value::as_list).unwrap().is_empty(), "tick {tick}: nothing is routed for it");
        assert_eq!(s.world_frontier().unwrap().tick, tick, "the world completes its tick");
        assert_eq!(s.suspended_parts(), ["narrative"], "tick {tick}: it stays out until the host lets it back");
    }
    assert!(!patrols_posted(&board).is_empty(), "the guards went on acting meanwhile");
    assert!(board.handed_by(&narrative_issuer).is_empty(), "the board was asked nothing in the narrative's name");
    assert_eq!((s.state_hashes().get("narrative").cloned(), json::encode(&s.ownership()), leases(&s)), held, "its state, the authority map and the leases are as they were when it failed");

    // A save made while it is held out loads with it held out.
    {
        let twin = Board::new();
        let (mut l, _) = Session::load(&export(), "alife", &s.save().unwrap(), Some(twin.world()), false).unwrap();
        assert_eq!(l.suspended_parts(), ["narrative"], "the suspension is in the save");
        let r = l.step_tick(5, 1000).unwrap();
        assert!(!ran(&r, "narrative") && ran(&r, "agency"));
        assert_eq!(l.state_hashes().get("narrative").cloned(), held.0);
    }

    // Recovery: one epoch for everything it waited for, and the development it had missed.
    s.resume_part("narrative").unwrap();
    assert!(s.suspended_parts().is_empty());
    let r5 = s.step_tick(5, 1000).unwrap();
    assert!(ran(&r5, "narrative"));
    let waited = board.0.borrow().journal.len() as i64;
    assert!(waited >= 3, "the brawl and the guards' notes were committed while it was out: {waited}");
    assert_eq!(epoch_int(&r5, "events_processed"), waited - processed, "every event the world committed while it was out, once");
    assert_eq!(epoch_int(&r5, "tick"), 5, "evaluated at the world's committed frontier");
    assert_eq!(epoch_int(&r5, "occurrences_selected"), 1, "the hearing on the brawl it had not been shown: {:?}", r5.get("narrative_epoch"));
    processed = waited;
    let asked = board.handed_by(&narrative_issuer);
    assert_eq!(asked.iter().filter(|i| i.action_type == "core:place_hold").count(), 1, "its request reaches the board, once");
    let r6 = s.step_tick(6, 1000).unwrap();
    processed += epoch_int(&r6, "events_processed");
    assert_eq!(board.notes("core:place_hold").len(), 1);
    assert!(r6.get("routed_requests").and_then(Value::as_list).unwrap().iter().any(|x| x.get("operation_id").and_then(Value::as_str) == Some(asked[0].operation_id.as_str()) && x.get("status").and_then(Value::as_str) == Some("completed")), "and its result returns to it: {:?}", r6.get("routed_requests"));
    assert_eq!(processed, board.0.borrow().journal.len() as i64, "no event missed, none twice");

    // The world fails the narrative's read at B5 (the second read after the commit): it processes nothing and keeps
    // its frontier; the next epoch processes this tick's events and the next's, once.
    let before = s.state_hashes().get("narrative").cloned();
    board_brawl(&mut s, "host:brawl:2");
    board.fail_reads_after_advance(1, 1);
    let r7 = s.step_tick(7, 1000).unwrap();
    let committed = board.0.borrow().journal.len() as i64;
    assert!(committed > processed, "tick 7 committed events");
    assert_eq!(epoch_int(&r7, "events_processed"), 0, "the narrative could not read them");
    assert_eq!(s.world_frontier().unwrap().tick, 7, "the tick stands");
    assert!(ran(&r7, "agency"), "and the agency was shown its events as ever: {:?}", shown(&r7));
    assert_eq!(shown(&r7).len() as i64, committed - processed);
    let _ = before;
    let r8 = s.step_tick(8, 1000).unwrap();
    assert_eq!(epoch_int(&r8, "events_processed"), board.0.borrow().journal.len() as i64 - processed, "what it could not read and this tick's, once");
    assert_eq!(json::encode(&s.ownership()), held.1, "and the authority map never moved");
}

fn patrols_posted(board: &Board) -> Vec<nexus::Event> {
    board.notes("action:patrol")
}

/// A brawl as a note on the board (the board posts what it is handed under the submitted type).
fn board_brawl(s: &mut Session, id: &str) {
    s.submit(&json::parse(&format!(r#"{{"id":"{id}","type":"example:brawl","params":{{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}}}"#)).unwrap()).unwrap();
}

/// NX-01.T3, second sentence, a world that fails after its commit: the world commits tick 2 and then fails the read
/// of its events at B4. The tick stands at the world (its frontier is tick 2; NEXUS §11: "Do not expose a partially
/// committed tick as a public frontier" is about the world's own commit, which is whole), the agency's decisions
/// committed with it, the agency's cursor and the narrative stay where they were, and the authority map and leases
/// do not move. The same tick stepped again posts nothing more, shows the agency and the host each event once, in
/// order, lets the narrative evaluate them, and from there the run is the run of a session whose world never failed.
#[test]
fn a_world_that_fails_after_its_commit_delivers_each_event_once_on_recovery() {
    let (board, steady) = (Board::new(), Board::new());
    let (mut s, mut t) = (open_board(&board), open_board(&steady));
    step(&mut s);
    step(&mut t);
    board_brawl(&mut s, "host:brawl");
    board_brawl(&mut t, "host:brawl");
    let before = (s.state_hashes().get("narrative").cloned(), json::encode(&s.ownership()), leases(&s));
    board.fail_reads_after_advance(0, 1);
    let err = s.step_tick(2, 1000).err().expect("the tick's delivery fails with the board");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "{err}");
    assert_eq!(s.world_frontier().unwrap().tick, 2, "the world's tick stands");
    let posted = board.0.borrow().journal.len();
    assert_eq!(posted, 3, "the brawl and the two patrols are committed");
    assert_eq!((s.state_hashes().get("narrative").cloned(), json::encode(&s.ownership()), leases(&s)), before, "the narrative, the authority map and the leases are as they were");

    let rt = t.step_tick(2, 1000).unwrap();
    let rs = s.step_tick(2, 1000).unwrap();
    assert_eq!(board.0.borrow().journal.len(), posted, "the retry posts nothing more");
    assert_eq!(shown(&rs), [1, 2, 3], "the agency is shown each committed event once, in order");
    assert_eq!(sequences(&rs), [1, 2, 3], "and so is the host");
    assert_eq!(rs.get("world_events"), rt.get("world_events"));
    assert_eq!(rs.get("narrative_epoch"), rt.get("narrative_epoch"), "the narrative evaluates what the steady run's does");
    assert_eq!(s.state_hashes(), t.state_hashes(), "the recovered session is where the one that never failed is");
    for tick in 3..=6 {
        let (rs, rt) = (s.step_tick(tick, 1000).unwrap(), t.step_tick(tick, 1000).unwrap());
        assert_eq!(rs.get("world_events"), rt.get("world_events"), "tick {tick}");
        assert_eq!(shown(&rs), shown(&rt), "tick {tick}");
        assert_eq!(s.state_hashes(), t.state_hashes(), "tick {tick}");
    }
    assert_eq!((json::encode(&s.ownership()), leases(&s)), (json::encode(&t.ownership()), leases(&t)));
}

/// A call the session refuses changes nothing. The setup is perceived before the first tick or not at all (NEXUS's
/// composition refuses a world cursor set once it has stepped), and a session that asked too late goes on as the
/// session that never asked: the same reports, the same state.
#[test]
fn a_perceive_setup_refused_after_the_first_tick_changes_nothing() {
    let (mut a, mut b) = (open(&["example:hearing"]), open(&["example:hearing"]));
    step(&mut a);
    step(&mut b);
    assert_eq!(a.perceive_setup().err().map(|e| e.code), Some(ErrorCode::InvalidTransition));
    for _ in 0..3 {
        let (ra, rb) = (step(&mut a), step(&mut b));
        assert_eq!(json::encode(&ra), json::encode(&rb), "tick {}: the report", a.tick());
        assert_eq!(a.state_hashes(), b.state_hashes(), "tick {}: the state", a.tick());
    }
}

/// SYS-R04.T3 (NEXUS §9, §11, §14, §20; I-08, I-13, I-23):
/// Panics and timeouts from external `HostWorld`, `DecisionPoint`, and `promotion_callback` implementations
/// are isolated according to the contract: zero unwind, zero partial commitment, unknown-outcome `submit`
/// reconciliation via `status`, fail-closed `DecisionPoint` fallback on panic/timeout, and independent scopes
/// continuing cleanly.
#[test]
fn sys_r04_t3_external_host_world_decision_point_and_promotion_callback_panics_and_timeouts_are_isolated() {
    use blackaxiom_host::HostWorld;
    use nexus::provider::{EventFilter, EventPage, ProjectionPage};
    use nexus::{Advance, Checkpoint, Cursor, Frontier, Intent, Observer, Provider, Receipt, Result, ServiceDescriptor, Tick};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    #[derive(Clone)]
    struct FaultControls {
        panic_advance: Rc<Cell<bool>>,
        slow_advance_ms: Rc<Cell<u64>>,
        slow_submit_after_accept_ms: Rc<Cell<u64>>,
    }

    struct FaultyHostWorld {
        inner: Box<dyn HostWorld>,
        controls: FaultControls,
    }

    impl Provider for FaultyHostWorld {
        fn describe(&self) -> ServiceDescriptor { self.inner.describe() }
        fn get_frontier(&self, scope: &str) -> Result<Frontier> { self.inner.get_frontier(scope) }
        fn query_at(&self, frontier: Option<&Frontier>, query: &Value, observer: &Observer) -> Result<ProjectionPage> {
            self.inner.query_at(frontier, query, observer)
        }
        fn read_events(&self, scope: &str, after: Cursor, through: Option<Cursor>, filter: &EventFilter, observer: &Observer, limit: usize) -> Result<EventPage> {
            self.inner.read_events(scope, after, through, filter, observer, limit)
        }
        fn validate(&self, intent: &Intent) -> Result<nexus::provider::ValidationResult> {
            self.inner.validate(intent)
        }
        fn submit(&mut self, intent: &Intent) -> Result<Receipt> {
            let r = self.inner.submit(intent)?;
            let slow = self.controls.slow_submit_after_accept_ms.replace(0);
            if slow > 0 {
                std::thread::sleep(Duration::from_millis(slow));
            }
            Ok(r)
        }
        fn status(&self, operation_id: &str) -> Result<Receipt> { self.inner.status(operation_id) }
        fn cancel(&mut self, operation_id: &str, reason: &str) -> Result<Receipt> { self.inner.cancel(operation_id, reason) }
    }
    impl Advance for FaultyHostWorld {
        fn advance_to(&mut self, target: Tick, budget: usize) -> Result<Frontier> {
            if self.controls.panic_advance.replace(false) {
                panic!("boom inside HostWorld::advance_to");
            }
            let slow = self.controls.slow_advance_ms.replace(0);
            if slow > 0 {
                std::thread::sleep(Duration::from_millis(slow));
                return Err(nexus::NexusError::new(ErrorCode::ProviderUnavailable, "slow host world aborted before commit"));
            }
            self.inner.advance_to(target, budget)
        }
    }
    impl Checkpoint for FaultyHostWorld {
        fn state_hash(&self) -> String { self.inner.state_hash() }
        fn export_checkpoint(&self) -> Result<Value> { self.inner.export_checkpoint() }
        fn restore_checkpoint(&mut self, checkpoint: &Value) -> Result<()> { self.inner.restore_checkpoint(checkpoint) }
    }
    impl HostWorld for FaultyHostWorld {}

    // 1. HostWorld panic in advance_to: isolated as ProviderUnavailable, zero partial commit, recovery succeeds.
    let board = Board::new();
    let controls = FaultControls {
        panic_advance: Rc::new(Cell::new(false)),
        slow_advance_ms: Rc::new(Cell::new(0)),
        slow_submit_after_accept_ms: Rc::new(Cell::new(0)),
    };
    let fw = Box::new(FaultyHostWorld { inner: board.world(), controls: controls.clone() });
    let mut s = Session::open(&export(), "alife", 1, Some(fw), &["example:hearing".to_string()]).unwrap();
    s.set_provider_timeout(Some(Duration::from_millis(25)));
    s.step_tick(1, 1000).unwrap();

    let hashes_before_panic = s.state_hashes();
    let journal_before_panic = board.0.borrow().journal.len();
    let facts_before_panic = board.0.borrow().facts.clone();
    controls.panic_advance.set(true);
    let err = s.step_tick(2, 1000).expect_err("HostWorld panic must convert to ProviderUnavailable");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "HostWorld panic error: {err}");
    assert_eq!(s.tick(), 1, "world did not advance on HostWorld panic");
    assert_eq!(board.0.borrow().journal.len(), journal_before_panic, "no partial world commit on panic");
    assert_eq!(board.0.borrow().facts, facts_before_panic, "no world facts mutated on panic");
    assert!(board.0.borrow().queued.is_empty(), "submitted intents withdrawn on panic");
    assert_eq!(s.state_hashes().get("agency"), hashes_before_panic.get("agency"), "provisional agency aborted");

    // 2. HostWorld timeout in advance_to (before commit): isolated as ProviderUnavailable, zero partial commit.
    controls.slow_advance_ms.set(45);
    let err = s.step_tick(2, 1000).expect_err("HostWorld timeout must fail as ProviderUnavailable");
    assert_eq!(err.code, ErrorCode::ProviderUnavailable, "HostWorld timeout error: {err}");
    assert_eq!(s.tick(), 1, "world did not advance on timeout");
    assert_eq!(s.state_hashes().get("agency"), hashes_before_panic.get("agency"), "provisional agency aborted on timeout");

    // 3. HostWorld timeout in submit AFTER world accepted the command: reconciled via status without duplicate submit!
    controls.slow_submit_after_accept_ms.set(45);
    let brawl_cmd = json::parse(r#"{"id":"host:reconcile:1","type":"example:brawl","params":{"place":"place:market","culprit":"individual:ben","record":"fact:market_brawl"}}"#).unwrap();
    let reconciled = s.submit(&brawl_cmd).expect("submit timeout after accept must reconcile via status");
    assert_eq!(reconciled.get("operation_id").and_then(Value::as_str), Some("host:reconcile:1"));
    assert_eq!(reconciled.get("status").and_then(Value::as_str), Some("queued"));
    assert_eq!(
        board.0.borrow().submitted.iter().filter(|i| i.operation_id == "host:reconcile:1").count(),
        1,
        "reconciled timeout must not submit a duplicate"
    );
    // Clean recovery step commits tick 2.
    s.set_provider_timeout(None);
    let r2 = s.step_tick(2, 1000).unwrap();
    assert_eq!(r2.get("tick").and_then(Value::as_int), Some(2));

    // 4 & 5. DecisionPoint panic AND timeout: isolated without unwinding; independent scopes continue;
    //        DecisionRequest::Narrative fails closed (Decline) on panic/timeout.
    let dp_calls = Rc::new(Cell::new(0u32));
    let dp_calls_clone = dp_calls.clone();
    let mut s_dp = open(&["example:hearing"]);
    s_dp.set_provider_timeout(Some(Duration::from_millis(20)));
    s_dp.set_decision_point(Box::new(move |req: &animus::decision::DecisionRequest| {
        let n = dp_calls_clone.get() + 1;
        dp_calls_clone.set(n);
        if n == 1 {
            panic!("boom inside DecisionPoint::decide");
        } else if n == 2 {
            std::thread::sleep(Duration::from_millis(45));
            animus::decision::DecisionAnswer::Choose(0)
        } else {
            req.default_answer()
        }
    })).unwrap();
    let r = step(&mut s_dp);
    assert!(r.get("tick").and_then(Value::as_int).unwrap() >= 2, "step completed despite DecisionPoint panic/timeout");
    assert!(dp_calls.get() >= 2, "DecisionPoint was invoked at least twice");
    let dec_log = s_dp.decisions();
    let entries = dec_log.as_list().unwrap();
    assert!(entries.iter().any(|e| e.get("fault").and_then(Value::as_str) == Some("panic")), "DecisionPoint panic recorded: {entries:?}");
    assert!(entries.iter().any(|e| e.get("fault").and_then(Value::as_str) == Some("timeout")), "DecisionPoint timeout recorded: {entries:?}");

    // 6. promotion_callback panic AND timeout: isolated at B4 without unwinding or halting narrative/other scopes.
    let promo_calls = Rc::new(Cell::new(0u32));
    let promo_calls_clone = promo_calls.clone();
    let mut s_promo = open(&["example:hearing"]);
    s_promo.set_provider_timeout(Some(Duration::from_millis(20)));
    s_promo.set_promotion_callback(
        Box::new(move |_q: &Value| {
            let n = promo_calls_clone.get() + 1;
            promo_calls_clone.set(n);
            if n == 1 {
                panic!("boom inside promotion_callback");
            } else {
                std::thread::sleep(Duration::from_millis(45));
                Ok(Value::List(vec!["individual:dee".into()]))
            }
        }),
        &["example:brawl".to_string()],
    ).unwrap();
    let brawl_event = r#"{"type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:ben","record":"place:market","witnesses":["individual:dee"]},"visibility":"witnessed","witnesses":["individual:dee"]}}"#;
    cmd(&mut s_promo, brawl_event);
    let r_p1 = step(&mut s_promo);
    assert!(r_p1.get("narrative_epoch").is_some(), "independent narrative scope continued after promotion_callback panic");
    cmd(&mut s_promo, brawl_event);
    let r_p2 = step(&mut s_promo);
    assert!(r_p2.get("narrative_epoch").is_some(), "independent narrative scope continued after promotion_callback timeout");
    assert_eq!(promo_calls.get(), 2);
    let promos = s_promo.promotions();
    let plist = promos.as_list().unwrap();
    assert_eq!(plist.len(), 2, "both promotion faults recorded: {plist:?}");
    assert_eq!(plist[0].get("fault").and_then(Value::as_str), Some("panic"), "{plist:?}");
    assert_eq!(plist[1].get("fault").and_then(Value::as_str), Some("timeout"), "{plist:?}");
    assert!(plist[0].get("created").and_then(Value::as_list).unwrap().is_empty(), "panic created no actor");
    assert!(plist[1].get("created").and_then(Value::as_list).unwrap().is_empty(), "timeout created no actor");
    let refused_codes: Vec<&str> = plist.iter().flat_map(|p| p.get("refused").and_then(Value::as_list).unwrap_or(&[])).filter_map(|r| r.get("code").and_then(Value::as_str)).collect();
    assert_eq!(refused_codes, ["PROVIDER_UNAVAILABLE", "PROVIDER_UNAVAILABLE"], "both faults recorded PROVIDER_UNAVAILABLE: {plist:?}");
}

/// SYS-R04.T4 (NEXUS §20; I-20):
/// `Session::due_commands`, `Session::host_commands`, and `Session::outcomes` enforce explicit configurable
/// queue and retention budgets (`SessionLimits`): excess queued inputs are rejected with `WORK_LIMIT_REACHED`
/// without silent drop or state mutation, retained telemetry is bounded per policy, and limits persist across
/// `save()`/`load()`.
#[test]
fn sys_r04_t4_session_queue_and_retention_limits_enforce_work_limit_and_bound_telemetry() {
    use blackaxiom_host::SessionLimits;

    let mut s = open(&["example:hearing"]);
    // Zero limits are refused with InvalidSchema.
    assert_eq!(
        s.set_limits(SessionLimits { max_due_commands: 0, max_host_commands: 4, max_retained_outcomes: 4 })
            .unwrap_err()
            .code,
        ErrorCode::InvalidSchema
    );
    assert_eq!(
        s.set_limits(SessionLimits { max_due_commands: 4, max_host_commands: 0, max_retained_outcomes: 4 })
            .unwrap_err()
            .code,
        ErrorCode::InvalidSchema
    );
    assert_eq!(
        s.set_limits(SessionLimits { max_due_commands: 4, max_host_commands: 4, max_retained_outcomes: 0 })
            .unwrap_err()
            .code,
        ErrorCode::InvalidSchema
    );

    let limits = SessionLimits {
        max_due_commands: 2,
        max_host_commands: 2,
        max_retained_outcomes: 3,
    };
    s.set_limits(limits).unwrap();
    assert_eq!(s.limits(), limits);

    // 1. due_commands bound: 2 accepted, 3rd rejected WORK_LIMIT_REACHED without dropping existing 2.
    let d1 = json::parse(r#"{"id":"due:1","type":"core:set_attr","params":{"entity":"place:market","key":"a","value":1}}"#).unwrap();
    let d2 = json::parse(r#"{"id":"due:2","type":"core:set_attr","params":{"entity":"place:market","key":"b","value":2}}"#).unwrap();
    let d3 = json::parse(r#"{"id":"due:3","type":"core:set_attr","params":{"entity":"place:market","key":"c","value":3}}"#).unwrap();
    s.submit_at(5, &d1).unwrap();
    s.submit_at(6, &d2).unwrap();
    let before_due = (s.due_commands(), s.save().unwrap().get("next_op").cloned());
    assert_eq!(s.submit_at(7, &d3).unwrap_err().code, ErrorCode::WorkLimitReached);
    assert_eq!((s.due_commands(), s.save().unwrap().get("next_op").cloned()), before_due, "overflow must not drop or mutate");
    // Identical duplicate of an already-queued due command remains idempotent even at capacity.
    s.submit_at(5, &d1).unwrap();
    assert_eq!(s.due_commands().as_list().unwrap().len(), 2);

    // 2. host_commands bound: 2 accepted, 3rd rejected WORK_LIMIT_REACHED with zero mutation.
    let c1 = json::parse(r#"{"id":"hc:1","type":"core:set_attr","params":{"entity":"place:market","key":"x","value":1}}"#).unwrap();
    let c2 = json::parse(r#"{"id":"hc:2","type":"core:set_attr","params":{"entity":"place:market","key":"y","value":2}}"#).unwrap();
    let c3 = json::parse(r#"{"id":"hc:3","type":"core:set_attr","params":{"entity":"place:market","key":"z","value":3}}"#).unwrap();
    s.submit(&c1).unwrap();
    s.submit(&c2).unwrap();
    let before_hc = (s.state_hashes(), s.save().unwrap().get("next_op").cloned());
    assert_eq!(s.submit(&c3).unwrap_err().code, ErrorCode::WorkLimitReached);
    assert_eq!((s.state_hashes(), s.save().unwrap().get("next_op").cloned()), before_hc, "host_commands overflow must not mutate world or next_op");

    // 3. After stepping, host_commands drains so new commands succeed, and retained telemetry stays <= 3.
    for _ in 0..8 {
        step(&mut s);
    }
    s.submit(&c3).unwrap();
    let tel = s.telemetry();
    let records = tel.get("records").and_then(Value::as_list).unwrap();
    assert!(records.len() <= 3, "retained outcomes must stay within max_retained_outcomes (3): got {}", records.len());
    assert_eq!(tel.get("max_retained").and_then(Value::as_int), Some(3));

    // 4. Limits persist across save/load, and malformed limits in save are rejected in Pass 1.
    let save = s.save().unwrap();
    let (loaded, _) = Session::load(&export(), "alife", &save, None, false).unwrap();
    assert_eq!(loaded.limits(), limits);
    let mut bad_save = save.as_map().unwrap().clone();
    bad_save.insert("limits".into(), json::parse(r#"{"max_due_commands":0,"max_host_commands":2,"max_retained_outcomes":3}"#).unwrap());
    assert_eq!(
        Session::load(&export(), "alife", &Value::Map(bad_save.into()), None, false).err().map(|e| e.code),
        Some(ErrorCode::InvalidSchema)
    );
}

/// INT-03.T4 (NEXUS §8, §10; I-06, I-15, I-16):
/// Filtered journals (events invisible to the agency's scoped observer) advance cursors without triggering
/// false `HISTORY_GAP`s, while a true world `HISTORY_GAP` forwards `Agency::resynchronize` to
/// `AnimusKernel::resynchronize`, triggering bounded observer-scoped snapshot recovery that updates the
/// kernel's cursor, reconstructs beliefs/plans from permitted facts, and discloses zero hidden facts.
#[test]
fn int_03_t4_filtered_journals_do_not_gap_and_true_history_gap_resynchronizes_agency_with_scoped_snapshot() {
    use blackaxiom_host::HostWorld;
    use nexus::provider::{event_readable, EventFilter, EventPage, ProjectionPage};
    use nexus::{cap, Advance, Checkpoint, Cursor, Event, Fact, Frontier, Intent, NexusError, Observer, Provider, Receipt, Result, Revision, ServiceDescriptor, Status, Tick};
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::rc::Rc;

    #[derive(Default)]
    struct GapState {
        tick: Tick,
        journal: Vec<Event>,
        retained_from: Cursor,
        /// (Fact, visibility_policy)
        facts: Vec<(Fact, String)>,
        queued: Vec<Intent>,
        receipts: BTreeMap<String, Receipt>,
        resync_observers: Vec<(String, bool)>,
        prune_on_next_advance: bool,
    }

    struct GapWorld(Rc<RefCell<GapState>>);

    impl GapState {
        fn frontier(&self) -> Frontier {
            Frontier {
                revision: Revision(format!("gap:r{}", self.journal.len())),
                cursor: self.journal.last().map_or(0, |e| e.sequence),
                tick: self.tick,
            }
        }
    }

    impl Provider for GapWorld {
        fn describe(&self) -> ServiceDescriptor {
            let mut d = ServiceDescriptor::new("host:gap_world", "host_world", "0.1.0");
            d.capabilities = BTreeSet::from([
                cap::STATE_QUERY.into(),
                cap::HISTORY_READ.into(),
                cap::ACTION_SUBMIT.into(),
                cap::ACTION_STATUS.into(),
                cap::ACTION_CANCEL.into(),
                cap::CHECKPOINT_EXPORT.into(),
                cap::CHECKPOINT_RESTORE.into(),
            ]);
            d
        }
        fn get_frontier(&self, _scope: &str) -> Result<Frontier> {
            Ok(self.0.borrow().frontier())
        }
        fn query_at(&self, frontier: Option<&Frontier>, query: &Value, observer: &Observer) -> Result<ProjectionPage> {
            let mut s = self.0.borrow_mut();
            let f = s.frontier();
            if let Some(req_f) = frontier {
                if *req_f != f {
                    return Err(NexusError::new(ErrorCode::StaleCursor, "historical frontier unavailable"));
                }
            }
            if query.get("kind").and_then(Value::as_str) == Some("facts") {
                s.resync_observers.push((observer.id.clone(), observer.unrestricted));
                let items: Vec<Value> = s
                    .facts
                    .iter()
                    .filter(|(_, vis)| observer.may_read(vis))
                    .map(|(fact, _)| fact.to_value())
                    .collect();
                return Ok(ProjectionPage { frontier: f, items });
            }
            Ok(ProjectionPage { frontier: f, items: Vec::new() })
        }
        fn read_events(&self, scope: &str, after: Cursor, through: Option<Cursor>, filter: &EventFilter, observer: &Observer, limit: usize) -> Result<EventPage> {
            if scope != nexus::journal::WORLD {
                return Err(NexusError::new(ErrorCode::UnknownReference, format!("unknown scope {scope}")));
            }
            let s = self.0.borrow();
            if s.retained_from > 0 && after < s.retained_from {
                return Err(NexusError::new(
                    ErrorCode::HistoryGap,
                    format!("events before cursor {} were pruned (requested after {after})", s.retained_from),
                ));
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
        fn submit(&mut self, intent: &Intent) -> Result<Receipt> {
            let mut s = self.0.borrow_mut();
            if let Some(r) = s.receipts.get(&intent.operation_id) {
                return Ok(r.clone());
            }
            let r = Receipt::new(&intent.operation_id, Status::Queued);
            s.queued.push(intent.clone());
            s.receipts.insert(intent.operation_id.clone(), r.clone());
            Ok(r)
        }
        fn status(&self, operation_id: &str) -> Result<Receipt> {
            self.0
                .borrow()
                .receipts
                .get(operation_id)
                .cloned()
                .ok_or_else(|| NexusError::new(ErrorCode::UnknownReference, format!("unknown op {operation_id}")))
        }
        fn cancel(&mut self, operation_id: &str, reason: &str) -> Result<Receipt> {
            let mut s = self.0.borrow_mut();
            s.queued.retain(|i| i.operation_id != operation_id);
            let mut r = Receipt::new(operation_id, Status::Cancelled);
            r.message = reason.to_string();
            s.receipts.insert(operation_id.to_string(), r.clone());
            Ok(r)
        }
    }
    impl Advance for GapWorld {
        fn advance_to(&mut self, target: Tick, _budget: usize) -> Result<Frontier> {
            let mut s = self.0.borrow_mut();
            for i in std::mem::take(&mut s.queued) {
                let seq = s.journal.last().map_or(0, |e| e.sequence) + 1;
                let vis = i
                    .parameters
                    .get("visibility")
                    .and_then(Value::as_str)
                    .unwrap_or(nexus::provider::PUBLIC_POLICY)
                    .to_string();
                let ev = Event {
                    event_id: format!("host:gap_world:event:{seq}"),
                    source: "host:gap_world".into(),
                    sequence: seq,
                    tick: target,
                    event_type: i.action_type.clone(),
                    actor_id: i.actor_ref.clone(),
                    subject_ids: i.actor_ref.clone().into_iter().collect(),
                    payload: i.parameters.clone(),
                    cause_event_ids: Vec::new(),
                    correlation_id: Some(i.operation_id.clone()),
                    visibility: vis,
                    schema_version: 1,
                };
                let mut r = Receipt::new(&i.operation_id, Status::Completed);
                r.event_refs = vec![ev.event_id.clone()];
                s.receipts.insert(i.operation_id.clone(), r);
                s.journal.push(ev);
            }
            if s.prune_on_next_advance {
                s.prune_on_next_advance = false;
                let next_seq = s.journal.last().map_or(0, |e| e.sequence) + 10;
                s.journal.push(Event {
                    event_id: format!("host:gap_world:event:{next_seq}"),
                    source: "host:gap_world".into(),
                    sequence: next_seq,
                    tick: target,
                    event_type: "example:pruned_marker".into(),
                    actor_id: None,
                    subject_ids: Vec::new(),
                    payload: Value::Map(BTreeMap::new().into()),
                    cause_event_ids: Vec::new(),
                    correlation_id: None,
                    visibility: nexus::provider::PUBLIC_POLICY.into(),
                    schema_version: 1,
                });
                s.retained_from = next_seq;
                let rev = format!("gap:r{}", s.journal.len());
                s.facts.push((
                    Fact::new("place:market", "brawl_by", Value::Str("individual:cal".into()), target, &rev, "host:gap_world"),
                    nexus::provider::PUBLIC_POLICY.into(),
                ));
                s.facts.push((
                    Fact::new("place:vault", "vault_pin", Value::Str("top_secret_999".into()), target, &rev, "host:gap_world"),
                    "policy:secret_vault".into(),
                ));
            }
            s.tick = target;
            Ok(s.frontier())
        }
    }
    impl Checkpoint for GapWorld {
        fn state_hash(&self) -> String {
            let s = self.0.borrow();
            json::hash(&Value::map([("tick", s.tick.into()), ("cursor", (s.frontier().cursor as i64).into())]))
        }
        fn export_checkpoint(&self) -> Result<Value> {
            let s = self.0.borrow();
            Ok(Value::map([("tick", s.tick.into())]))
        }
        fn restore_checkpoint(&mut self, cp: &Value) -> Result<()> {
            self.0.borrow_mut().tick = cp.get("tick").and_then(Value::as_int).unwrap_or(0);
            Ok(())
        }
    }
    impl HostWorld for GapWorld {}

    let state = Rc::new(RefCell::new(GapState::default()));
    let mut s = Session::open(&export(), "alife", 1, Some(Box::new(GapWorld(state.clone()))), &[]).unwrap();

    // Tick 1: commit a public brawl event so actors form a world-sourced belief ("place:market", "brawl_by") = "individual:ben".
    s.submit(&json::parse(r#"{"id":"host:brawl:1","type":"example:brawl","params":{"place":"place:market","culprit":"individual:ben"}}"#).unwrap()).unwrap();
    s.step_tick(1, 1000).unwrap();

    // Tick 2: commit an invisible private event (filtered journal I-16); must NOT trigger a false gap.
    s.submit(&json::parse(r#"{"id":"host:hidden:1","type":"example:secret_event","params":{"visibility":"host:private_only","secret":"do_not_leak"}}"#).unwrap()).unwrap();
    s.step_tick(2, 1000).unwrap();
    let kernel_resyncs_before = s.animus_kernel().unwrap().resync_count;
    assert_eq!(kernel_resyncs_before, 0, "filtered invisible events must not trigger false HISTORY_GAP");
    let agency_events_before = json::encode(&s.provider_events("agency", 0, 10_000).unwrap());
    assert!(!agency_events_before.contains("provider.resynchronized"), "no false resync on filtered stream");
    let believes_ben = s.animus_kernel().unwrap().beliefs.values().any(|bs| {
        bs.belief("place:market", "brawl_by")
            .is_some_and(|b| b.value == Value::Str("individual:ben".into()))
    });
    assert!(believes_ben, "actors must hold the initial world-sourced brawl_by belief before the gap");

    // Tick 3: prune world history DURING B3 advance_to so B2 runs cleanly and B4 hits a true world HISTORY_GAP!
    state.borrow_mut().prune_on_next_advance = true;
    let r3 = s.step_tick(3, 1000).unwrap();
    let expected_cursor = state.borrow().frontier().cursor;
    assert_eq!(r3.get("tick").and_then(Value::as_int), Some(3));

    // Verify Agency::resynchronize forwarded to AnimusKernel::resynchronize at B4 with a scoped observer!
    let agency_state = s.query("agency", &Value::map([("kind", "state".into())])).unwrap();
    let state_item = &agency_state.get("items").and_then(Value::as_list).unwrap()[0];
    let kernel = s.animus_kernel().unwrap();
    assert_eq!(kernel.resync_count, 1, "B4 HISTORY_GAP must invoke AnimusKernel::resynchronize through Agency::resynchronize");
    assert_eq!(
        state_item.get("provider_cursors").and_then(|m| m.get("nexus")).and_then(Value::as_int),
        Some(expected_cursor as i64),
        "AnimusKernel cursor must advance to snapshot frontier cursor at B4"
    );
    let obs_used = state.borrow().resync_observers.clone();
    assert!(!obs_used.is_empty(), "resynchronize must query world facts at frontier");
    assert!(obs_used.iter().all(|(_, unrestricted)| !unrestricted), "resynchronize must use scoped observer, never unrestricted: {obs_used:?}");

    // Step tick 4 so queued snapshot reconciliation observations are digested into beliefs, and confirm no repeat gap.
    s.step_tick(4, 1000).unwrap();
    let kernel = s.animus_kernel().unwrap();
    assert_eq!(kernel.resync_count, 1, "no repeat gap after B4 recovery");
    let any_believes_rebuilt = kernel.beliefs.values().any(|bs| {
        bs.belief("place:market", "brawl_by")
            .is_some_and(|b| b.value == Value::Str("individual:cal".into()))
    });
    assert!(any_believes_rebuilt, "permitted snapshot fact must reconstruct actor beliefs from ben to cal");
    let any_believes_secret = kernel.beliefs.values().any(|bs| {
        bs.beliefs().iter().any(|b| b.subject == "place:vault" || b.predicate == "vault_pin")
    });
    assert!(!any_believes_secret, "hidden fact must never be disclosed during snapshot resynchronization");

    let agency_events_after = json::encode(&s.provider_events("agency", 0, 10_000).unwrap());
    assert!(agency_events_after.contains("provider.resynchronized"), "agency journal must record provider.resynchronized");
    assert!(!agency_events_after.contains("top_secret_999"), "agency journal must not disclose hidden fact");
}



