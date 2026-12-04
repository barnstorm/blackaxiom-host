//! The promotion question's default answer: the project's declarations applied in fixed order (Bill's ruling of
//! 2026-12-04: promotion is a host question with a fixed-order default, in place of link's rules). Run on the alife
//! export that the baseline writes; skipped where it is absent.

#![cfg(all(feature = "edict", feature = "animus"))]

use blackaxiom_host::Session;
use nexus::{json, Value};

const EXPORT: &str = "../baseline/runs-phase9c/alife-export/dist";

fn open() -> Option<Session> {
    if !std::path::Path::new(&format!("{EXPORT}/alife.symbols.json")).exists() {
        return None;
    }
    Some(Session::open(EXPORT, "alife", 1, None, &[]).unwrap())
}

/// alife's own declaration, with a need the new actor enters with.
fn rule(cap: i64, when_full: &str) -> Value {
    let cap = cap.to_string();
    let when_full = when_full.to_string();
    json::parse(
        &format!(
            r#"{{"id":"promotion:witness","label":"Whoever sees a brawl is remembered","event_type":"example:brawl","individual":"$witnesses","archetype":"archetype:resident","agent_prefix":"agent","cap":{cap},"when_full":"{when_full}","needs":{{"hunger":321}},"beliefs":[{{"subject":"agent","predicate":"saw_trouble","value":true}},{{"subject":"individual:eve","predicate":"hears_news","value":true}}]}}"#
        ),
    )
    .unwrap()
}

fn step(s: &mut Session) -> Value {
    let t = s.tick() + 1;
    s.step_tick(t, 1000).unwrap()
}

fn brawl(s: &mut Session, culprit: &str) -> Value {
    let cmd = json::parse(&format!(r#"{{"type":"core:emit","params":{{"event_type":"example:brawl","payload":{{"place":"place:market","culprit":"{culprit}","record":"place:market"}}}}}}"#)).unwrap();
    s.submit(&cmd).unwrap();
    step(s)
}

fn newcomer(s: &mut Session, id: &str) {
    let cmd = json::parse(&format!(r#"{{"id":"make:{id}","type":"core:create_individual","params":{{"id":"{id}","display_name":"Newcomer","place":"place:market"}}}}"#)).unwrap();
    s.submit(&cmd).unwrap();
}

fn agents(s: &Session) -> Vec<String> {
    let mut v: Vec<String> = s.animus_kernel().unwrap().agents.keys().cloned().collect();
    v.sort();
    v
}

fn codes(asked: &Value) -> Vec<String> {
    let mut v: Vec<String> = asked.get("refused").and_then(Value::as_list).unwrap_or(&[]).iter().filter_map(|r| r.get("code").and_then(Value::as_str).map(str::to_string)).collect();
    v.sort();
    v
}

fn strs(v: &Value, key: &str) -> Vec<String> {
    v.get(key).and_then(Value::as_list).unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

#[test]
fn the_declarations_answer_in_fixed_order_when_no_callback_is_set() {
    let Some(mut s) = open() else { return };
    step(&mut s);
    // Two individuals who are not actors yet, at the market, so the brawl has more witnesses than the cap allows.
    newcomer(&mut s, "individual:newcomer1");
    newcomer(&mut s, "individual:newcomer2");
    let set = s.set_promotion_rules(&[rule(1, "refuse")]).unwrap();
    assert_eq!(strs(&set, "event_types"), ["example:brawl"]);
    assert_eq!(strs(&set, "rules"), ["promotion:witness"]);

    let r = brawl(&mut s, "individual:cal");
    let promoted = r.get("promoted").and_then(Value::as_list).unwrap();
    assert_eq!(promoted.len(), 1, "the witnesses in order: the actors already, dee, then the cap: {promoted:?}");
    assert_eq!(promoted[0].get("actor").and_then(Value::as_str), Some("agent:dee"));
    assert_eq!(promoted[0].get("individual").and_then(Value::as_str), Some("individual:dee"));
    assert!(agents(&s).contains(&"agent:dee".to_string()), "created through the contract");
    let k = s.animus_kernel().unwrap();
    let dee = &k.agents["agent:dee"];
    assert_eq!(dee.archetype, "archetype:resident", "the declared archetype");
    assert_eq!(dee.needs.get("hunger"), Some(&321), "with the declared need as its starting level");
    assert_eq!(dee.world_entity.as_ref().map(|e| e.local_id.as_str()), Some("dee"), "bound to its individual");
    assert!(k.beliefs["agent:dee"].beliefs.is_empty(), "nothing is copied into the kernel: what it starts knowing goes to the world");
    let Value::List(asked) = s.promotions() else { unreachable!() };
    let asked = asked.first().expect("one question logged");
    assert_eq!(strs(asked, "rules"), ["promotion:witness"]);
    assert_eq!(strs(asked, "created"), ["agent:dee"]);
    assert_eq!(codes(asked), ["CAP_REACHED", "CAP_REACHED", "DUPLICATE_CONFLICT", "DUPLICATE_CONFLICT"], "ada and ben are actors already; the cap refuses the newcomers");

    // The next tick: the world holds what dee starts knowing, and dee's beliefs follow the world's record.
    let r2 = step(&mut s);
    let receipts: Vec<&Value> = r2.get("host_receipts").and_then(Value::as_list).unwrap().iter().filter(|r| r.get("operation_id").and_then(Value::as_str).map_or(false, |id| id.starts_with("host:promote:"))).collect();
    assert_eq!(receipts.len(), 2, "two beliefs put to the world for dee: {receipts:?}");
    assert!(receipts.iter().all(|r| r.get("status").and_then(Value::as_str) == Some("completed")), "{receipts:?}");
    let held: Vec<(String, String, Value)> = s.animus_kernel().unwrap().beliefs["agent:dee"].beliefs.iter().map(|((subject, predicate), b)| (subject.clone(), predicate.clone(), b.value.clone())).collect();
    assert!(held.contains(&("agent".to_string(), "saw_trouble".to_string(), Value::Bool(true))), "dee knows it saw trouble: {held:?}");
    assert!(held.contains(&("individual:eve".to_string(), "hears_news".to_string(), Value::Bool(true))), "and that eve hears news: {held:?}");
}

#[test]
fn retire_oldest_is_the_hosts_own_to_answer() {
    let Some(mut s) = open() else { return };
    step(&mut s);
    newcomer(&mut s, "individual:newcomer1");
    newcomer(&mut s, "individual:newcomer2");
    s.set_promotion_rules(&[rule(1, "retire_oldest")]).unwrap();
    let r = brawl(&mut s, "individual:cal");
    let promoted = r.get("promoted").and_then(Value::as_list).unwrap();
    assert_eq!(promoted.len(), 1, "dee is promoted; the cap is then reached: {promoted:?}");
    let Value::List(asked) = s.promotions() else { unreachable!() };
    let asked = asked.first().unwrap();
    let unsupported: Vec<&Value> = asked.get("refused").and_then(Value::as_list).unwrap().iter().filter(|r| r.get("code").and_then(Value::as_str) == Some("UNSUPPORTED")).collect();
    assert_eq!(unsupported.len(), 1, "the default stops at retire_oldest and says so: {unsupported:?}");
    assert_eq!(unsupported[0].get("message").and_then(Value::as_str), Some("retire_oldest is the host's own to answer: no callback is set"));
    assert_eq!(agents(&s).len(), 6, "nobody was retired and nobody else promoted");
}
