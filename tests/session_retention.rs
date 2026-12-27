//! Narrow audit windows must preserve work, checkpoints and replay.
#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

use blackaxiom_host::Session;
use nexus::{json, ErrorCode, Value};

const EXPORT: &str = "tests/fixtures/alife/dist";

fn open() -> Session {
    let mut s = Session::open(EXPORT, "alife", 1, None, &["example:hearing".into()]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    s
}

fn limits() -> Value {
    json::parse(r#"{"agency_events":1,"coordinator_events":1,"max_selection_traces":1,
        "max_activation_trace":1,"max_journal_events":2,"max_concurrent_instances":1}"#).unwrap()
}

fn brawl(s: &mut Session) {
    s.submit(&json::parse(r#"{"type":"core:emit","params":{"event_type":"example:brawl",
        "payload":{"place":"place:market","culprit":"individual:cal","record":"place:market"}}}"#).unwrap()).unwrap();
    for _ in 0..2 {
        s.step_tick(s.tick() + 1, 1000).unwrap();
    }
}

#[test]
fn retention_changes_are_partial_validated_and_resettable() {
    let mut s = open();
    let defaults = s.retention_policy();
    let active = s.set_retention_policy(&limits()).unwrap();
    for key in ["agency_events", "coordinator_events", "max_selection_traces", "max_activation_trace",
        "max_concurrent_instances", "max_consumed_event_records", "unknown"] {
        let n = if matches!(key, "unknown" | "max_consumed_event_records") { 1 } else { 0 };
        assert!(s.set_retention_policy(&Value::map([("agency_ticks", Value::Int(3)), (key, Value::Int(n))])).is_err());
        assert_eq!(s.retention_policy(), active);
    }
    assert!(s.set_retention_policy(&Value::map([("max_journal_events", Value::Int(1))])).is_err());
    assert_eq!(s.retention_policy(), active);
    let reset = Value::Map(limits().as_map().unwrap().keys().map(|key| (key.clone(), Value::Null)).collect());
    assert_eq!(s.set_retention_policy(&reset).unwrap(), defaults);
}

#[test]
fn narrow_journals_keep_pending_requests_and_resume_exactly() {
    let mut s = open();
    s.set_retention_policy(&limits()).unwrap();
    s.set_history_retention(Some(16), Some(16)).unwrap();
    brawl(&mut s);
    assert_eq!(s.retention_policy().get("agency_events"), Some(&Value::Int(1)));
    assert!(!s.host_requests().as_list().unwrap().is_empty());
    let (mut loaded, report) = Session::load(EXPORT, "alife", &s.save().unwrap(), None, false).unwrap();
    assert!(report.get("mismatched").unwrap().as_list().unwrap().is_empty(), "{report:?}");
    assert_eq!(s.retention_policy(), loaded.retention_policy());
    assert_eq!(s.state_hashes(), loaded.state_hashes());
    assert_eq!(s.host_requests(), loaded.host_requests());
    for target in ["agency", "coordinator", "narrative"] {
        for session in [&s, &loaded] {
            assert_eq!(session.provider_events(target, 0, 100).unwrap_err().code, ErrorCode::HistoryGap, "{target}");
        }
    }
    let next = s.tick() + 1;
    assert_eq!(s.step_tick(next, 1000).unwrap(), loaded.step_tick(next, 1000).unwrap());
    assert_eq!(s.state_hashes(), loaded.state_hashes());
}

#[test]
fn recording_replays_policy_changes_and_compaction() {
    let mut s = open();
    s.start_recording().unwrap();
    s.set_retention_policy(&Value::map([("agency_receipts", Value::Int(0))])).unwrap();
    s.set_retention_policy(&limits()).unwrap();
    brawl(&mut s);
    s.set_retention_policy(&Value::map([("agency_events", Value::Null)])).unwrap();
    s.step_tick(s.tick() + 1, 1000).unwrap();
    let recording = s.export_recording().unwrap();
    let steps = recording.get("host").unwrap().as_list().unwrap();
    for target in ["agency", "narrative"] {
        assert!(steps.iter().take(2).any(|step| {
            step.get("journals").and_then(|j| j.get(target)).and_then(Value::as_list)
                .is_some_and(|events| !events.is_empty())
        }), "record the retained {target} suffix even when the previous cursor expired");
    }
    let result = Session::replay_recording(EXPORT, "alife", &recording, None).unwrap();
    assert_eq!(result.get("identical").and_then(Value::as_bool), Some(true), "{result:?}");
}

#[test]
fn agency_window_never_discards_a_games_retry_key() {
    const DIR: &str = "tests/fixtures/village/dist";
    let mut s = Session::open(DIR, "life", 1, None, &[]).unwrap();
    s.set_action_route("performs").unwrap();
    s.perceive_setup().unwrap();
    let emit = |name: &str| Value::map([
        ("id", "game.7".into()), ("type", "core:emit".into()),
        ("params", Value::map([("event_type", name.into()), ("payload", json::parse("{}").unwrap())])),
    ]);
    let command = emit("example:seen");
    s.submit(&command).unwrap();
    assert!(s.set_retention_policy(&Value::map([("agency_receipts", Value::Int(-1))])).is_err());
    s.set_retention_policy(&Value::map([("agency_receipts", Value::Int(0))])).unwrap();
    for _ in 0..48 { s.step_tick(s.tick() + 1, 1_000_000).unwrap(); }
    let w = s.edict_world().unwrap();
    let receipt = w.command_status("game.7").unwrap();
    assert_eq!(w.command_status("intent.1").unwrap_err().code, ErrorCode::StaleCursor);
    let (mut loaded, _) = Session::load(DIR, "life", &s.save().unwrap(), None, false).unwrap();
    assert_eq!(s.state_hashes(), loaded.state_hashes());
    for session in [&mut s, &mut loaded] {
        assert_eq!(session.retention_policy().get("agency_receipts"), Some(&Value::Int(0)));
        let before = session.world_hash();
        assert_eq!(session.submit(&command).unwrap(), receipt.to_value());
        assert_eq!(session.submit(&emit("example:changed")).unwrap_err().code, ErrorCode::DuplicateConflict);
        assert_eq!(before, session.world_hash());
        session.set_retention_policy(&Value::map([("agency_receipts", Value::Null)])).unwrap();
        assert_eq!(session.edict_world().unwrap().command_status("intent.1").unwrap_err().code, ErrorCode::StaleCursor);
    }
}
