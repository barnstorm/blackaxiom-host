//! Re-export compatibility is opt-in and tied to the exact source packages.
#![cfg(all(feature = "edict", feature = "animus", feature = "omen"))]

use blackaxiom_host::Session;
use nexus::{json, ErrorCode, Value};
use std::fs;
use std::path::PathBuf;

const SOURCE: &str = "tests/fixtures/alife/dist";

struct Export(PathBuf);

impl Export {
    fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("host-archive-{test}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        for suffix in ["symbols", "actorbindings", "animuspack", "edictpack", "cngpack"] {
            let name = format!("alife.{suffix}.json");
            fs::copy(format!("{SOURCE}/{name}"), path.join(name)).unwrap();
        }
        Self(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }

    fn write(&self, suffix: &str, v: &Value) {
        fs::write(self.0.join(format!("alife.{suffix}.json")), json::encode(v)).unwrap();
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn original(suffix: &str) -> Value {
    json::parse(&fs::read_to_string(format!("{SOURCE}/alife.{suffix}.json")).unwrap()).unwrap()
}

fn prior() -> Value {
    Value::map([("previous_world", original("edictpack")), ("previous_agency", original("animuspack"))])
}

fn save() -> Value {
    let mut session = Session::open(SOURCE, "alife", 1, None, &[]).unwrap();
    session.set_history_retention(Some(3), Some(2)).unwrap();
    session.advance_to(4, 1000).unwrap();
    session.save().unwrap()
}

fn field<'a>(mut v: &'a mut Value, path: &[&str]) -> &'a mut Value {
    for &key in path {
        v = match v {
            Value::Map(m) => m.get_mut(key).unwrap(),
            Value::List(l) => &mut l[key.parse::<usize>().unwrap()],
            _ => panic!("bad fixture path {path:?}"),
        };
    }
    v
}

fn tuned_export(test: &str) -> Export {
    let dir = Export::new(test);
    let mut world = original("edictpack");
    let Value::Map(m) = &mut world else { unreachable!() };
    m.remove("package_hash");
    m.remove("content_hash");
    *field(&mut world, &["content", "reports", "0", "title"]) = "Updated report".into();
    *field(&mut world, &["initial_records", "entities", "0", "attrs", "trouble"]) = false.into();
    let world = edict::WorldPackage::from_value(&world).unwrap().to_value();
    dir.write("edictpack", &world);
    let mut actors = original("animuspack");
    let Value::Map(m) = &mut actors else { unreachable!() };
    m.remove("package_hash");
    *field(&mut actors, &["perception_rules", "0", "confidence"]) = 730.into();
    let actors = animus::content::AgentPackage::from_value(&actors).unwrap().to_value();
    dir.write("animuspack", &actors);
    dir
}

#[test]
fn explicit_transition_preserves_state_and_produces_a_native_target_save() {
    let dir = tuned_export("compatible");
    let block = save();
    let untouched = block.clone();
    let (source, _) = Session::load(SOURCE, "alife", &block, None, false).unwrap();
    assert_eq!(Session::load(dir.path(), "alife", &block, None, false).err().unwrap().code, ErrorCode::IncompatibleVersion);
    let (mut migrated, report) = Session::load_migrated(dir.path(), "alife", &block, None, false, &prior()).unwrap();
    assert_eq!(source.state_hashes().get("world"), migrated.state_hashes().get("world"));
    assert_eq!(source.tick(), migrated.tick());
    assert_eq!(block, untouched);
    assert_ne!(report.get("export_hash"), block.get("export_hash"));
    let new_save = migrated.save().unwrap();
    let (mut loaded, second) = Session::load(dir.path(), "alife", &new_save, None, false).unwrap();
    assert!(second.get("mismatched").unwrap().as_list().unwrap().is_empty());
    assert_eq!(loaded.state_hashes(), migrated.state_hashes());
    assert_eq!(loaded.step_tick(5, 1000).unwrap(), migrated.step_tick(5, 1000).unwrap());
}

#[test]
fn old_evidence_must_cover_all_changed_packages_and_the_exact_prior_values() {
    let dir = tuned_export("archive");
    let block = save();
    let mut wrong = prior();
    *field(&mut wrong, &["previous_agency", "perception_rules", "0", "confidence"]) = 780.into();
    for evidence in [wrong, Value::map([("previous_agency", original("animuspack"))])] {
        let err = Session::load_migrated(dir.path(), "alife", &block, None, false, &evidence).err().unwrap();
        assert_eq!(err.code, ErrorCode::IncompatibleVersion);
        assert!(err.message.contains("saved export"));
    }
}

#[test]
fn incompatible_definitions_name_the_exact_record_before_loading() {
    let block = save();
    for (suffix, path, record) in [
        ("edictpack", &["content", "resource_defs"][..], "world.content.resource_defs[example:food]"),
        ("animuspack", &["agents"][..], "agency.agents[agent:ada]"),
    ] {
        let dir = Export::new(suffix);
        let mut target = original(suffix);
        let Value::List(items) = field(&mut target, path) else { unreachable!() };
        items.remove(0);
        dir.write(suffix, &target);
        let err = Session::load_migrated(dir.path(), "alife", &block, None, false, &prior()).err().unwrap();
        assert_eq!(err.code, ErrorCode::IncompatibleVersion);
        assert!(err.message.contains(record), "{}", err.message);
    }
}
