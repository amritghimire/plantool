use super::{actor_from, sessions::resolve, ApiError};
use crate::{
    registry::{ApprovalRequest, CheckRequest, PolicyRequest},
    AppState,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use plantool_core::Actor;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/sessions/{repo}/{slug}/automation-policy",
            get(policy).put(set_policy),
        )
        .route("/sessions/{repo}/{slug}/automation-approval", post(approve))
        .route("/sessions/{repo}/{slug}/authorization", get(authorization))
        .route("/sessions/{repo}/{slug}/authorization/check", post(check))
}
fn credential(headers: &HeaderMap) -> Result<&str, ApiError> {
    headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .ok_or_else(|| {
            ApiError(
                StatusCode::UNAUTHORIZED,
                "scoped automation credential required".into(),
            )
        })
}
fn authenticate(s: &crate::registry::LiveSession, h: &HeaderMap) -> Result<(), ApiError> {
    s.authenticate_automation(credential(h)?).map_err(|_| {
        ApiError(
            StatusCode::UNAUTHORIZED,
            "automation credential invalid or revoked".into(),
        )
    })
}
async fn policy(
    State(state): State<AppState>,
    Path((repo, slug)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(
        resolve(&state, &format!("{repo}/{slug}"), None)?.automation_policy(),
    ))
}
async fn set_policy(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((repo, slug)): Path<(String, String)>,
    Json(body): Json<PolicyRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if actor_from(&headers, &state) != Actor::Human {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "only the owner can grant or change automation policy".into(),
        ));
    }
    Ok(Json(
        resolve(&state, &format!("{repo}/{slug}"), None)?.set_automation_policy(body)?,
    ))
}
async fn authorization(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((repo, slug)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let s = resolve(&state, &format!("{repo}/{slug}"), None)?;
    if headers.contains_key("authorization") {
        authenticate(&s, &headers)?;
    }
    Ok(Json(s.authorization()?))
}
async fn approve(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((repo, slug)): Path<(String, String)>,
    Json(body): Json<ApprovalRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let s = resolve(&state, &format!("{repo}/{slug}"), None)?;
    authenticate(&s, &headers)?;
    Ok(Json(s.approve_automation(credential(&headers)?, body)?))
}
async fn check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((repo, slug)): Path<(String, String)>,
    Json(body): Json<CheckRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let s = resolve(&state, &format!("{repo}/{slug}"), None)?;
    authenticate(&s, &headers)?;
    Ok(Json(s.check_authorization(credential(&headers)?, body)?))
}

pub async fn scoped_guard(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if req.headers().contains_key("authorization") {
        let parts = req
            .uri()
            .path()
            .split('/')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>();
        let allowed = parts.len() >= 5
            && parts[0] == "api"
            && parts[1] == "sessions"
            && matches!(
                (req.method().as_str(), &parts[4..]),
                ("GET", ["authorization"])
                    | ("POST", ["automation-approval"])
                    | ("POST", ["authorization", "check"])
            );
        if !allowed {
            return (
                StatusCode::FORBIDDEN,
                "scoped automation credentials cannot mutate inputs, policies or runs",
            )
                .into_response();
        }
        let s = match resolve(&state, &format!("{}/{}", parts[2], parts[3]), None) {
            Ok(s) => s,
            Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
        };
        if authenticate(&s, req.headers()).is_err() {
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }
    next.run(req).await
}
