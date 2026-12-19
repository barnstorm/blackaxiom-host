//! Stories that wait on a relationship, over EDICT's world as a session composes it: one label space, OMEN reading
//! the world through NEXUS's provider contract. A story sleeps until the value it reads changes, whether a command or
//! decay changes it, and the one story about that pair is the one that wakes.
#![cfg(all(feature = "edict", feature = "omen"))]

use edict::{Content, World, WorldConfig};
use nexus::{Intent, NarrativeRunner, Observer, Provider, Status, Value};
use omen::{CondExpr, ContentPack, DomainConfig, GraphDef, NodeDef, NodeKind, OmenDomain, OutcomeDef, RoleDef, RoleMode, TriBool};
use std::collections::BTreeMap;
use std::time::Instant;

struct Town {
    world: World,
    story: OmenDomain,
    commands: usize,
}

fn command(id: usize, kind: &str, params: Value) -> Intent {
    Intent::from_value(&Value::map([("operation_id", format!("c:{id}").into()), ("issuer_id", "host:test".into()), ("action_type", kind.into()), ("schema_version", 1.into()), ("parameters", params)])).unwrap()
}

impl Town {
    /// `pairs` pairs of people, each with a story that begins once the first resents the second by 60 or more.
    fn new(pairs: usize) -> Town {
        let wire = nexus::Wire::open(nexus::Labels::default());
        let mut world = World::create(WorldConfig::new("world:town", 7), Content::default()).unwrap();
        Provider::join_wire(&mut world, &wire);
        let mut graph = GraphDef::new("example:feud", 1);
        let mut node = NodeDef::new("example:feud_begins", "arc", NodeKind::Observe);
        for name in ["example:holder", "example:target"] {
            let mut role = RoleDef::dynamic(name, "individual");
            role.mode = RoleMode::Context(name.into());
            role.replacement_allowed = false;
            graph.add_role(role);
            node.roles.push(name.into());
        }
        node.eligibility = CondExpr::RelationshipAtLeast { source_role: "example:holder".into(), target_role: "example:target".into(), dimension: "resentment".into(), min_value: 60 };
        node.outcomes = vec![OutcomeDef { id: "done".into(), when: CondExpr::Lit(TriBool::True), order: Some(1), effects: vec![] }];
        graph.add_node(node);
        graph.completion_condition = CondExpr::Lit(TriBool::False);
        let mut pack = ContentPack::new("example:town", "1");
        pack.add_graph(graph);
        let mut story = OmenDomain::create_domain(DomainConfig::new("dom:town", &world.describe().instance_id, 1), pack, &world.describe().capabilities).unwrap();
        NarrativeRunner::join_wire(&mut story, &wire);
        let mut town = Town { world, story, commands: 0 };
        town.tell("core:define_dimension", Value::map([("name", "resentment".into()), ("min", 0.into()), ("max", 100.into()), ("initial", 0.into()), ("decay", 0.into())]));
        town.tell("core:define_dimension", Value::map([("name", "mood".into()), ("min", 0.into()), ("max", 100.into()), ("initial", 0.into()), ("decay", 1.into())]));
        for i in 0..pairs {
            for side in ["a", "b"] {
                let id = format!("person:{side}{i}");
                town.tell("core:create_individual", Value::map([("id", id.as_str().into()), ("display_name", id.as_str().into())]));
            }
        }
        town.world.step().unwrap();
        for i in 0..pairs {
            let context = BTreeMap::from([("example:holder".into(), format!("person:a{i}").into()), ("example:target".into(), format!("person:b{i}").into())]);
            town.story.instantiate_graph("example:feud", context, &format!("start:{i}")).unwrap();
        }
        town
    }

    fn tell(&mut self, kind: &str, params: Value) {
        self.commands += 1;
        self.world.submit_command(&command(self.commands, kind, params)).unwrap();
    }

    fn feel(&mut self, from: &str, to: &str, dimension: &str, value: i64) {
        self.tell("core:set_dimension", Value::map([("from", from.into()), ("to", to.into()), ("dimension", dimension.into()), ("value", value.into())]));
    }

    /// A tick of the world and the narrative's epoch on it: `(stories begun, candidates evaluated)`.
    fn tick(&mut self) -> (i64, usize) {
        self.world.step().unwrap();
        assert_eq!(self.world.command_status(&format!("c:{}", self.commands)).unwrap().status, Status::Completed);
        self.epoch()
    }

    fn epoch(&mut self) -> (i64, usize) {
        let result = self.story.run_epoch(&self.world, &Observer::unrestricted("omen"), 64).unwrap();
        (result.get("occurrences_selected").and_then(Value::as_int).unwrap(), self.story.last_epoch_work().nodes_evaluated)
    }

    fn began(&self) -> Vec<(String, String)> {
        let named = |o: &omen::Occurrence, role: &str| o.bindings[role][0].to_string();
        self.story.instances.values().flat_map(|i| i.occurrences.values()).map(|o| (named(o, "example:holder"), named(o, "example:target"))).collect()
    }
}

#[test]
fn a_story_waiting_on_a_relationship_sleeps_until_that_relationship_changes() {
    let mut town = Town::new(40);
    assert_eq!(town.tick(), (0, 40), "each story is read once when it starts");
    for _ in 0..5 {
        assert_eq!(town.tick(), (0, 0), "nothing changed, nothing is read");
    }
    // Sixty ticks of a feeling fading between a pair no story asks about it.
    town.feel("person:a1", "person:b1", "mood", 50);
    for _ in 0..60 {
        assert_eq!(town.tick(), (0, 0));
    }
    town.feel("person:b7", "person:a7", "resentment", 90);
    assert_eq!(town.tick(), (0, 0), "the other way round is another relationship");
    town.feel("person:a7", "person:b7", "resentment", 59);
    assert_eq!(town.tick(), (0, 1), "read, and it falls short");
    town.feel("person:a7", "person:b7", "resentment", 60);
    let (begun, read) = town.tick();
    assert_eq!(begun, 1);
    assert!(read <= 2, "{read}");
    assert_eq!(town.began(), [("person:a7".to_string(), "person:b7".to_string())]);

    // Saved and loaded, both the world and the narrative begin a new history, and miss nothing.
    town.feel("person:a3", "person:b3", "resentment", 75);
    town.world.step().unwrap();
    let (world, story) = (town.world.export_checkpoint(), town.story.export_checkpoint());
    nexus::Checkpoint::restore_checkpoint(&mut town.world, &world).unwrap();
    town.story.restore_checkpoint(&story).unwrap();
    assert_eq!(town.epoch().0, 1);
    let mut began = town.began();
    began.sort();
    assert_eq!(began, [("person:a3".to_string(), "person:b3".to_string()), ("person:a7".to_string(), "person:b7".to_string())]);
    assert_eq!(town.tick(), (0, 0), "and sleeps again");
}

#[test]
#[ignore = "release measurement: cargo test --release --test dormant_relationships -- --ignored --nocapture"]
fn dormant_relationships_cost_nothing_at_scale() {
    for pairs in [100, 1_000, 5_000] {
        let mut town = Town::new(pairs);
        let start = Instant::now();
        town.tick();
        let first = start.elapsed();
        let mut samples = Vec::new();
        for _ in 0..20 {
            town.world.step().unwrap();
            let start = Instant::now();
            assert_eq!(town.epoch(), (0, 0));
            samples.push(start.elapsed());
        }
        samples.sort();
        town.feel("person:a51", "person:b51", "resentment", 60);
        town.world.step().unwrap();
        let start = Instant::now();
        let (begun, read) = town.epoch();
        let changed = start.elapsed();
        assert_eq!((begun, town.began()), (1, vec![("person:a51".to_string(), "person:b51".to_string())]));
        assert!(read <= 2, "{read}");
        eprintln!("pairs={pairs} first={first:?} idle_median={:?} idle_max={:?} one_change={changed:?} read={read}", samples[10], samples[19]);
    }
}
