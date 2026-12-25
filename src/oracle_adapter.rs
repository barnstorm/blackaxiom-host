//! `OracleDecisionAdapter`: ORACLE's algorithms behind ANIMUS's decision-provider trait (BA-CAR-001 NX-01.T1; D9:
//! "AN-04.T2, AN-05 and AN-06 take road (b) of D1 through an adapter outside the engines").
//!
//! The adapter lives in the host library, which is not an engine: ANIMUS links no decision library and ORACLE links
//! no engine (AGENTS.md rule 1; ORACLE DEC-001; ANIMUS AN-V044). It is compiled only with the `animus` and `oracle`
//! features together, and nothing requires it: a session without it decides by the kernel's own stages or by the
//! host's own code.
//!
//! It uses ORACLE as ORACLE §4 calls "Direct algorithm" ("Game calls a generic algorithm directly"; §16: "Each module
//! shall expose a direct library API"; "Do not require the decision core for direct use of an algorithm"):
//!
//! - the goal stage (ORACLE §21: "Goal evaluator | Goal selection stage") is `oracle::algorithms::UtilityEvaluator`
//!   over the request's candidates, each candidate's utility terms its factors, within the stage's work budget (the
//!   most candidates considered);
//! - the plan stage (ORACLE §21: "Planner | Planning stage") is `oracle::algorithms::GoapSearch` over the subject's
//!   belief snapshot, the goal's desired state and the action definitions grounded as ANIMUS grounds them, within the
//!   stage's work budget (node expansions).
//!
//! A request and a result are ANIMUS's own shapes; the adapter adds no name to either side. The kernel records every
//! call under the provider's name (`AnimusKernel::decision_records`), validates what comes back and turns an accepted
//! plan into intents itself: ORACLE proposes and commits nothing (DEC-008).

use animus::decision::{DecisionProvider, GoalRequest, GoalResult, PlanOutcome, PlanRequest};
use animus::motivation::{plan_duration, ActivePlan, RANK_SCALE};
use nexus::{ErrorCode, NexusError, Result, Value};
use oracle::algorithms::{GoapAction, GoapOutcome, GoapSearch, UtilityCandidate, UtilityEvaluator};
use std::collections::{BTreeMap, BTreeSet};

/// ORACLE's utility evaluation and GOAP search as one ANIMUS decision provider, registered with a kernel under
/// `name`; a decision profile's stage names it by that name.
pub struct OracleDecisionAdapter {
    name: String,
    /// The scoring policy of the goal stage (ORACLE §16.1: weights, the minimum score). The default weighs every
    /// term once, so a candidate's score is the sum of its utility terms.
    pub evaluator: UtilityEvaluator,
}

impl OracleDecisionAdapter {
    pub fn new(name: &str) -> Self {
        OracleDecisionAdapter { name: name.to_string(), evaluator: UtilityEvaluator { weights: BTreeMap::new(), min_score: i64::MIN } }
    }
}

impl DecisionProvider for OracleDecisionAdapter {
    fn name(&self) -> &str {
        &self.name
    }

    /// The goal stage: ORACLE ranks the eligible candidates by the weighted sum of their terms (a term whose input
    /// is unknown contributes nothing), highest first and the lowest id first among equals, considering at most
    /// `budget` of them. No eligible candidate within the budget is `BudgetExhausted` when the budget hid some, and
    /// `None` otherwise.
    fn select_goal(&mut self, request: &GoalRequest) -> Result<GoalResult> {
        let candidates: Vec<UtilityCandidate> = request
            .candidates
            .iter()
            .map(|c| UtilityCandidate {
                id: c.goal_id.clone(),
                eligible: c.eligible,
                factors: c.terms.iter().filter_map(|(label, contribution)| contribution.map(|v| (label.clone(), v))).collect(),
                payload: Value::Null,
            })
            .collect();
        let ranking = self.evaluator.evaluate(&candidates, request.budget);
        Ok(match ranking.ranked.first() {
            Some((goal_id, _, _)) => GoalResult::Selected(goal_id.clone()),
            None if ranking.budget_exhausted => GoalResult::BudgetExhausted,
            None => GoalResult::None,
        })
    }

    /// The plan stage: ORACLE's GOAP search from the subject's belief snapshot (with where it is) to the goal's
    /// desired state, over the request's action definitions grounded from those beliefs as the kernel grounds them:
    /// the actions the subject has the capabilities for, one planning action per binding, a ranked parameter's
    /// position breaking ties below the base cost, and the excluded groundings (those cooling down) left out. The
    /// result is the kernel's own: a plan with the facts its steps depend on, or the search's disposition, the
    /// definitions whose candidate sets were cut, and the expansions spent.
    ///
    /// ORACLE's GOAP does not search under an execution window. A request that carries one is answered with the
    /// plan only when that plan fits the window; otherwise the provider says so (`UNSUPPORTED`), the kernel records
    /// `PROVIDER_FAILED` and the subject keeps what it has. It never claims that no plan fits.
    fn plan(&mut self, request: &PlanRequest) -> Result<PlanOutcome> {
        let mut initial = request.beliefs.to_symbolic_state();
        if let Some(location) = &request.agent.location {
            initial.insert(animus::vocabulary::LOCATION_FACT.into(), location.as_str().into());
        }
        let mut cut: Vec<String> = Vec::new();
        let mut depends: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut actions: Vec<GoapAction> = Vec::new();
        for definition in request.actions.iter().filter(|a| a.required_capabilities.iter().all(|c| request.agent.capabilities.contains(c))) {
            let ranked = definition.parameters.iter().any(|p| p.rank_by.is_some());
            let (grounded, truncated) = definition.ground_at(&request.beliefs, request.agent.location.as_deref());
            if truncated {
                cut.push(definition.id.clone());
            }
            for (position, g) in grounded.into_iter().enumerate() {
                if request.excluded.contains(&g.id) {
                    continue;
                }
                let cost = g.cost * RANK_SCALE + if ranked { position as i64 } else { 0 };
                depends.insert(g.id.clone(), g.preconditions.keys().map(|k| k.to_string()).collect());
                actions.push(GoapAction::exact(&g.id, cost, g.preconditions, g.effects));
            }
        }
        let mut search = GoapSearch::new(initial, request.goal.desired_state.clone(), actions)?;
        let (result, work) = match search.step(request.budget) {
            GoapOutcome::Solved { plan, cost, expansions } => {
                if let Some(window) = request.temporal {
                    if !window.feasible(request.tick, plan_duration(&plan, &request.actions)) {
                        return Err(NexusError::new(ErrorCode::Unsupported, format!("{}: the plan found does not fit the goal's execution window, and ORACLE's GOAP does not search under one", self.name)));
                    }
                }
                let dependencies = plan.iter().filter_map(|step| depends.get(step)).flatten().cloned().collect();
                (Ok(ActivePlan { goal_id: request.goal.id.clone(), steps: plan, next_step: 0, cost: cost / RANK_SCALE, dependencies, valid: true }), expansions)
            }
            GoapOutcome::ProvenInfeasible { expansions } => (Err(animus::GoapOutcome::ProvenInfeasible { expansions }), expansions),
            GoapOutcome::BudgetExhausted { expansions } => (Err(animus::GoapOutcome::BudgetExhausted { expansions }), expansions),
        };
        Ok(PlanOutcome { result, cut, work: Some(work) })
    }
}
