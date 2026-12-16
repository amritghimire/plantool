use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationPolicy {
    pub revision: u64,
    pub actor_id: String,
    pub label: String,
    pub external_owner: String,
    pub enabled: bool,
    pub permissions: Vec<String>,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutomationApproval {
    pub approval_id: String,
    pub request_id: String,
    pub actor_kind: crate::Actor,
    pub actor_id: String,
    pub policy_label: String,
    pub policy_revision: u64,
    pub plan_sha: String,
    pub external_owner: String,
    pub at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AutomationState {
    #[serde(default)]
    pub policies: Vec<AutomationPolicy>,
    #[serde(default)]
    pub approvals: Vec<AutomationApproval>,
    #[serde(default)]
    pub external_owner: Option<String>,
}
