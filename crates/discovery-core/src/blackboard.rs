//! The blackboard: shared, typed state of a run.
//!
//! Agents never pass findings to each other through free text only; they record
//! segments, evidence, observations and hypotheses here (via board tools). Later phases
//! read the board. Every write emits an `ArtifactRecorded` event.

use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::event::{EventBus, RunEvent};
use crate::model::{
    Artifact, CoverageEntry, Evidence, GapAccount, Hypothesis, KpiDefinition, MeasurementCheck,
    MeasurementRuler, Observation, Segment,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Note {
    pub agent: String,
    pub text: String,
    pub ts: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BoardState {
    pub segments: Vec<Segment>,
    pub evidence: Vec<Evidence>,
    pub observations: Vec<Observation>,
    pub hypotheses: Vec<Hypothesis>,
    #[serde(default)]
    pub ruler: MeasurementRuler,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<GapAccount>,
    #[serde(default)]
    pub coverage: Vec<CoverageEntry>,
    /// Hypothesis id the run recommends first (one per run; per-segment picks go in notes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    /// Free-form notes agents leave for later phases (plans, caveats).
    pub notes: Vec<Note>,
    #[serde(default)]
    counters: Counters,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Counters {
    evidence: u32,
    observation: u32,
    hypothesis: u32,
}

pub struct Blackboard {
    state: Mutex<BoardState>,
    events: EventBus,
}

impl Blackboard {
    pub fn new(events: EventBus) -> Self {
        Blackboard {
            state: Mutex::new(BoardState::default()),
            events,
        }
    }

    pub fn from_state(state: BoardState, events: EventBus) -> Self {
        Blackboard {
            state: Mutex::new(state),
            events,
        }
    }

    fn emit(&self, artifact: Artifact) {
        self.events.emit(RunEvent::ArtifactRecorded { artifact });
    }

    /// Insert or replace a segment by id. Returns the id.
    pub fn upsert_segment(&self, segment: Segment) -> String {
        let id = segment.id.clone();
        {
            let mut s = self.state.lock().unwrap();
            if let Some(existing) = s.segments.iter_mut().find(|x| x.id == id) {
                *existing = segment.clone();
            } else {
                s.segments.push(segment.clone());
            }
        }
        self.emit(Artifact::Segment(segment));
        id
    }

    /// Add evidence; assigns `E-NNN` when `id` is empty. Returns the id.
    pub fn add_evidence(&self, mut evidence: Evidence) -> String {
        {
            let mut s = self.state.lock().unwrap();
            if evidence.id.is_empty() {
                s.counters.evidence += 1;
                evidence.id = format!("E-{:03}", s.counters.evidence);
            }
            s.evidence.push(evidence.clone());
        }
        let id = evidence.id.clone();
        self.emit(Artifact::Evidence(evidence));
        id
    }

    /// Add an observation; assigns `O-NNN` when `id` is empty. Returns the id.
    pub fn add_observation(&self, mut obs: Observation) -> String {
        {
            let mut s = self.state.lock().unwrap();
            if obs.id.is_empty() {
                s.counters.observation += 1;
                obs.id = format!("O-{:03}", s.counters.observation);
            }
            s.observations.push(obs.clone());
        }
        let id = obs.id.clone();
        self.emit(Artifact::Observation(obs));
        id
    }

    /// Add a hypothesis; assigns `H-NNN` when `id` is empty. Returns the id.
    pub fn add_hypothesis(&self, mut h: Hypothesis) -> String {
        {
            let mut s = self.state.lock().unwrap();
            if h.id.is_empty() {
                s.counters.hypothesis += 1;
                h.id = format!("H-{:03}", s.counters.hypothesis);
            }
            s.hypotheses.push(h.clone());
        }
        let id = h.id.clone();
        self.emit(Artifact::Hypothesis(Box::new(h)));
        id
    }

    /// Mutate a hypothesis in place. Returns the updated copy, or `None` if not found.
    pub fn update_hypothesis(
        &self,
        id: &str,
        f: impl FnOnce(&mut Hypothesis),
    ) -> Option<Hypothesis> {
        let updated = {
            let mut s = self.state.lock().unwrap();
            let h = s.hypotheses.iter_mut().find(|h| h.id == id)?;
            f(h);
            h.clone()
        };
        self.emit(Artifact::Hypothesis(Box::new(updated.clone())));
        Some(updated)
    }

    /// Add or replace a KPI definition (by key) on the measurement ruler.
    pub fn set_kpi(&self, kpi: KpiDefinition) {
        let ruler = {
            let mut s = self.state.lock().unwrap();
            if let Some(k) = s.ruler.kpis.iter_mut().find(|k| k.key == kpi.key) {
                *k = kpi;
            } else {
                s.ruler.kpis.push(kpi);
            }
            s.ruler.clone()
        };
        self.emit(Artifact::Ruler(ruler));
    }

    /// Add or replace a measurement check (by id). A `fail` blocks verdicts.
    pub fn set_check(&self, check: MeasurementCheck) {
        let ruler = {
            let mut s = self.state.lock().unwrap();
            if check.status == crate::model::CheckStatus::Fail {
                s.ruler.verdicts_blocked = true;
            }
            if let Some(c) = s.ruler.checks.iter_mut().find(|c| c.id == check.id) {
                *c = check;
            } else {
                s.ruler.checks.push(check);
            }
            s.ruler.clone()
        };
        self.emit(Artifact::Ruler(ruler));
    }

    pub fn set_gap(&self, gap: GapAccount) {
        self.state.lock().unwrap().gap = Some(gap.clone());
        self.emit(Artifact::Gap(gap));
    }

    pub fn add_coverage(&self, entry: CoverageEntry) {
        self.state.lock().unwrap().coverage.push(entry.clone());
        self.emit(Artifact::Coverage(entry));
    }

    pub fn set_recommended(&self, id: Option<String>) {
        self.state.lock().unwrap().recommended = id;
    }

    pub fn add_note(&self, agent: &str, text: impl Into<String>) {
        let mut s = self.state.lock().unwrap();
        s.notes.push(Note {
            agent: agent.to_string(),
            text: text.into(),
            ts: Some(Utc::now()),
        });
    }

    pub fn snapshot(&self) -> BoardState {
        self.state.lock().unwrap().clone()
    }

    pub fn hypothesis(&self, id: &str) -> Option<Hypothesis> {
        self.state
            .lock()
            .unwrap()
            .hypotheses
            .iter()
            .find(|h| h.id == id)
            .cloned()
    }

    pub fn has_artifact(&self, id: &str) -> bool {
        let s = self.state.lock().unwrap();
        s.segments.iter().any(|x| x.id == id)
            || s.evidence.iter().any(|x| x.id == id)
            || s.observations.iter().any(|x| x.id == id)
            || s.hypotheses.iter().any(|x| x.id == id)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let snap = self.snapshot();
        let json = serde_json::to_vec_pretty(&snap).map_err(std::io::Error::other)?;
        std::fs::write(path, json)
    }

    pub fn load(path: &Path, events: EventBus) -> std::io::Result<Self> {
        let bytes = std::fs::read(path)?;
        let state: BoardState = serde_json::from_slice(&bytes).map_err(std::io::Error::other)?;
        Ok(Self::from_state(state, events))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    #[test]
    fn assigns_ids_and_emits() {
        let bus = EventBus::new(16);
        let mut rx = bus.subscribe();
        let bb = Blackboard::new(bus);
        let id = bb.add_evidence(Evidence {
            id: String::new(),
            kind: EvidenceKind::Note,
            summary: "x".into(),
            source: "test".into(),
            confidence: EvidenceConfidence::Inferred,
            window: None,
            replicated_in: None,
            path: None,
            query: None,
            data: None,
            url: None,
            created_by: "t".into(),
            created_at: Utc::now(),
        });
        assert_eq!(id, "E-001");
        let env = rx.try_recv().unwrap();
        assert!(matches!(env.event, RunEvent::ArtifactRecorded { .. }));
    }
}
