//! A Project's library (`/v1/projects/{id}/artifacts`): artifacts the
//! coordinator, workers or the user made, each version a commit in the
//! Project repo (`crate::artifacts`).

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::Json;
use quark_systems::{
    Artifact, ArtifactMaker, ArtifactType, ArtifactVersion, ErrorBody, EventType, RestoreArtifact,
    UpdateArtifact,
};
use serde::Deserialize;
use utoipa::IntoParams;

use super::{db, ApiError, AppState};
use crate::artifacts::{self, ArtifactError, Publish};
use crate::project_repo::COMMITTING;

/// Pages are shown with no network and no access to the app: the header
/// holds even when the content route is opened on its own.
pub const PAGE_CSP: &str = "sandbox allow-scripts; default-src 'none'; \
script-src 'unsafe-inline' https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
style-src 'unsafe-inline' https://fonts.googleapis.com; font-src data: https://fonts.gstatic.com; \
img-src data: blob:; media-src data: blob:";

impl From<ArtifactError> for ApiError {
    fn from(e: ArtifactError) -> Self {
        match e {
            ArtifactError::Invalid(m) => ApiError::invalid(m),
            ArtifactError::NotFound(_) => ApiError::not_found(),
            ArtifactError::Conflict(m) => ApiError::new(StatusCode::CONFLICT, "conflict", m),
            ArtifactError::Repo(e) => ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "project_repo_failed",
                e.to_string(),
            ),
        }
    }
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Only artifacts of this type.
    #[serde(rename = "type")]
    #[param(rename = "type")]
    pub kind: Option<ArtifactType>,
    /// Include archived artifacts.
    #[serde(default)]
    pub archived: bool,
    /// Only artifacts whose title or summary contains this, any case.
    pub q: Option<String>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AddQuery {
    /// Required for a new artifact.
    pub title: Option<String>,
    /// The file's name, e.g. `plan.md`; picks the type when `type` is absent.
    pub name: Option<String>,
    #[serde(rename = "type")]
    #[param(rename = "type")]
    pub kind: Option<ArtifactType>,
    pub summary: Option<String>,
    /// What changed, for a new version.
    pub note: Option<String>,
    /// Who added it, shown as its maker.
    pub by: Option<String>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ContentQuery {
    /// The version to read; the current one when absent.
    pub version: Option<u32>,
}

async fn project_repo(
    state: &AppState,
    id: &str,
) -> Result<(std::path::PathBuf, std::path::PathBuf), ApiError> {
    let id = id.to_string();
    let project = db(state, move |s| s.get_project(&id)).await?;
    Ok(artifacts::repo_paths(&project)?)
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ArtifactError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .map_err(ApiError::from)
}

/// A Project's artifacts, newest change first; archived ones only when asked.
#[utoipa::path(
    get,
    path = "/v1/projects/{id}/artifacts",
    tag = "artifacts",
    params(("id" = String, Path, description = "Project id"), ListQuery),
    responses((status = 200, body = Vec<Artifact>), (status = 404, body = ErrorBody))
)]
pub async fn list(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Vec<Artifact>>, ApiError> {
    let pid = id.clone();
    let project = db(&state, move |s| s.get_project(&pid)).await?;
    let Some(bare) = project.project_repo_path else {
        return Ok(Json(Vec::new()));
    };
    let all = blocking(move || artifacts::list(std::path::Path::new(&bare), &id)).await?;
    let needle =
        q.q.as_deref()
            .map(str::to_lowercase)
            .filter(|n| !n.is_empty());
    Ok(Json(
        all.into_iter()
            .filter(|a| q.archived || a.archived_at.is_none())
            .filter(|a| q.kind.is_none_or(|k| a.kind == k))
            .filter(|a| {
                needle.as_deref().is_none_or(|n| {
                    a.title.to_lowercase().contains(n)
                        || a.summary
                            .as_deref()
                            .is_some_and(|s| s.to_lowercase().contains(n))
                })
            })
            .collect(),
    ))
}

async fn add_version(
    state: &AppState,
    id: String,
    slug: Option<String>,
    q: AddQuery,
    body: Bytes,
) -> Result<Artifact, ApiError> {
    let name = q.name.clone().unwrap_or_else(|| "content".into());
    let made_by = ArtifactMaker::User {
        name: q
            .by
            .clone()
            .map(|b| b.trim().to_string())
            .filter(|b| !b.is_empty()),
    };
    let p = Publish {
        slug,
        title: q.title,
        kind: q.kind,
        summary: q.summary,
        file_name: name,
        bytes: body.to_vec(),
        note: q.note,
        made_by,
        task_id: None,
    };
    Ok(artifacts::publish_in(&state.store, &id, p).await?)
}

/// Adds a file to the library as a new artifact.
#[utoipa::path(
    post,
    path = "/v1/projects/{id}/artifacts",
    tag = "artifacts",
    params(("id" = String, Path, description = "Project id"), AddQuery),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = 201, body = Artifact),
        (status = 400, body = ErrorBody, description = "Empty, too large, or no title"),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "The Project has no Project repo")
    )
)]
pub async fn add(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<AddQuery>,
    body: Bytes,
) -> Result<(StatusCode, Json<Artifact>), ApiError> {
    if q.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return Err(ApiError::invalid("a new artifact needs a title"));
    }
    Ok((
        StatusCode::CREATED,
        Json(add_version(&state, id, None, q, body).await?),
    ))
}

/// One artifact as it is now.
#[utoipa::path(
    get,
    path = "/v1/projects/{id}/artifacts/{slug}",
    tag = "artifacts",
    params(("id" = String, Path, description = "Project id"), ("slug" = String, Path, description = "The artifact's folder name")),
    responses((status = 200, body = Artifact), (status = 404, body = ErrorBody))
)]
pub async fn get(
    State(state): State<AppState>,
    Path((id, slug)): Path<(String, String)>,
) -> Result<Json<Artifact>, ApiError> {
    let (bare, _) = project_repo(&state, &id).await?;
    Ok(Json(
        blocking(move || artifacts::get(&bare, &id, &slug)).await?,
    ))
}

/// Renames, pins, unpins, archives or brings back an artifact.
#[utoipa::path(
    patch,
    path = "/v1/projects/{id}/artifacts/{slug}",
    tag = "artifacts",
    params(("id" = String, Path, description = "Project id"), ("slug" = String, Path, description = "The artifact's folder name")),
    request_body = UpdateArtifact,
    responses((status = 200, body = Artifact), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody))
)]
pub async fn update(
    State(state): State<AppState>,
    Path((id, slug)): Path<(String, String)>,
    Json(u): Json<UpdateArtifact>,
) -> Result<Json<Artifact>, ApiError> {
    let (bare, checkout) = project_repo(&state, &id).await?;
    let _one = COMMITTING.lock().await;
    let before = {
        let (b, i, s) = (bare.clone(), id.clone(), slug.clone());
        blocking(move || artifacts::get(&b, &i, &s)).await?
    };
    let a = blocking(move || {
        artifacts::update(&bare, &checkout, &id, &slug, &u, &crate::now_rfc3339())
    })
    .await?;
    if a != before {
        artifacts::announce(&state.store, &a, EventType::ArtifactUpdated).await;
    }
    Ok(Json(a))
}

/// Dispatches `POST /v1/projects/{id}/artifacts/{slug}:restore`.
pub async fn action(
    State(state): State<AppState>,
    Path((id, target)): Path<(String, String)>,
    Json(r): Json<RestoreArtifact>,
) -> Result<Json<Artifact>, ApiError> {
    match target.rsplit_once(':') {
        Some((slug, "restore")) => restore(state, id, slug.to_string(), r).await,
        _ => Err(ApiError::not_found()),
    }
}

/// Makes an old version current again, as a new version.
#[utoipa::path(
    post,
    path = "/v1/projects/{id}/artifacts/{slug}:restore",
    tag = "artifacts",
    params(("id" = String, Path, description = "Project id"), ("slug" = String, Path, description = "The artifact's folder name")),
    request_body = RestoreArtifact,
    responses((status = 200, body = Artifact), (status = 404, body = ErrorBody))
)]
async fn restore(
    state: AppState,
    id: String,
    slug: String,
    r: RestoreArtifact,
) -> Result<Json<Artifact>, ApiError> {
    let (bare, checkout) = project_repo(&state, &id).await?;
    let _one = COMMITTING.lock().await;
    let pid = id.clone();
    let a = blocking(move || {
        artifacts::restore(
            &bare,
            &checkout,
            &pid,
            &slug,
            r.version,
            ArtifactMaker::User { name: None },
            &crate::now_rfc3339(),
        )
    })
    .await?;
    artifacts::announce(&state.store, &a, EventType::ArtifactPublished).await;
    Ok(Json(a))
}

/// Every version of an artifact, newest first.
#[utoipa::path(
    get,
    path = "/v1/projects/{id}/artifacts/{slug}/versions",
    tag = "artifacts",
    params(("id" = String, Path, description = "Project id"), ("slug" = String, Path, description = "The artifact's folder name")),
    responses((status = 200, body = Vec<ArtifactVersion>), (status = 404, body = ErrorBody))
)]
pub async fn versions(
    State(state): State<AppState>,
    Path((id, slug)): Path<(String, String)>,
) -> Result<Json<Vec<ArtifactVersion>>, ApiError> {
    let (bare, _) = project_repo(&state, &id).await?;
    Ok(Json(
        blocking(move || artifacts::versions(&bare, &slug)).await?,
    ))
}

/// Adds a new version of an artifact by you.
#[utoipa::path(
    post,
    path = "/v1/projects/{id}/artifacts/{slug}/versions",
    tag = "artifacts",
    params(("id" = String, Path, description = "Project id"), ("slug" = String, Path, description = "The artifact's folder name"), AddQuery),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 201, body = Artifact), (status = 400, body = ErrorBody), (status = 404, body = ErrorBody))
)]
pub async fn add_version_route(
    State(state): State<AppState>,
    Path((id, slug)): Path<(String, String)>,
    Query(q): Query<AddQuery>,
    body: Bytes,
) -> Result<(StatusCode, Json<Artifact>), ApiError> {
    {
        let (bare, _) = project_repo(&state, &id).await?;
        let (i, s) = (id.clone(), slug.clone());
        blocking(move || artifacts::get(&bare, &i, &s)).await?;
    }
    Ok((
        StatusCode::CREATED,
        Json(add_version(&state, id, Some(slug), q, body).await?),
    ))
}

/// A version's content, as its own MIME type. Pages carry a sandboxing
/// Content-Security-Policy.
#[utoipa::path(
    get,
    path = "/v1/projects/{id}/artifacts/{slug}/content",
    tag = "artifacts",
    params(("id" = String, Path, description = "Project id"), ("slug" = String, Path, description = "The artifact's folder name"), ContentQuery),
    responses((status = 200, description = "The file", content_type = "application/octet-stream"), (status = 404, body = ErrorBody))
)]
pub async fn content(
    State(state): State<AppState>,
    Path((id, slug)): Path<(String, String)>,
    Query(q): Query<ContentQuery>,
) -> Result<Response, ApiError> {
    let (bare, checkout) = project_repo(&state, &id).await?;
    let (bytes, file, ct) =
        blocking(move || artifacts::content(&bare, &checkout, &slug, q.version)).await?;
    let mut r = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ct)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_DISPOSITION,
            format!("inline; filename=\"{}\"", file.replace('"', "")),
        );
    if ct.starts_with("text/html") || ct.starts_with("image/svg") {
        r = r.header(header::CONTENT_SECURITY_POLICY, PAGE_CSP);
    }
    r.body(Body::from(bytes))
        .map_err(|e| ApiError::internal(e.to_string()))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, add, get, update, restore, versions, add_version_route, content),
    components(schemas(
        Artifact,
        ArtifactVersion,
        ArtifactMaker,
        ArtifactType,
        UpdateArtifact,
        RestoreArtifact
    ))
)]
pub(super) struct Api;

pub(super) fn router() -> axum::Router<AppState> {
    use axum::routing::get as g;
    let limit = DefaultBodyLimit::max(artifacts::MAX_BYTES + 1024);
    axum::Router::new()
        .route(
            "/v1/projects/{id}/artifacts",
            g(list).post(add).layer(limit),
        )
        // POST serves the custom method `.../{slug}:restore`.
        .route(
            "/v1/projects/{id}/artifacts/{slug}",
            g(get).patch(update).post(action),
        )
        .route(
            "/v1/projects/{id}/artifacts/{slug}/versions",
            g(versions).post(add_version_route).layer(limit),
        )
        .route("/v1/projects/{id}/artifacts/{slug}/content", g(content))
}
