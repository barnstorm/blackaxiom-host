//! Release measurements with functional controls. Timings describe the machine
//! running the test. The portable assertions are on completed work and storage.
#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

use blackaxiom_host::Session;
use nexus::{json, CoordinatedCheckpoint, ErrorCode, Value};
use std::time::Instant;

fn timed_tick(s: &mut Session, budget: usize, expected: i64, pending: bool) -> u128 {
    let tick = s.tick() + 1;
    let start = Instant::now();
    let report = s.step_tick(tick, budget).unwrap();
    let micros = start.elapsed().as_micros();
    let epoch = report.get("narrative_epoch").unwrap();
    assert_eq!(epoch.get("occurrences_selected").and_then(Value::as_int), Some(expected));
    assert_eq!(epoch.get("continuation").unwrap().as_str().is_some(), pending);
    assert_eq!(epoch.get("history_gap"), Some(&Value::Bool(false)));
    micros
}

#[test]
#[ignore = "release timings via //checks:session_costs"]
fn burst_and_continuation() {
    const DIR: &str = "tests/fixtures/alife/dist";
    let graphs = vec![String::from("example:hearing"); 66];
    let command = json::parse(r#"{"type":"core:emit","params":{"event_type":"example:brawl","payload":{"place":"place:market","culprit":"individual:cal","record":"place:market"}}}"#).unwrap();
    let mut samples = [vec![], vec![], vec![]];
    // Fresh sessions prevent later samples reusing resolved occurrences.
    // Alternate order and exclude setup, the first pair and report inspection.
    for trial in 0..22 {
        for split in [trial % 2 == 0, trial % 2 != 0] {
            let mut s = Session::open(DIR, "alife", 1, None, &graphs).unwrap();
            s.submit(&command).unwrap();
            if split {
                let first = timed_tick(&mut s, 32, 32, true);
                let resumed = timed_tick(&mut s, 1000, 34, false);
                if trial > 0 {
                    samples[1].push(first);
                    samples[2].push(resumed);
                }
            } else {
                let whole = timed_tick(&mut s, 1000, 66, false);
                if trial > 0 { samples[0].push(whole); }
            }
        }
    }
    for (name, mut times) in ["whole_66", "limited_32", "continued_34"].into_iter().zip(samples) {
        times.sort_unstable();
        println!("epoch {name} n={} median_us={} p95_us={} max_us={}", times.len(), times[10], times[19], times[20]);
    }
}

#[test]
#[ignore = "release storage budget via //checks:session_costs"]
fn busy_village_history_budget() {
    const DIR: &str = "tests/fixtures/village/dist";
    let mut s = Session::open(DIR, "life", 1, None, &[]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    let mut limits = s.limits();
    limits.max_retained_outcomes = 64;
    s.set_limits(limits).unwrap();
    let policy = Value::map([
        ("world_ticks", 24.into()), ("agency_ticks", 24.into()),
        ("agency_receipts", 128.into()), ("agency_events", 128.into()), ("coordinator_events", 128.into()),
    ]);
    s.set_retention_policy(&policy).unwrap();
    let mut last_base = 0;
    for day in [7, 60, 365] {
        while s.tick() < day * 24 {
            s.step_tick(s.tick() + 1, 1_000_000).unwrap();
        }
        let save = s.save().unwrap();
        let bytes = json::encode(&save).len();
        assert!(save.get("unsaved").unwrap().as_list().unwrap().is_empty());
        let hashes = save.get("content_hashes").unwrap().as_map().unwrap().iter()
            .map(|(k, v)| (k.to_string(), v.as_str().unwrap().to_string())).collect();
        let cp = CoordinatedCheckpoint::decode_and_verify(save.get("checkpoint").unwrap().as_str().unwrap(), &hashes).unwrap();
        let slots = s.slots();
        let world = &cp.components[slots.get("world").unwrap().as_str().unwrap()].payload;
        let agency = cp.components[slots.get("agency").unwrap().as_str().unwrap()].payload.get("body").unwrap();
        let base = world.get("journal_base").unwrap().as_int().unwrap();
        let events = world.get("journal").unwrap().as_list().unwrap();
        let decisions = agency.get("journal").unwrap().get("events").unwrap().as_list().unwrap();
        let closed = agency.get("journal_closed").unwrap().as_list().unwrap();
        let history_bytes = json::encode(world.get("journal").unwrap()).len()
            + json::encode(agency.get("journal").unwrap()).len()
            + json::encode(agency.get("journal_closed").unwrap()).len();
        let receipts = world.get("state").unwrap().get("receipts").unwrap();
        let receipt_bytes = json::encode(receipts).len();
        let world_bytes = json::encode(world).len();
        let agency_bytes = json::encode(agency).len();
        println!("village day={day} save_bytes={bytes} history_bytes={history_bytes} world_bytes={world_bytes} receipt_bytes={receipt_bytes} agency_bytes={agency_bytes} discarded={base} world={} decisions={} closed={}",
            events.len(), decisions.len(), closed.len());
        assert!(base > last_base);
        last_base = base;
        // Ten villagers: sleep and talk daily, eight also work. No credit for
        // keeping a small save by dropping the actors' work.
        let actions = events.iter().filter(|e| matches!(e.get("type").and_then(Value::as_str),
            Some("life:sleep" | "life:work" | "life:talk"))).count();
        assert_eq!(actions, 28);
        assert!(events.iter().all(|e| e.get("tick").unwrap().as_int().unwrap() > s.tick() - 24));
        assert_eq!(decisions.len(), 128);
        assert!(!closed.is_empty() && closed.len() <= 25 * 10);
        assert!(history_bytes <= 256 * 1024);
        // Thirty bootstrap operations, plus the acknowledged retry window.
        // Count both live and saved rows and include the fence in the budget.
        let ack = world.get("state").unwrap().get("receipt_ack").unwrap();
        let size = receipts.as_map().unwrap().len();
        assert_eq!(size, 30 + 128);
        assert_eq!(s.edict_world().unwrap().state().receipts.len(), size);
        assert_eq!(ack.get("recent").unwrap().as_list().unwrap().len(), 128);
        let ack_bytes = json::encode(ack).len();
        println!("day={day} receipts={size} ack_bytes={ack_bytes}");
        assert!(receipt_bytes + ack_bytes <= 40 * 1024);
        assert!(bytes <= 2 * 1024 * 1024);
        let (mut restored, report) = Session::load(DIR, "life", &save, None, false).unwrap();
        assert!(report.get("mismatched").unwrap().as_list().unwrap().is_empty());
        assert_eq!(restored.retention_policy(), s.retention_policy());
        let gap = restored.provider_events("world", 0, 1).unwrap_err();
        assert_eq!(gap.code, ErrorCode::HistoryGap);
        assert_eq!(gap.details.get("retained_from").and_then(Value::as_int), Some(base));
        assert_eq!(restored.provider_events("world", base as u64, 1).unwrap(), s.provider_events("world", base as u64, 1).unwrap());
        let next = s.tick() + 1;
        assert_eq!(restored.step_tick(next, 1_000_000).unwrap(), s.step_tick(next, 1_000_000).unwrap());
        assert_eq!(restored.state_hashes(), s.state_hashes());
        s = restored;
    }
}
