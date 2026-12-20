use super::*;
use plantool_core::{AutomationApproval, AutomationPolicy};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyRequest {
    pub expected_revision: u64,
    pub actor_id: String,
    pub label: String,
    pub external_owner: String,
    pub enabled: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalRequest {
    pub plan_sha: String,
    pub policy_revision: u64,
    pub request_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckRequest {
    pub plan_sha: String,
    pub policy_revision: u64,
}
#[derive(Serialize, Deserialize)]
struct Capability {
    #[serde(default)]
    parent: Option<grants::Parent>,
    revision: u64,
    hash: String,
}
fn rejected(reason: &str) -> RegistryError {
    RegistryError::ReviewBlocked(reason.into())
}
impl LiveSession {
    pub fn external_owned(&self) -> bool {
        self.lock().state.automation.external_owner.is_some()
    }
    pub fn automation_policy(&self) -> serde_json::Value {
        let g = self.lock();
        serde_json::json!({"policy":g.state.automation.policies.last(),"external_owner":g.state.automation.external_owner})
    }
    pub fn set_automation_policy(
        &self,
        r: PolicyRequest,
    ) -> Result<serde_json::Value, RegistryError> {
        let _guard = self.authority.lock().unwrap_or_else(|e| e.into_inner());
        self.install_policy(r, None, None)
    }
    pub(super) fn install_child(
        &self,
        parent: grants::Parent,
        child: String,
    ) -> Result<serde_json::Value, RegistryError> {
        if self.lock().state.automation.policies.last().is_some() {
            let cap: Capability =
                store::read_json(&self.store.dir.join(".automation-capability.json"))?
                    .ok_or_else(|| rejected("missing capability"))?;
            if cap.parent.as_ref() != Some(&parent) {
                return Err(rejected("session already has a different policy"));
            }
            self.authenticate_automation(&child)?;
            let mut view = self.automation_policy();
            view["credential"] = serde_json::json!(child);
            return Ok(view);
        }
        self.install_policy(
            PolicyRequest {
                expected_revision: 0,
                actor_id: "agentic-os".into(),
                label: "Agentic OS repository approval".into(),
                external_owner: "agentic-os".into(),
                enabled: true,
            },
            Some(parent),
            Some(child),
        )
    }
    fn install_policy(
        &self,
        r: PolicyRequest,
        parent: Option<grants::Parent>,
        child: Option<String>,
    ) -> Result<serde_json::Value, RegistryError> {
        if r.actor_id.is_empty()
            || r.actor_id.len() > 64
            || !r
                .actor_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
            || ["human", "owner", "agent", "you"].contains(&r.actor_id.as_str())
            || r.label.trim().is_empty()
            || r.label.len() > 120
            || r.external_owner != "agentic-os"
        {
            return Err(rejected("invalid scoped automation policy"));
        }
        let mut g = self.lock();
        let revision = g.state.automation.policies.last().map_or(0, |p| p.revision);
        if revision != r.expected_revision {
            return Err(rejected("policy revision changed"));
        }
        if !g.runs.is_empty() {
            return Err(rejected(
                "hosted run history prevents external ownership claim",
            ));
        }
        let policy = AutomationPolicy {
            revision: revision + 1,
            actor_id: r.actor_id,
            label: r.label,
            external_owner: r.external_owner,
            enabled: r.enabled,
            permissions: vec!["approve-plan".into()],
            at: plantool_core::now(),
        };
        let credential = child.unwrap_or_else(|| {
            format!(
                "pta_{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            )
        });
        let capability = Capability {
            parent,
            revision: policy.revision,
            hash: plantool_core::sha256_hex(&credential),
        };
        let path = self.store.dir.join(".automation-capability.json");
        crate::store::write_json(&path, &capability)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(anyhow::Error::from)?;
        }
        g.state.automation.external_owner = Some(policy.external_owner.clone());
        g.state.automation.policies.push(policy.clone());
        self.persist_state(&g)?;
        Ok(
            serde_json::json!({"policy":policy,"credential":if policy.enabled {Some(credential)} else {None}}),
        )
    }
    pub fn authenticate_automation(&self, credential: &str) -> Result<(), RegistryError> {
        let g = self.lock();
        let policy = g
            .state
            .automation
            .policies
            .last()
            .ok_or_else(|| rejected("automation policy unavailable"))?;
        let cap: Capability =
            crate::store::read_json(&self.store.dir.join(".automation-capability.json"))?
                .ok_or_else(|| rejected("automation credential unavailable"))?;
        if let Some(parent) = &cap.parent {
            self.validate_parent(parent, &g.session)?;
        }
        let actual = plantool_core::sha256_hex(credential);
        let different = actual
            .bytes()
            .zip(cap.hash.bytes())
            .fold(actual.len() ^ cap.hash.len(), |a, (x, y)| {
                a | usize::from(x ^ y)
            });
        if !policy.enabled || cap.revision != policy.revision || different != 0 {
            return Err(rejected("automation credential invalid or revoked"));
        }
        Ok(())
    }
    pub fn authorization(&self) -> Result<serde_json::Value, RegistryError> {
        let physical = self
            .store
            .read_doc(DocKind::Plan)?
            .map(|s| plantool_core::sha256_hex(&s));
        let g = self.lock();
        let policy = g.state.automation.policies.last();
        let approval = g.state.automation.approvals.last();
        let blockers = plantool_core::review::owner_blockers(&g.state.comments);
        let mut reasons = Vec::new();
        if let Some(policy) = policy {
            let cap: Option<Capability> =
                store::read_json(&self.store.dir.join(".automation-capability.json"))?;
            if !cap.is_some_and(|cap| {
                cap.revision == policy.revision
                    && cap
                        .parent
                        .as_ref()
                        .is_none_or(|p| self.validate_parent(p, &g.session).is_ok())
            }) {
                reasons.push("repository authority unavailable");
            }
        }
        if !policy.is_some_and(|p| p.enabled) {
            reasons.push("automation policy unavailable or revoked");
        }
        if !blockers.is_empty() {
            reasons.push("unresolved owner blockers");
        }
        if physical.is_none() {
            reasons.push("plan unavailable");
        }
        if !matches!(g.state.stage, Stage::Approved | Stage::Implementing) {
            reasons.push("plan approval stage is no longer active");
        }
        if !approval.is_some_and(|a| {
            Some(a.plan_sha.as_str()) == physical.as_deref()
                && policy.is_some_and(|p| {
                    p.revision == a.policy_revision
                        && p.actor_id == a.actor_id
                        && p.external_owner == a.external_owner
                })
        }) {
            reasons.push("exact current plan and policy are not approved");
        }
        if !g.runs.is_empty() {
            reasons.push("hosted run history conflicts with external ownership");
        }
        if g.state.automation.external_owner.as_deref() != Some("agentic-os") {
            reasons.push("external execution ownership unavailable");
        }
        Ok(
            serde_json::json!({"policy":policy,"approval":approval,"current_plan_sha":physical,"external_owner":g.state.automation.external_owner,"ready_to_implement":reasons.is_empty(),"reasons":reasons,"blockers":blockers,"human_approval":g.state.approved.as_ref().filter(|a|a.authority.is_none()),"input_authority":"automation may approve the exact plan only; owner controls policy and blockers"}),
        )
    }
    pub fn approve_automation(
        &self,
        credential: &str,
        r: ApprovalRequest,
    ) -> Result<serde_json::Value, RegistryError> {
        let _grant = grants::GRANTS.lock().unwrap();
        let _guard = self.authority.lock().unwrap_or_else(|e| e.into_inner());
        self.authenticate_automation(credential)?;
        self.capture_doc(DocKind::Plan)?;
        if r.request_id.contains(credential)
            || r.request_id.is_empty()
            || r.request_id.len() > 160
            || !r
                .request_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(rejected("invalid approval request identity"));
        }
        {
            let mut g = self.lock();
            let policy = g
                .state
                .automation
                .policies
                .last()
                .filter(|p| p.enabled && p.revision == r.policy_revision)
                .cloned()
                .ok_or_else(|| rejected("policy revision stale or revoked"))?;
            if let Some(old) = g
                .state
                .automation
                .approvals
                .iter()
                .find(|a| a.request_id == r.request_id)
            {
                if old.plan_sha != r.plan_sha || old.policy_revision != r.policy_revision {
                    return Err(rejected("approval request identity conflict"));
                }
            } else {
                if g.docs.get(&DocKind::Plan).map(|d| d.sha.as_str()) != Some(r.plan_sha.as_str()) {
                    return Err(rejected("plan SHA is stale"));
                }
                if !matches!(g.state.stage, Stage::PlanReview | Stage::Approved) {
                    return Err(rejected("session is not in plan review"));
                }
                if !plantool_core::review::owner_blockers(&g.state.comments).is_empty() {
                    return Err(rejected("unresolved owner blockers"));
                }
                if !g.runs.is_empty()
                    || g.state.automation.external_owner.as_deref() != Some("agentic-os")
                {
                    return Err(rejected("external execution ownership unavailable"));
                }
                let approval = AutomationApproval {
                    approval_id: uuid::Uuid::new_v4().simple().to_string(),
                    request_id: r.request_id,
                    actor_kind: Actor::Automation,
                    actor_id: policy.actor_id,
                    policy_label: policy.label,
                    policy_revision: policy.revision,
                    plan_sha: r.plan_sha.clone(),
                    external_owner: policy.external_owner,
                    at: plantool_core::now(),
                };
                g.state.approved = Some(plantool_core::Approval {
                    authority: Some(approval.clone()),
                    sha: r.plan_sha,
                    at: approval.at.clone(),
                    override_reason: None,
                    open_blockers: vec![],
                });
                g.state.automation.approvals.push(approval);
                g.state.plan_revision_pending = false;
                let from = g.state.stage;
                g.state.stage = Stage::Approved;
                self.broadcast(
                    &mut g,
                    LiveEvent::StageChanged {
                        from,
                        to: Stage::Approved,
                        actor: Actor::Automation,
                    },
                );
                self.persist_state(&g)?;
            }
        }
        let result = self.authorization()?;
        if result["ready_to_implement"] != true {
            return Err(rejected("approval is no longer current"));
        }
        Ok(result)
    }
    pub fn check_authorization(
        &self,
        credential: &str,
        r: CheckRequest,
    ) -> Result<serde_json::Value, RegistryError> {
        let _grant = grants::GRANTS.lock().unwrap();
        let _guard = self.authority.lock().unwrap_or_else(|e| e.into_inner());
        self.authenticate_automation(credential)?;
        let v = self.authorization()?;
        if v["ready_to_implement"] != true
            || v["current_plan_sha"] != r.plan_sha
            || v["policy"]["revision"] != r.policy_revision
        {
            return Err(rejected(
                "exact plan or policy authorization is stale, blocked or revoked",
            ));
        }
        Ok(v)
    }
}
