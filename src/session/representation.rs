//! A change of representation (NEXUS §13 "Execution, reservations, and fidelity transfer"; ANIMUS 12.2 and addendum
//! A10; BA-CAR-001 SYS-06, ED-03, AN-10): subjects contracted into one aggregate cohort, or a cohort expanded into its
//! subjects again, at the host's request (ANIMUS 12.1: "Select fidelity from ... host requests").
//!
//! Who holds what (rule 2: one owner for each kind of state). The quantities are the world's: each subject's own
//! account (`account:<its world entity>`, the account `$account` names in an action's mapping) while it is
//! individual, and the cohort's account while it is aggregate. The agency holds the representation (each subject's
//! fidelity profile and execution lease) and, while aggregate, the cohort's ledger (who the members are, what each
//! brought in, its obligations, a protected subject's attributes). Neither part reads or changes the other: the
//! session reads the figures from the world through the contract's shared account-quantity query
//! (`nexus::BalanceQuery`), asks the agency to convert, and asks the world for one atomic multi-leg transfer, the
//! contract's shared operation (`nexus::contract::Transfer` under `TRANSFER_ACTION`): any world that answers those two
//! shared names fills the slot, EDICT or the game's own (rules 1 and 2; NEXUS 15: "Cross-reference validation shall
//! use exported schemas, not engine-private records"). NEXUS §13: "For strict multi-owner atomicity, require a shared transaction
//! authority. Otherwise use durable compensation rules and expose intermediate status. Do not report compensated
//! partial execution as atomic success." The session is that compensation: a change is `pending` until the world
//! answers its transfer at the next tick, and then `completed`, or `reverted` in the agency at the same committed
//! boundary, so that at every committed boundary the two representations agree. Where the agency cannot finish or undo
//! its side at that boundary (it refuses the revert, or the expansion after the world committed it, or allocates other
//! quantities than the world moved), the change is `failed`: never reported as done, the agency's scope is suspended
//! (`suspend_part("agency")`, NEXUS 20) so that no subject decides on the two representations while they disagree, and
//! the entry says why (`problem`). The host resolves it and resumes the agency.
//!
//! The order keeps a subject out of action while the world moves what it holds. A contraction converts in the agency
//! at once (an aggregate subject is not handed work) and the world moves the quantities into the cohort's account at
//! its next commit; if the world refuses, the agency undoes the contraction (`AnimusKernel::revert_contraction`: each
//! member the profile and executor it had before, under a new lease, inside its minimum residence too; ANIMUS 12.2:
//! "If conversion fails, preserve the checkpoint and restore the previous profile with a new lease"). An expansion asks the
//! world first, the subjects staying aggregate meanwhile; the agency expands only once the world has committed the
//! quantities back, with the allocations the transfer moved, and does nothing if the world refuses.
//!
//! The safe point (NEXUS §13 "request a safe point"): a subject the host holds (`claim`) or whose executor has an
//! operation the world has not answered is not converted, and the agency refuses a subject with an action under way
//! or inside its minimum residence; one cohort changes once at a time, and a member of a cohort being changed is not
//! handed over. A refused request changes nothing in either part. A change under way is in the save and the record.

// Without an agency there is nothing to convert: the requests are refused, and the helpers go unused.
#![cfg_attr(not(feature = "animus"), allow(dead_code, unused_imports))]

use super::*;
use std::collections::BTreeSet;

/// The two kinds of change.
pub(super) const CONTRACT: &str = "contract";
pub(super) const EXPAND: &str = "expand";
/// What a change is when the agency cannot do its part at the boundary the world answered it at.
pub(super) const FAILED: &str = "failed";

/// A change of representation the world has yet to answer: its kind, the cohort, the world's operation that moves the
/// quantities, the account the cohort holds them in, and what the agency does when the world answers (an expansion's
/// seed and the allocations its transfer moves).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Transition {
    pub kind: String,
    pub cohort: String,
    pub operation_id: String,
    pub account: String,
    pub members: Vec<String>,
    pub seed: u64,
    pub allocations: Value,
}

impl Transition {
    pub(super) fn to_value(&self) -> Value {
        Value::map([
            ("kind", self.kind.as_str().into()),
            ("cohort", self.cohort.as_str().into()),
            ("operation_id", self.operation_id.as_str().into()),
            ("account", self.account.as_str().into()),
            ("members", Value::List(self.members.iter().map(|m| m.as_str().into()).collect())),
            ("seed", (self.seed as i64).into()),
            ("allocations", self.allocations.clone()),
        ])
    }

    pub(super) fn from_value(v: &Value) -> Result<Transition> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| bad(format!("a change of representation in the save lacks {k}")));
        let kind = s("kind")?;
        if kind != CONTRACT && kind != EXPAND {
            return Err(bad(format!("a change of representation is a contract or an expand, not {kind:?}")));
        }
        Ok(Transition {
            kind,
            cohort: s("cohort")?,
            operation_id: s("operation_id")?,
            account: s("account")?,
            members: v.get("members").and_then(Value::as_list).unwrap_or(&[]).iter().filter_map(Value::as_str).map(str::to_string).collect(),
            seed: v.get("seed").and_then(Value::as_int).and_then(|x| u64::try_from(x).ok()).unwrap_or(0),
            allocations: v.get("allocations").cloned().unwrap_or(Value::Null),
        })
    }
}

fn strings(v: &Value, k: &str) -> Vec<String> {
    v.get(k).and_then(Value::as_list).unwrap_or(&[]).iter().filter_map(Value::as_str).map(str::to_string).collect()
}

fn quantities(m: &BTreeMap<String, i64>) -> Value {
    Value::Map(m.iter().map(|(k, v)| (k.into(), Value::Int(*v))).collect())
}

fn leg(from: &str, to: &str, resource: &str, quantity: i64) -> nexus::contract::TransferLeg {
    nexus::contract::TransferLeg { from: from.into(), to: to.into(), resource: resource.into(), quantity }
}

/// The host command that asks the world for the shared atomic transfer (`nexus::contract::TRANSFER_ACTION`, its
/// parameters `nexus::contract::Transfer`): every leg or none.
fn transfer_command(id: &str, legs: Vec<nexus::contract::TransferLeg>) -> Value {
    Value::map([("id", id.into()), ("type", nexus::contract::TRANSFER_ACTION.into()), ("params", nexus::contract::Transfer { legs }.parameters())])
}

impl Session {
    /// Contracts subjects into one aggregate cohort (see the module's documentation). `request`:
    /// `{cohort, members, account, resources, protected?, policy?}` — the cohort's id, the actors it takes in, the
    /// world account it holds their quantities in, the resources it conserves, the subjects whose quantities and
    /// attributes are kept exactly (`protected`), and the reconstruction policy (`exact_preservation`, the default, or
    /// `statistical_redistribution`, which redistributes what is not protected by a seeded rule on expansion).
    ///
    /// Returns `{kind: "contract", cohort, status, operation_id, holdings, receipt}`: `holdings` the figures the world
    /// gave for each member at its frontier; `status` `pending` until the world answers the transfer at the next tick
    /// (`completed` at once when there is nothing to move). That tick's report says what became of it under
    /// `representation`. Refused with nothing changed in either part: `MISSING_CAPABILITY` (no agency),
    /// `INVALID_SCHEMA` (a malformed request or an unknown policy), `UNKNOWN_REFERENCE` (an unknown actor),
    /// `PRECONDITION_FAILED` (a change of the cohort under way, a subject not at a safe point, or the agency's own
    /// refusal: an existing cohort, a member already aggregate, one with an action under way or inside its minimum
    /// residence, a protected subject that is not a member), and the world's refusal of the transfer at submit.
    pub fn contract_cohort(&mut self, request: &Value) -> Result<Value> {
        self.rec_input("contract_cohort", || Value::map([("request", request.clone())]), |s| s.contract_cohort_inner(request))
    }

    /// Expands a cohort into its subjects again (see the module's documentation). `request`: `{cohort, seed?}`; the
    /// seed drives a `statistical_redistribution` cohort's allocation. The world is asked to move each member's
    /// allocation from the cohort's account into the member's own; the subjects stay aggregate until it commits.
    ///
    /// Returns `{kind: "expand", cohort, status, operation_id, allocations, receipt}`. Refused with nothing changed:
    /// `UNKNOWN_REFERENCE` (no such cohort), `PRECONDITION_FAILED` (a change of it under way, a member pinned or inside
    /// its minimum residence), and the world's refusal at submit.
    pub fn expand_cohort(&mut self, request: &Value) -> Result<Value> {
        self.rec_input("expand_cohort", || Value::map([("request", request.clone())]), |s| s.expand_cohort_inner(request))
    }

    /// The changes of representation the world has yet to answer, as data.
    pub fn representation_changes(&self) -> Value {
        Value::List(self.transitions.values().map(Transition::to_value).collect())
    }

    fn under_way(&self, cohort: &str) -> Result<()> {
        if self.transitions.values().any(|t| t.cohort == cohort) {
            return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("a change of representation of {cohort} is under way: the world answers it at the next tick")));
        }
        Ok(())
    }

    /// Whether `actor` is a member of a cohort whose change of representation the world has yet to answer: it is not
    /// handed over meanwhile (NEXUS §13).
    pub(super) fn in_transition(&self, actor: &str) -> bool {
        self.transitions.values().any(|t| t.members.iter().any(|m| m == actor))
    }

    fn next_transfer_id(&self, kind: &str, cohort: &str) -> (u64, String) {
        let next = self.next_op + 1;
        (next, format!("{}:{kind}:{cohort}:{next}", self.session_id))
    }

    #[cfg(feature = "animus")]
    fn contract_cohort_inner(&mut self, request: &Value) -> Result<Value> {
        let field = |k: &str| request.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string).ok_or_else(|| bad(format!("a contraction names its {k}")));
        let cohort = field("cohort")?;
        let account = field("account")?;
        let members = strings(request, "members");
        let resources = strings(request, "resources");
        if members.is_empty() || resources.is_empty() {
            return Err(bad("a contraction names its members and the resources it conserves"));
        }
        let protected: BTreeSet<String> = strings(request, "protected").into_iter().collect();
        let policy_name = request.get("policy").and_then(Value::as_str).unwrap_or("exact_preservation");
        let policy = animus::fidelity::AggregationPolicy::parse(policy_name).ok_or_else(|| bad(format!("no reconstruction policy {policy_name:?}: exact_preservation or statistical_redistribution")))?;
        self.under_way(&cohort)?;
        let a = self.agency.as_ref().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session: nothing to contract"))?;
        // The safe point: every member known, not held by the host, nothing of its executor's unanswered at the world.
        let mut accounts = BTreeMap::new();
        for m in &members {
            if !a.kernel.agents.contains_key(m) {
                return Err(NexusError::new(ErrorCode::UnknownReference, format!("{m} is not an actor")));
            }
            if let Some(executor) = a.claimed.get(m) {
                return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("{m} is held by {executor}: it is not at a safe point for a change of representation")));
            }
            let entity = a.entity_of(m);
            Self::safe_point(&self.dispatched, &self.forwarded_intents, &self.identities, &self.world, m, &entity)?;
            accounts.insert(m.clone(), format!("account:{entity}"));
        }
        // The figures, from the world through the contract, at one frontier.
        let frontier = Provider::get_frontier(&self.world, nexus::journal::WORLD)?;
        let mut holdings: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
        for (m, acct) in &accounts {
            let mut q = BTreeMap::new();
            for r in &resources {
                let query = nexus::BalanceQuery { account: acct.clone(), resource: r.clone() };
                let page = Provider::query_at(&self.world, Some(&frontier), &query.to_value(), &self.observer)?;
                let item = page.items.first().ok_or_else(|| NexusError::new(ErrorCode::UnknownReference, format!("the world gives no balance of {r} for {acct}")))?;
                q.insert(r.clone(), nexus::Balance::from_value(item)?.balance);
            }
            holdings.insert(m.clone(), q);
        }
        // The conversion in the agency, all or nothing (its own refusal leaves it as it was).
        let before = self.agency.as_ref().map(|a| a.kernel.export_snapshot()).unwrap_or(Value::Null);
        let a = self.agency.as_mut().expect("checked above");
        a.kernel.contract_cohort(&cohort, &holdings, policy, protected, &cohort)?;
        let legs: Vec<nexus::contract::TransferLeg> = holdings.iter().flat_map(|(m, q)| q.iter().filter(|(_, v)| **v > 0).map(|(r, v)| leg(&accounts[m], &account, r, *v)).collect::<Vec<_>>()).collect();
        let held = Value::Map(holdings.iter().map(|(m, q)| (m.into(), quantities(q))).collect());
        if legs.is_empty() {
            return Ok(Value::map([("kind", CONTRACT.into()), ("cohort", cohort.as_str().into()), ("status", "completed".into()), ("operation_id", Value::Null), ("holdings", held), ("receipt", Value::Null)]));
        }
        let (candidate_op, id) = self.next_transfer_id(CONTRACT, &cohort);
        let receipt = self.submit_inner(&transfer_command(&id, legs));
        let refused = match &receipt {
            Ok(r) => receipt_terminal(r) && r.get("status").and_then(Value::as_str) != Some("completed"),
            Err(_) => true,
        };
        if refused {
            // The world will not take it: the agency is put back as it was, nothing having happened in between.
            if let Some(a) = self.agency.as_mut() {
                a.kernel.restore_snapshot(&before)?;
            }
            let receipt = receipt?;
            return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("the world refuses the contraction of {cohort}: {}", receipt.get("message").and_then(Value::as_str).unwrap_or_default())).with_details(Value::map([("receipt", receipt)])));
        }
        let receipt = receipt?;
        self.next_op = candidate_op;
        self.transitions.insert(id.clone(), Transition { kind: CONTRACT.into(), cohort: cohort.clone(), operation_id: id.clone(), account, members, seed: 0, allocations: Value::Null });
        Ok(Value::map([("kind", CONTRACT.into()), ("cohort", cohort.as_str().into()), ("status", "pending".into()), ("operation_id", id.as_str().into()), ("holdings", held), ("receipt", receipt)]))
    }

    #[cfg(not(feature = "animus"))]
    fn contract_cohort_inner(&mut self, _request: &Value) -> Result<Value> {
        Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature: nothing to contract"))
    }

    #[cfg(feature = "animus")]
    fn expand_cohort_inner(&mut self, request: &Value) -> Result<Value> {
        let cohort = request.get("cohort").and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string).ok_or_else(|| bad("an expansion names its cohort"))?;
        let seed = match request.get("seed") {
            None | Some(Value::Null) => 0i64,
            Some(Value::Int(s)) => *s,
            Some(_) => return Err(bad("an expansion's seed must be a non-negative integer")),
        };
        let seed = u64::try_from(seed).map_err(|_| bad("an expansion's seed is a whole number, not negative"))?;
        self.under_way(&cohort)?;
        let a = self.agency.as_ref().ok_or_else(|| NexusError::new(ErrorCode::MissingCapability, "no agency in this session: nothing to expand"))?;
        let ledger = a.kernel.fidelity.cohorts.get(&cohort).ok_or_else(|| NexusError::new(ErrorCode::UnknownReference, format!("unknown cohort {cohort}")))?;
        // What the agency would refuse when the world has committed is refused now: the world is not asked to move
        // quantities the agency could not take back.
        let now = a.kernel.tick();
        for m in &ledger.member_ids {
            let agent = a.kernel.agents.get(m).ok_or_else(|| NexusError::new(ErrorCode::UnknownReference, format!("{m} is not an actor")))?;
            if agent.fidelity_pinned || now - agent.fidelity_since_tick < a.kernel.fidelity.min_residence_ticks {
                return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("cohort {cohort}: {m} may not change profile now")));
            }
        }
        // The allocations the policy gives back, computed from the ledger as the agency will compute them.
        let allocations = ledger.expand(seed)?;
        let members = ledger.member_ids.clone();
        let account = self
            .transitions_done
            .get(&cohort)
            .cloned()
            .or_else(|| request.get("account").and_then(Value::as_str).map(str::to_string))
            .ok_or_else(|| bad(format!("an expansion of {cohort} names the account its quantities are held in")))?;
        let accounts: BTreeMap<String, String> = members.iter().map(|m| (m.clone(), format!("account:{}", a.entity_of(m)))).collect();
        let legs: Vec<nexus::contract::TransferLeg> = allocations.iter().flat_map(|(m, q, _)| q.iter().filter(|(_, v)| **v > 0).map(|(r, v)| leg(&account, &accounts[m], r, *v)).collect::<Vec<_>>()).collect();
        let allocated = Value::Map(allocations.iter().map(|(m, q, _)| (m.into(), quantities(q))).collect());
        if legs.is_empty() {
            let a = self.agency.as_mut().expect("checked above");
            a.kernel.expand_cohort(&cohort, seed, animus::DEFAULT_EXECUTOR)?;
            self.transitions_done.remove(&cohort);
            return Ok(Value::map([("kind", EXPAND.into()), ("cohort", cohort.as_str().into()), ("status", "completed".into()), ("operation_id", Value::Null), ("allocations", allocated), ("receipt", Value::Null)]));
        }
        let (candidate_op, id) = self.next_transfer_id(EXPAND, &cohort);
        let receipt = self.submit_inner(&transfer_command(&id, legs))?;
        if receipt_terminal(&receipt) && receipt.get("status").and_then(Value::as_str) != Some("completed") {
            return Err(NexusError::new(ErrorCode::PreconditionFailed, format!("the world refuses the expansion of {cohort}: {}", receipt.get("message").and_then(Value::as_str).unwrap_or_default())).with_details(Value::map([("receipt", receipt)])));
        }
        self.next_op = candidate_op;
        self.transitions.insert(id.clone(), Transition { kind: EXPAND.into(), cohort: cohort.clone(), operation_id: id.clone(), account, members, seed, allocations: allocated.clone() });
        Ok(Value::map([("kind", EXPAND.into()), ("cohort", cohort.as_str().into()), ("status", "pending".into()), ("operation_id", id.as_str().into()), ("allocations", allocated), ("receipt", receipt)]))
    }

    #[cfg(not(feature = "animus"))]
    fn expand_cohort_inner(&mut self, _request: &Value) -> Result<Value> {
        Err(NexusError::new(ErrorCode::MissingCapability, "this library was built without the animus feature: nothing to expand"))
    }

    /// After a tick (or on `step_tick_inner`'s post-B3 error path): each change of representation the world has finally
    /// answered is finished in the agency at this committed boundary (`completed`), or undone there (`reverted`: a
    /// contraction the world refused) or left as it was (`refused`: an expansion the world refused, the subjects still
    /// aggregate), or, where the agency cannot do its part at that boundary, `failed`, with the agency's scope
    /// suspended (see the module's documentation). What became of each is appended to `transition_answers` for the
    /// committed tick report's `representation` (cleared once reported).
    pub(super) fn settle_transitions(&mut self) {
        let answered: Vec<(String, Value)> = self
            .transitions
            .keys()
            .filter_map(|id| {
                self.host_receipts
                    .iter()
                    .find(|r| r.get("operation_id").and_then(Value::as_str) == Some(id.as_str()))
                    .filter(|r| receipt_terminal(r))
                    .cloned()
                    .or_else(|| {
                        self.host_commands
                            .iter()
                            .find(|(cid, r)| cid == id && receipt_terminal(r))
                            .map(|(_, r)| r.clone())
                    })
                    .or_else(|| {
                        Provider::status(&self.world, id)
                            .ok()
                            .filter(|r| r.status.is_terminal())
                            .map(|r| r.to_value())
                    })
                    .map(|r| (id.clone(), r))
            })
            .collect();
        for (id, receipt) in answered {
            let Some(t) = self.transitions.remove(&id) else { continue };
            let completed = receipt.get("status").and_then(Value::as_str) == Some("completed");
            let (status, problem) = self.finish_transition(&t, completed);
            let mut entry = vec![("kind", t.kind.as_str().into()), ("cohort", t.cohort.as_str().into()), ("operation_id", id.as_str().into()), ("status", status.into()), ("receipt", receipt)];
            if let Some(p) = problem {
                entry.push(("problem", p.into()));
            }
            // Never reported as done, and nothing decides on two representations that disagree (NEXUS 13, 20): the
            // agency's scope is suspended until the host resolves the change and resumes it.
            if status == FAILED {
                let suspended = self.suspend_part_inner(nexus::ScheduledPart::Agency.as_str()).is_ok();
                entry.push(("suspended", suspended.into()));
            }
            self.transition_answers.push(Value::map(entry));
        }
    }

    #[cfg(feature = "animus")]
    fn finish_transition(&mut self, t: &Transition, completed: bool) -> (&'static str, Option<String>) {
        let Some(a) = self.agency.as_mut() else { return ("refused", Some("no agency".into())) };
        match (t.kind.as_str(), completed) {
            (CONTRACT, true) => {
                self.transitions_done.insert(t.cohort.clone(), t.account.clone());
                ("completed", None)
            }
            // The world kept the quantities where they were: the subjects return to the profile and executor each had
            // before, under a new lease, inside the minimum residence too (ANIMUS 12.2), and what the ledger would
            // allocate is discarded (the agency holds no inventory). An agency that cannot undo it leaves the subjects
            // aggregate while the world kept their quantities in their own accounts: failed.
            (CONTRACT, false) => match a.kernel.revert_contraction(&t.cohort) {
                Ok(_) => ("reverted", None),
                Err(e) => (FAILED, Some(format!("the world refused the contraction and the agency could not undo it: {e}"))),
            },
            // The world moved the quantities back: the agency expands with the allocations the world moved, or the
            // change failed (the members still aggregate, or holding other figures than the world gave them).
            (EXPAND, true) => {
                self.transitions_done.remove(&t.cohort);
                match a.kernel.expand_cohort(&t.cohort, t.seed, animus::DEFAULT_EXECUTOR) {
                    Ok(allocations) => {
                        let given = Value::Map(allocations.iter().map(|(m, q, _)| (m.into(), quantities(q))).collect());
                        if given == t.allocations {
                            ("completed", None)
                        } else {
                            (FAILED, Some(format!("the world committed the expansion and the agency allocated {} where the world moved {}", nexus::json::encode(&given), nexus::json::encode(&t.allocations))))
                        }
                    }
                    Err(e) => (FAILED, Some(format!("the world committed the expansion and the agency could not expand: {e}"))),
                }
            }
            _ => ("refused", None),
        }
    }

    #[cfg(not(feature = "animus"))]
    fn finish_transition(&mut self, _t: &Transition, _completed: bool) -> (&'static str, Option<String>) {
        ("refused", Some("no agency".into()))
    }
}
