use super::*;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};

pub(super) static GRANTS: Mutex<()> = Mutex::new(());
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantRequest {
    pub repository_id: u64,
    pub root: PathBuf,
    pub expected_revision: u64,
    pub enabled: bool,
    pub expires_at: u64,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Parent {
    id: String,
    repository_id: u64,
    revision: u64,
    session: String,
    created_at: String,
    request_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProvisionRequest {
    pub repository_id: u64,
    pub revision: u64,
    pub request_id: String,
}
#[derive(Serialize, Deserialize)]
struct Grant {
    id: String,
    revision: u64,
    repository_id: u64,
    root: PathBuf,
    common: PathBuf,
    issued: String,
    expires_at: u64,
    verifier: String,
    enabled: bool,
}
fn deny() -> RegistryError {
    RegistryError::ReviewBlocked("repository grant missing, expired, revoked or mismatched".into())
}
fn clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn path(home: &Path, id: u64) -> PathBuf {
    home.join(format!(".aos-grant-{id}.json"))
}
pub fn change_grant(home: &Path, r: GrantRequest) -> Result<Value, RegistryError> {
    let _lock = GRANTS.lock().unwrap();
    let file = path(home, r.repository_id);
    let old: Option<Grant> = store::read_json(&file)?;
    if r.repository_id == 0 || old.as_ref().map_or(0, |g| g.revision) != r.expected_revision {
        return Err(deny());
    }
    let revision = r.expected_revision.checked_add(1).ok_or_else(deny)?;
    if !r.enabled {
        let mut grant = old.ok_or_else(deny)?;
        grant.enabled = false;
        grant.revision = revision;
        grant.verifier.clear();
        store::write_json(&file, &grant)?;
        return Ok(json!({"enabled":false,"revision":revision}));
    }
    let root = r.root.canonicalize().map_err(|_| deny())?;
    let common = root.join(".git").canonicalize().map_err(|_| deny())?;
    if !common.is_dir() || r.expires_at <= clock() || r.expires_at > clock() + 365 * 86400 {
        return Err(deny());
    }
    let token = format!(
        "ptr_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let grant = Grant {
        id: uuid::Uuid::new_v4().to_string(),
        revision,
        root,
        common,
        repository_id: r.repository_id,
        issued: plantool_core::now(),
        expires_at: r.expires_at,
        verifier: plantool_core::sha256_hex(&token),
        enabled: true,
    };
    store::write_json(&file, &grant)?;
    Ok(
        json!({"grant_id":grant.id,"revision":revision,"actor_id":"agentic-os","external_owner":"agentic-os","permissions":["approve-plan"],"repository_id":r.repository_id,"root":grant.root,"expires_at":r.expires_at,"credential":token}),
    )
}
impl Grant {
    fn accepts(&self, token: &str) -> bool {
        let actual = plantool_core::sha256_hex(token);
        self.verifier.len() == 64
            && actual
                .bytes()
                .zip(self.verifier.bytes())
                .fold(0, |x, (a, b)| x | (a ^ b))
                == 0
    }
}
pub fn inspect(home: &Path, id: u64, token: &str) -> Result<Value, RegistryError> {
    let grant: Grant = store::read_json(&path(home, id))?.ok_or_else(deny)?;
    if !grant.accepts(token)
        || !grant.enabled
        || grant.expires_at <= clock()
        || grant.repository_id != id
    {
        return Err(deny());
    }
    Ok(
        json!({"repository_id":id,"grant_id":grant.id,"revision":grant.revision,"root":grant.root,"expires_at":grant.expires_at,"permissions":["approve-plan"],"external_owner":"agentic-os","actor_id":"agentic-os"}),
    )
}
impl LiveSession {
    fn grant(&self, id: u64, revision: u64, session: &Session) -> Result<Grant, RegistryError> {
        let home = self.store.dir.ancestors().nth(3).ok_or_else(deny)?;
        let grant: Grant = store::read_json(&path(home, id))?.ok_or_else(deny)?;
        if !grant.enabled
            || grant.repository_id != id
            || grant.revision != revision
            || grant.expires_at <= clock()
            || session.created_at <= grant.issued
            || session.repo.root.canonicalize().ok().as_ref() != Some(&grant.root)
            || session.repo.common_dir.canonicalize().ok().as_ref() != Some(&grant.common)
            || session.worktree.is_some()
        {
            return Err(deny());
        }
        Ok(grant)
    }
    pub(super) fn validate_parent(&self, p: &Parent, s: &Session) -> Result<(), RegistryError> {
        let grant = self.grant(p.repository_id, p.revision, s)?;
        if grant.id != p.id || p.session != self.key || p.created_at != s.created_at {
            return Err(deny());
        }
        Ok(())
    }
    pub fn provision(&self, token: &str, r: ProvisionRequest) -> Result<Value, RegistryError> {
        let _lock = GRANTS.lock().unwrap();
        let _guard = self.authority.lock().unwrap();
        let session = self.session();
        let grant = self.grant(r.repository_id, r.revision, &session)?;
        if !grant.accepts(token)
            || r.request_id.len() != 64
            || !r.request_id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(deny());
        }
        let parent = Parent {
            id: grant.id,
            repository_id: r.repository_id,
            revision: r.revision,
            session: self.key.clone(),
            created_at: session.created_at,
            request_id: r.request_id,
        };
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(token.as_bytes()).map_err(|_| deny())?;
        mac.update(&serde_json::to_vec(&parent).map_err(|_| deny())?);
        let child = format!("pta_{:x}", mac.finalize().into_bytes());
        self.install_child(parent, child)
    }
}
