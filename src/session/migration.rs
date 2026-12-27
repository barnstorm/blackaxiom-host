//! Explicit archive evidence for a single export transition. Validation reads
//! the old files supplied by the host, never a list of exceptions in the save.
use super::*;

pub(super) struct Migration<'a> {
    archived: BTreeMap<&'static str, &'a Value>,
    saved_export: &'a str,
    #[cfg(feature = "omen")]
    pub policy: omen::ArchivedReferencePolicy,
}

fn incompatible(what: impl std::fmt::Display) -> NexusError {
    NexusError::new(ErrorCode::IncompatibleVersion, format!("EXPORT_CHANGED: {what}"))
}

// The path is structural. User-supplied record ids appear only in diagnostics.
// List members keep their order, identity and type. New copies of the export
// can tune future observations and reports, never reinterpret existing data.
fn compare(old: &Value, new: &Value, path: &[&str], name: &str) -> Result<()> {
    if old == new {
        return Ok(());
    }
    match path {
        ["world" | "agency" | "symbols", "version"] |
        ["world" | "agency", "package_hash"] |
        ["world", "content_hash"] |
        ["symbols", "hash"] |
        ["world", "content", "reports", "[]", "title" | "body"]
            if old.as_str().is_some() && new.as_str().is_some() => return Ok(()),
        ["agency", "perception_rules", "[]", "confidence"] |
        ["agency", "belief_decay", "[]", "per_tick" | "forget_at"] |
        ["agency", "agents", "[]", "needs" | "preferences", _]
            if old.as_int().is_some() && new.as_int().is_some() => return Ok(()),
        ["world", "initial_records", "entities", "[]", "attrs", _]
            if matches!((old, new), (Value::Int(_), Value::Int(_)) | (Value::Bool(_), Value::Bool(_)) | (Value::Str(_), Value::Str(_))) => return Ok(()),
        _ => {}
    }
    match (old, new) {
        (Value::Map(a), Value::Map(b)) => {
            for (key, from) in a.iter() {
                let at = format!("{name}.{key}");
                let to = b.get(key).ok_or_else(|| incompatible(format!("{at} was removed")))?;
                let mut child = path.to_vec();
                child.push(key.as_str());
                compare(from, to, &child, &at)?;
            }
            if let Some(key) = b.keys().find(|k| !a.contains_key(*k)) {
                return Err(incompatible(format!("{name}.{key} was added")));
            }
        }
        (Value::List(a), Value::List(b)) => {
            let mut child = path.to_vec();
            child.push("[]");
            for i in 0..a.len().max(b.len()) {
                let id = |v: &Value| v.get("id").and_then(Value::as_str).map(str::to_owned);
                let label = a.get(i).or_else(|| b.get(i)).and_then(id).unwrap_or_else(|| i.to_string());
                let at = format!("{name}[{label}]");
                match (a.get(i), b.get(i)) {
                    (Some(from), Some(to)) if id(from) == id(to) => compare(from, to, &child, &at)?,
                    (Some(_), Some(_)) => return Err(incompatible(format!("{at} was removed, renamed or reordered"))),
                    (Some(_), None) => return Err(incompatible(format!("{at} was removed"))),
                    _ => return Err(incompatible(format!("{at} was added"))),
                }
            }
        }
        _ => return Err(incompatible(format!("{name} changed"))),
    }
    Ok(())
}

#[cfg(feature = "omen")]
fn replacements(v: &Value) -> Result<BTreeMap<String, String>> {
    v.as_map().ok_or_else(|| bad("replacement rules must be an object"))?.iter().map(|(old, new)| {
        let new = new.as_str().filter(|name| !name.is_empty()).ok_or_else(|| bad("replacement must name its target"))?;
        if old.as_str().is_empty() {
            return Err(bad("replacement must name its source"));
        }
        Ok((old.to_string(), new.to_string()))
    }).collect()
}

impl<'a> Migration<'a> {
    pub(super) fn parse(block: &'a Value, migration: &'a Value) -> Result<Self> {
        if block.get("recording").is_some_and(|r| *r != Value::Null) {
            return Err(NexusError::new(ErrorCode::PreconditionFailed, "finish the recording before migrating a save"));
        }
        let saved_export = block.get("export_hash").and_then(Value::as_str).ok_or_else(|| bad("missing saved export hash"))?;
        let mut archived = BTreeMap::new();
        for (key, slot) in [
            ("previous_pack", "narrative"), ("previous_agency", "agency"),
            ("previous_world", "world"), ("previous_symbols", "symbols"),
        ] {
            if let Some(v) = migration.get(key) {
                v.as_map().ok_or_else(|| bad(format!("{key} must contain the archived JSON object")))?;
                archived.insert(slot, v);
            }
        }
        if archived.is_empty() {
            return Err(bad("migration requires at least one archived package"));
        }
        #[cfg(feature = "omen")]
        let mut policy = omen::ArchivedReferencePolicy::default();
        #[cfg(feature = "omen")]
        if let Some(pack) = archived.get("narrative") {
            policy.accepted_content_hashes.insert(omen::load::content_pack(pack)?.manifest_hash());
        }
        for (key, rules) in migration.as_map().ok_or_else(|| bad("expected migration object"))? {
            if matches!(key.as_str(), "previous_pack" | "previous_agency" | "previous_world" | "previous_symbols") {
                continue;
            }
            #[cfg(feature = "omen")]
            if archived.contains_key("narrative") {
                let table = match key.as_str() {
                    "graph_replacements" => {
                        policy.graph_replacements = replacements(rules)?;
                        continue;
                    }
                    "node_replacements" => &mut policy.node_replacements,
                    "role_replacements" => &mut policy.role_replacements,
                    "obligation_replacements" => &mut policy.obligation_replacements,
                    _ => return Err(bad(format!("unknown migration field {key}"))),
                };
                for (graph, changes) in rules.as_map().ok_or_else(|| bad("expected replacement rules by graph"))? {
                    for (old, new) in replacements(changes)? {
                        table.insert((graph.to_string(), old), new);
                    }
                }
                continue;
            }
            let _ = rules;
            return Err(bad(format!("unexpected migration field {key} without an OMEN archive")));
        }
        Ok(Self {
            archived,
            saved_export,
            #[cfg(feature = "omen")]
            policy,
        })
    }

    pub(super) fn check_part(&self, scope: &str, current: &Value) -> Result<()> {
        if let Some(old) = self.archived.get(scope) {
            compare(old, current, &[scope], scope)?;
        }
        Ok(())
    }

    pub(super) fn check_export(&self, parts: &BTreeMap<nexus::Text, Value>) -> Result<()> {
        let mut previous = parts.clone();
        for (&slot, &pack) in &self.archived {
            if previous.insert(slot.into(), pack.clone()).is_none() {
                return Err(incompatible(format!("no {slot} package in the target export")));
            }
        }
        if nexus::json::hash(&Value::Map(previous.into())) != self.saved_export {
            return Err(incompatible("archives and unchanged files do not reproduce the saved export"));
        }
        Ok(())
    }

    pub(super) fn check_components(&self, slots: &Slots, cp: &CoordinatedCheckpoint, required: &mut BTreeMap<String, String>) -> Result<()> {
        for (scope, id) in [("world", &slots.world), ("agency", &slots.agency), ("narrative", &slots.narrative)] {
            let Some(pack) = self.archived.get(scope) else { continue };
            let id = id.as_ref().ok_or_else(|| incompatible(format!("missing {scope} slot")))?;
            let old = nexus::json::hash(pack);
            if cp.components.get(id).is_none_or(|c| c.content_hash != old) {
                return Err(incompatible(format!("missing or incompatible prior {scope} checkpoint {id}")));
            }
            required.insert(id.clone(), old);
        }
        Ok(())
    }

    // Validate both layers. The session verifies the component and package
    // locks, then the original engine restores its *unmodified* payload before
    // we translate the content identity on a copy for the target engine.
    pub(super) fn payload(&self, session: &Session, scope: &str, c: &ComponentCheckpoint) -> Result<Value> {
        let Some(old) = self.archived.get(scope) else { return Ok(c.payload.clone()) };
        #[cfg(feature = "edict")]
        if let ("world", WorldKind::Edict(target)) = (scope, &session.world.kind) {
            let pkg = edict::WorldPackage::from_value(old)?;
            let restored = edict::World::restore(target.config().clone(), pkg.content, &c.payload)?;
            if restored.state_hash() != c.state_hash {
                return Err(incompatible(format!("world {} failed its original state hash", c.instance_id)));
            }
            let mut body = c.payload.as_map().ok_or_else(|| bad("invalid world checkpoint"))?.clone();
            body.remove("checksum");
            body.insert("content_hash".into(), target.content().manifest_hash().into());
            let checksum = nexus::json::hash(&Value::Map(body.clone().into()));
            body.insert("checksum".into(), checksum.into());
            return Ok(Value::Map(body.into()));
        }
        #[cfg(feature = "animus")]
        if let ("agency", Some(target)) = (scope, session.agency.as_ref()) {
            let mut original = animus::content::AgentPackage::from_value(old)?.instantiate()?;
            original.cfg.host_writes_state_directly = false;
            original.cfg.journal_retention_ticks = target.kernel.cfg.journal_retention_ticks;
            original.cfg.max_queue_depth = target.kernel.cfg.max_queue_depth;
            original.cfg.catch_up = target.kernel.cfg.catch_up;
            original.restore_snapshot(&c.payload)?;
            if original.state_hash() != c.state_hash {
                return Err(incompatible(format!("agency {} failed its original state hash", c.instance_id)));
            }
            original.content = target.kernel.content.clone();
            return Ok(original.export_snapshot());
        }
        let _ = (old, session);
        // OMEN runs its own archive policy inside restore_checkpoint.
        Ok(c.payload.clone())
    }
}
