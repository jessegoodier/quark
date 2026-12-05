//! A Project's library: artifacts the coordinator, workers or the user made,
//! kept in the Project repo so every version is a commit.
//!
//! ```text
//! library/<slug>/artifact.json   title, type, maker, the current version
//! library/<slug>/<file>          the content, one file
//! .gitattributes                 binary and large files go through Git LFS
//! ```
//!
//! Each publish rewrites `artifact.json` and the content in one commit, so
//! the commits that touch `artifact.json` are the artifact's history, and a
//! version is read back with `git show <commit>:library/<slug>/<file>`.
//! Images, video, archives, PDFs and any file over [`LFS_OVER_BYTES`] are
//! stored with Git LFS when `git-lfs` is installed, so the history keeps
//! every version without growing the repo's packs; without `git-lfs` they
//! are committed as plain blobs.

use std::path::Path;

use quark_systems::{Artifact, ArtifactMaker, ArtifactType, ArtifactVersion};
use serde::{Deserialize, Serialize};

use crate::project_repo::{self, git, git_bytes, RepoError};

/// Directory of artifacts in the Project repo.
pub const LIBRARY_DIR: &str = "library";
/// Each artifact's description file.
pub const META_FILE: &str = "artifact.json";
/// Largest file accepted, in bytes (the same as a prompt attachment).
pub const MAX_BYTES: usize = 25 * 1024 * 1024;
/// Files larger than this go through Git LFS whatever their type.
pub const LFS_OVER_BYTES: usize = 5 * 1024 * 1024;
/// Longest title kept, in characters.
pub const MAX_TITLE: usize = 200;
/// Longest summary or version note kept, in characters.
pub const MAX_NOTE: usize = 1000;

const SCHEMA: &str = "quark.artifact.v1";
/// Extensions always stored with Git LFS.
const LFS_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "mp4", "webm", "mov", "zip", "gz", "tgz", "pdf",
];
const ATTRIBUTES_BEGIN: &str = "# Quark library: binary and large artifacts are kept with Git LFS.";
const ATTRIBUTES_END: &str = "# End of Quark library rules.";
const LFS_POINTER: &[u8] = b"version https://git-lfs.github.com/spec/v1";

#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    #[error("{0}")]
    Invalid(String),
    #[error("no artifact {0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    Repo(#[from] RepoError),
}

/// `library/<slug>/artifact.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Meta {
    schema: String,
    title: String,
    #[serde(rename = "type")]
    kind: ArtifactType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
    made_by: ArtifactMaker,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task_id: Option<String>,
    #[serde(default)]
    pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archived_at: Option<String>,
    created_at: String,
    updated_at: String,
    version: MetaVersion,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MetaVersion {
    number: u32,
    file: String,
    bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    made_by: ArtifactMaker,
    created_at: String,
}

/// What to publish: a new artifact, or a new version of `slug`.
#[derive(Debug, Clone)]
pub struct Publish {
    /// The artifact to add a version to; a new artifact gets this folder
    /// name when it does not exist yet. `None` names a new one from its title.
    pub slug: Option<String>,
    /// Required for a new artifact; renames an existing one when given.
    pub title: Option<String>,
    /// Inferred from the file name when not given.
    pub kind: Option<ArtifactType>,
    pub summary: Option<String>,
    /// The content's file name; only its last part is kept.
    pub file_name: String,
    pub bytes: Vec<u8>,
    pub note: Option<String>,
    pub made_by: ArtifactMaker,
    pub task_id: Option<String>,
}

/// The folder name for a title: lower case letters, digits and dashes.
pub fn slugify(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 48 {
            break;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "artifact".into()
    } else {
        out
    }
}

/// A slug as given: refused unless it is already in [`slugify`]'s shape.
pub fn check_slug(slug: &str) -> Result<(), ArtifactError> {
    let ok = !slug.is_empty()
        && slug.len() <= 64
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !slug.starts_with('-')
        && !slug.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(ArtifactError::Invalid(format!(
            "{slug:?} is not an artifact name: use lower case letters, digits and dashes"
        )))
    }
}

/// The last path part of `name`, with characters outside letters, digits,
/// `.`, `-` and `_` made `_`, never hidden and never the description file.
pub fn clean_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut out: String = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    while out.starts_with('.') {
        out.remove(0);
    }
    if out.is_empty() || out == META_FILE {
        out = format!("content{}", if out == META_FILE { ".json" } else { "" });
    }
    out
}

/// MIME type for a file name.
pub fn content_type(file: &str) -> &'static str {
    let ext = file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("md" | "markdown") => "text/markdown; charset=utf-8",
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("mmd" | "mermaid" | "txt" | "log") => "text/plain; charset=utf-8",
        Some("csv") => "text/csv; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

fn dir_of(slug: &str) -> String {
    format!("{LIBRARY_DIR}/{slug}")
}

fn meta_path(slug: &str) -> String {
    format!("{LIBRARY_DIR}/{slug}/{META_FILE}")
}

fn clip(s: Option<&str>, max: usize) -> Option<String> {
    let t = s?.trim();
    (!t.is_empty()).then(|| t.chars().take(max).collect())
}

fn read_meta_at(bare: &Path, rev: &str, slug: &str) -> Option<Meta> {
    let raw = git_bytes(bare, &["show", &format!("{rev}:{}", meta_path(slug))], None).ok()?;
    let meta: Meta = serde_json::from_slice(&raw).ok()?;
    (meta.schema == SCHEMA).then_some(meta)
}

/// Commits that changed an artifact's description, newest first: its versions
/// and the renames, pins and archives between them.
fn meta_commits(bare: &Path, slug: &str) -> Result<Vec<String>, RepoError> {
    Ok(git(
        Some(bare),
        &["log", "--format=%H", "main", "--", &meta_path(slug)],
    )?
    .lines()
    .map(str::to_string)
    .collect())
}

fn to_artifact(project_id: &str, slug: &str, meta: Meta, commit: String) -> Artifact {
    let path = format!("{}/{}", dir_of(slug), meta.version.file);
    Artifact {
        slug: slug.to_string(),
        project_id: project_id.to_string(),
        title: meta.title,
        kind: meta.kind,
        summary: meta.summary,
        made_by: meta.made_by,
        task_id: meta.task_id,
        pinned: meta.pinned,
        archived_at: meta.archived_at,
        versions: meta.version.number,
        content_type: content_type(&meta.version.file).to_string(),
        path,
        version: ArtifactVersion {
            number: meta.version.number,
            commit,
            file: meta.version.file,
            bytes: meta.version.bytes,
            note: meta.version.note,
            made_by: meta.version.made_by,
            created_at: meta.version.created_at,
        },
        created_at: meta.created_at,
        updated_at: meta.updated_at,
    }
}

fn has_main(bare: &Path) -> bool {
    git(Some(bare), &["rev-parse", "--verify", "--quiet", "main"]).is_ok()
}

/// Every artifact in the library, newest change first.
pub fn list(bare: &Path, project_id: &str) -> Result<Vec<Artifact>, ArtifactError> {
    if !has_main(bare) {
        return Ok(Vec::new());
    }
    let tree = git(
        Some(bare),
        &[
            "ls-tree",
            "-d",
            "--name-only",
            "main",
            &format!("{LIBRARY_DIR}/"),
        ],
    )?;
    let mut out = Vec::new();
    for dir in tree.lines() {
        let Some(slug) = dir.strip_prefix(&format!("{LIBRARY_DIR}/")) else {
            continue;
        };
        if let Some(a) = get_opt(bare, project_id, slug)? {
            out.push(a);
        }
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(out)
}

fn get_opt(bare: &Path, project_id: &str, slug: &str) -> Result<Option<Artifact>, ArtifactError> {
    if check_slug(slug).is_err() || !has_main(bare) {
        return Ok(None);
    }
    let Some(meta) = read_meta_at(bare, "main", slug) else {
        return Ok(None);
    };
    let commit = version_commit(bare, slug, meta.version.number)?.unwrap_or_default();
    Ok(Some(to_artifact(project_id, slug, meta, commit)))
}

/// One artifact as `main` has it.
pub fn get(bare: &Path, project_id: &str, slug: &str) -> Result<Artifact, ArtifactError> {
    get_opt(bare, project_id, slug)?.ok_or_else(|| ArtifactError::NotFound(slug.to_string()))
}

/// The commit that made version `number`: the oldest description commit
/// that carries it.
fn version_commit(bare: &Path, slug: &str, number: u32) -> Result<Option<String>, RepoError> {
    let mut found = None;
    for c in meta_commits(bare, slug)? {
        match read_meta_at(bare, &c, slug) {
            Some(m) if m.version.number == number => found = Some(c),
            Some(m) if m.version.number < number => break,
            _ => {}
        }
    }
    Ok(found)
}

/// Every version, newest first.
pub fn versions(bare: &Path, slug: &str) -> Result<Vec<ArtifactVersion>, ArtifactError> {
    check_slug(slug)?;
    let mut out: Vec<ArtifactVersion> = Vec::new();
    // Newest first, so a version's oldest commit is the last one seen.
    for c in meta_commits(bare, slug)? {
        let Some(m) = read_meta_at(bare, &c, slug) else {
            continue;
        };
        let v = ArtifactVersion {
            number: m.version.number,
            commit: c,
            file: m.version.file,
            bytes: m.version.bytes,
            note: m.version.note,
            made_by: m.version.made_by,
            created_at: m.version.created_at,
        };
        match out.iter_mut().find(|x| x.number == v.number) {
            Some(seen) => *seen = v,
            None => out.push(v),
        }
    }
    if out.is_empty() {
        return Err(ArtifactError::NotFound(slug.to_string()));
    }
    out.sort_by_key(|v| std::cmp::Reverse(v.number));
    Ok(out)
}

/// A version's content (the current one when `number` is `None`), its file
/// name and MIME type. Git LFS pointers are read back through `git lfs
/// smudge` in the checkout.
pub fn content(
    bare: &Path,
    checkout: &Path,
    slug: &str,
    number: Option<u32>,
) -> Result<(Vec<u8>, String, &'static str), ArtifactError> {
    let v = match number {
        None => get(bare, "", slug)?.version,
        Some(n) => versions(bare, slug)?
            .into_iter()
            .find(|v| v.number == n)
            .ok_or_else(|| ArtifactError::NotFound(format!("{slug} version {n}")))?,
    };
    let rel = format!("{}/{}", dir_of(slug), v.file);
    let raw = git_bytes(bare, &["show", &format!("{}:{rel}", v.commit)], None)?;
    let bytes = if raw.starts_with(LFS_POINTER) {
        let dir = if checkout.join(".git").exists() {
            checkout
        } else {
            bare
        };
        git_bytes(dir, &["lfs", "smudge", "--", &rel], Some(&raw))?
    } else {
        raw
    };
    let ct = content_type(&v.file);
    Ok((bytes, v.file, ct))
}

/// Whether `git-lfs` is installed.
pub fn lfs_available() -> bool {
    std::process::Command::new("git")
        .args(["lfs", "version"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// `.gitattributes` with the library's LFS block, plus a rule for `large`
/// (a path relative to the repo) when given. `None` when nothing changes.
fn attributes(current: &str, large: Option<&str>) -> Option<String> {
    let mut rules: Vec<String> = LFS_EXTENSIONS
        .iter()
        .map(|e| format!("{LIBRARY_DIR}/**/*.{e} filter=lfs diff=lfs merge=lfs -text"))
        .collect();
    // Keep the per-file rules already in the block.
    let (before, block, after) =
        match (current.find(ATTRIBUTES_BEGIN), current.find(ATTRIBUTES_END)) {
            (Some(b), Some(e)) if e > b => (
                &current[..b],
                &current[b + ATTRIBUTES_BEGIN.len()..e],
                &current[e + ATTRIBUTES_END.len()..],
            ),
            _ => (current, "", ""),
        };
    for line in block.lines().map(str::trim) {
        if !line.is_empty() && !rules.iter().any(|r| r == line) {
            rules.push(line.to_string());
        }
    }
    if let Some(path) = large {
        let rule = format!(
            "{} filter=lfs diff=lfs merge=lfs -text",
            path.replace(' ', "[[:space:]]")
        );
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    let mut out = before.trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(ATTRIBUTES_BEGIN);
    out.push('\n');
    for r in &rules {
        out.push_str(r);
        out.push('\n');
    }
    out.push_str(ATTRIBUTES_END);
    out.push('\n');
    let rest = after.trim();
    if !rest.is_empty() {
        out.push('\n');
        out.push_str(rest);
        out.push('\n');
    }
    (out != current).then_some(out)
}

/// Sets the checkout up for Git LFS: its filters and its pre-push hook, so
/// pushing to the bare repo carries the LFS objects there too.
fn ensure_lfs(checkout: &Path) {
    if !lfs_available() {
        return;
    }
    let configured = git(Some(checkout), &["config", "--get", "filter.lfs.clean"]).is_ok()
        && checkout.join(".git/hooks/pre-push").exists();
    if !configured {
        if let Err(e) = git(Some(checkout), &["lfs", "install", "--local", "--force"]) {
            tracing::warn!(error = %e, "git lfs install in the Project repo checkout failed");
        }
    }
}

/// Adds an artifact or a new version of one in one commit on `main`, and
/// returns it.
pub fn publish(
    bare: &Path,
    checkout: &Path,
    project_id: &str,
    p: Publish,
    now: &str,
) -> Result<Artifact, ArtifactError> {
    if p.bytes.is_empty() {
        return Err(ArtifactError::Invalid("the file is empty".into()));
    }
    if p.bytes.len() > MAX_BYTES {
        return Err(ArtifactError::Invalid(format!(
            "the file is larger than {} MB",
            MAX_BYTES / (1024 * 1024)
        )));
    }
    project_repo::update_checkout(bare, checkout)?;
    ensure_lfs(checkout);
    let title = clip(p.title.as_deref(), MAX_TITLE);
    let existing = match p.slug.as_deref() {
        Some(s) => {
            check_slug(s)?;
            read_meta_at(bare, "main", s).map(|m| (s.to_string(), m))
        }
        None => None,
    };
    let file = clean_file_name(&p.file_name);
    let (slug, meta, old_file) = match existing {
        Some((slug, old)) => {
            let meta = Meta {
                title: title.unwrap_or(old.title.clone()),
                kind: p.kind.unwrap_or(old.kind),
                summary: clip(p.summary.as_deref(), MAX_NOTE).or(old.summary.clone()),
                updated_at: now.to_string(),
                version: MetaVersion {
                    number: old.version.number + 1,
                    file: file.clone(),
                    bytes: p.bytes.len() as u64,
                    note: clip(p.note.as_deref(), MAX_NOTE),
                    made_by: p.made_by.clone(),
                    created_at: now.to_string(),
                },
                ..old.clone()
            };
            (slug, meta, Some(old.version.file))
        }
        None => {
            let Some(title) = title else {
                return Err(ArtifactError::Invalid(
                    "a new artifact needs a title".into(),
                ));
            };
            let slug = match p.slug {
                Some(s) => s,
                None => {
                    let base = slugify(&title);
                    let mut slug = base.clone();
                    let mut n = 2;
                    while checkout.join(dir_of(&slug)).exists()
                        || read_meta_at(bare, "main", &slug).is_some()
                    {
                        slug = format!("{base}-{n}");
                        n += 1;
                    }
                    slug
                }
            };
            if checkout.join(dir_of(&slug)).join(META_FILE).exists() {
                return Err(ArtifactError::Conflict(format!(
                    "library/{slug} exists but is not a readable artifact"
                )));
            }
            let meta = Meta {
                schema: SCHEMA.into(),
                title,
                kind: p
                    .kind
                    .unwrap_or_else(|| ArtifactType::from_file_name(&file)),
                summary: clip(p.summary.as_deref(), MAX_NOTE),
                made_by: p.made_by.clone(),
                task_id: p.task_id.clone(),
                pinned: false,
                archived_at: None,
                created_at: now.to_string(),
                updated_at: now.to_string(),
                version: MetaVersion {
                    number: 1,
                    file: file.clone(),
                    bytes: p.bytes.len() as u64,
                    note: clip(p.note.as_deref(), MAX_NOTE),
                    made_by: p.made_by.clone(),
                    created_at: now.to_string(),
                },
            };
            (slug, meta, None)
        }
    };
    let rel = format!("{}/{file}", dir_of(&slug));
    let mut changes: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    let current_attrs =
        std::fs::read_to_string(checkout.join(".gitattributes")).unwrap_or_default();
    let large = (p.bytes.len() > LFS_OVER_BYTES).then_some(rel.as_str());
    if let Some(attrs) = attributes(&current_attrs, large) {
        changes.push((".gitattributes".into(), Some(attrs.into_bytes())));
    }
    if let Some(old) = old_file.filter(|f| *f != file) {
        changes.push((format!("{}/{old}", dir_of(&slug)), None));
    }
    changes.push((rel, Some(p.bytes)));
    let body = serde_json::to_vec_pretty(&meta).expect("artifact descriptions serialize");
    changes.push((meta_path(&slug), Some(body)));
    let message = match meta.version.number {
        1 => format!("Add {} to the library", meta.title),
        n => format!("Publish {} version {n}", meta.title),
    };
    let commit = project_repo::commit_changes(bare, checkout, &changes, &message)?
        .ok_or_else(|| ArtifactError::Conflict("nothing changed".into()))?;
    Ok(to_artifact(project_id, &slug, meta, commit))
}

/// Renames, pins, unpins, archives or brings back an artifact, without a
/// new version. Returns it unchanged when nothing changes.
pub fn update(
    bare: &Path,
    checkout: &Path,
    project_id: &str,
    slug: &str,
    u: &quark_systems::UpdateArtifact,
    now: &str,
) -> Result<Artifact, ArtifactError> {
    check_slug(slug)?;
    let mut meta = read_meta_at(bare, "main", slug)
        .ok_or_else(|| ArtifactError::NotFound(slug.to_string()))?;
    let before = serde_json::to_value(&meta).expect("artifact descriptions serialize");
    if let Some(t) = u.title.as_deref() {
        meta.title = clip(Some(t), MAX_TITLE)
            .ok_or_else(|| ArtifactError::Invalid("the title must not be empty".into()))?;
    }
    if let Some(s) = u.summary.as_deref() {
        meta.summary = clip(Some(s), MAX_NOTE);
    }
    if let Some(p) = u.pinned {
        meta.pinned = p;
    }
    match u.archived {
        Some(true) if meta.archived_at.is_none() => meta.archived_at = Some(now.to_string()),
        Some(false) => meta.archived_at = None,
        _ => {}
    }
    if serde_json::to_value(&meta).expect("artifact descriptions serialize") == before {
        return get(bare, project_id, slug);
    }
    meta.updated_at = now.to_string();
    let message = match (u.archived, u.pinned) {
        (Some(true), _) => format!("Archive {}", meta.title),
        (Some(false), _) => format!("Bring back {}", meta.title),
        (_, Some(true)) => format!("Pin {}", meta.title),
        (_, Some(false)) => format!("Unpin {}", meta.title),
        _ => format!("Update {}", meta.title),
    };
    let body = serde_json::to_vec_pretty(&meta).expect("artifact descriptions serialize");
    project_repo::commit_changes(bare, checkout, &[(meta_path(slug), Some(body))], &message)?;
    get(bare, project_id, slug)
}

/// Makes version `number` current again, as a new version.
pub fn restore(
    bare: &Path,
    checkout: &Path,
    project_id: &str,
    slug: &str,
    number: u32,
    made_by: ArtifactMaker,
    now: &str,
) -> Result<Artifact, ArtifactError> {
    let (bytes, file, _) = content(bare, checkout, slug, Some(number))?;
    publish(
        bare,
        checkout,
        project_id,
        Publish {
            slug: Some(slug.to_string()),
            title: None,
            kind: None,
            summary: None,
            file_name: file,
            bytes,
            note: Some(format!("Restored version {number}")),
            made_by,
            task_id: None,
        },
        now,
    )
}

/// Reads a file an agent named, refusing anything outside `root` (its
/// worktree or workspace), symlinks out of it, and files over the size cap.
pub fn read_agent_file(root: &Path, path: &str) -> Result<(String, Vec<u8>), ArtifactError> {
    let given = Path::new(path);
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        root.join(given)
    };
    let real_root = root
        .canonicalize()
        .map_err(|e| ArtifactError::Invalid(format!("{}: {e}", root.display())))?;
    let real = joined
        .canonicalize()
        .map_err(|e| ArtifactError::Invalid(format!("{path}: {e}")))?;
    if !real.starts_with(&real_root) {
        return Err(ArtifactError::Invalid(format!(
            "{path} is outside {}; publish files from your own working folder",
            root.display()
        )));
    }
    let meta =
        std::fs::metadata(&real).map_err(|e| ArtifactError::Invalid(format!("{path}: {e}")))?;
    if !meta.is_file() {
        return Err(ArtifactError::Invalid(format!("{path} is not a file")));
    }
    if meta.len() as usize > MAX_BYTES {
        return Err(ArtifactError::Invalid(format!(
            "{path} is larger than {} MB",
            MAX_BYTES / (1024 * 1024)
        )));
    }
    let bytes = std::fs::read(&real).map_err(|e| ArtifactError::Invalid(format!("{path}: {e}")))?;
    let name = real
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("content")
        .to_string();
    Ok((name, bytes))
}

/// Where a Project keeps its library: its bare Project repo and the
/// checkout inside its workspace.
pub fn repo_paths(
    project: &quark_systems::Project,
) -> Result<(std::path::PathBuf, std::path::PathBuf), ArtifactError> {
    match (
        project.project_repo_path.as_deref(),
        project.workspace_path.as_deref(),
    ) {
        (Some(bare), Some(ws)) => Ok((bare.into(), Path::new(ws).join("project"))),
        _ => Err(ArtifactError::Conflict(
            "the Project has no Project repo to keep its library in".into(),
        )),
    }
}

/// Publishes into a Project's library one commit at a time and announces
/// it on the event stream (`artifact.published`).
pub async fn publish_in(
    store: &std::sync::Arc<crate::store::Store>,
    project_id: &str,
    p: Publish,
) -> Result<Artifact, ArtifactError> {
    let project = {
        let (s, id) = (store.clone(), project_id.to_string());
        tokio::task::spawn_blocking(move || s.get_project(&id))
            .await
            .map_err(|e| ArtifactError::Conflict(e.to_string()))?
            .map_err(|_| ArtifactError::NotFound(format!("project {project_id}")))?
    };
    let (bare, checkout) = repo_paths(&project)?;
    let _one = project_repo::COMMITTING.lock().await;
    let pid = project_id.to_string();
    let a = tokio::task::spawn_blocking(move || {
        publish(&bare, &checkout, &pid, p, &crate::now_rfc3339())
    })
    .await
    .map_err(|e| ArtifactError::Conflict(e.to_string()))??;
    announce(store, &a, quark_systems::EventType::ArtifactPublished).await;
    Ok(a)
}

/// What a worker's `artifact` line carries, as the status line's JSON.
#[derive(Debug, Default, serde::Deserialize)]
struct WorkerArtifact {
    path: String,
    title: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    slug: Option<String>,
    summary: Option<String>,
    note: Option<String>,
}

/// Publishes a worker's `artifact` line from the task's working tree. A new
/// artifact without a title is named after its file.
pub async fn publish_from_worker(
    store: &std::sync::Arc<crate::store::Store>,
    project_id: &str,
    line: &crate::store::PendingArtifact,
) -> Result<Artifact, ArtifactError> {
    let json = line
        .raw
        .split_once(':')
        .map(|(_, j)| j.trim())
        .unwrap_or_default();
    let w: WorkerArtifact = serde_json::from_str(json)
        .map_err(|e| ArtifactError::Invalid(format!("artifact line: {e}")))?;
    let root = line
        .worktree
        .clone()
        .ok_or_else(|| ArtifactError::Invalid("the task has no working tree".into()))?;
    let kind = match w.kind.as_deref() {
        Some(k) => Some(ArtifactType::parse(k).ok_or_else(|| {
            ArtifactError::Invalid(format!(
                "`type` is doc, page, diagram, image, data or file, not {k:?}"
            ))
        })?),
        None => None,
    };
    let path = w.path.clone();
    let (file_name, bytes) =
        tokio::task::spawn_blocking(move || read_agent_file(Path::new(&root), &path))
            .await
            .map_err(|e| ArtifactError::Conflict(e.to_string()))??;
    let title = w.title.or_else(|| {
        w.slug.is_none().then(|| {
            Path::new(&file_name)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| file_name.clone())
        })
    });
    publish_in(
        store,
        project_id,
        Publish {
            slug: w.slug,
            title,
            kind,
            summary: w.summary,
            file_name,
            bytes,
            note: w.note,
            made_by: ArtifactMaker::Worker {
                task_id: line.task_id.clone(),
                task_title: Some(line.task_title.clone()),
            },
            task_id: Some(line.task_id.clone()),
        },
    )
    .await
}

/// Puts an artifact on the event stream; a failure is logged, never fatal,
/// since the artifact is already committed.
pub async fn announce(
    store: &std::sync::Arc<crate::store::Store>,
    a: &Artifact,
    kind: quark_systems::EventType,
) {
    let (s, pid) = (store.clone(), a.project_id.clone());
    let payload = serde_json::to_value(a).expect("artifacts serialize");
    let done = tokio::task::spawn_blocking(move || s.emit(Some(&pid), kind, payload)).await;
    if !matches!(done, Ok(Ok(()))) {
        tracing::warn!(project = %a.project_id, artifact = %a.slug, "recording an artifact event failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let bare = dir.path().join("p.git");
        let checkout = dir.path().join("ws/project");
        let run = |args: &[&str], cwd: &Path| {
            let ok = std::process::Command::new("git")
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap();
            assert!(
                ok.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&ok.stderr)
            );
        };
        run(
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                bare.to_str().unwrap(),
            ],
            dir.path(),
        );
        let seed = dir.path().join("seed");
        std::fs::create_dir_all(seed.join("library")).unwrap();
        std::fs::write(seed.join("library/.gitkeep"), "").unwrap();
        run(&["init", "--quiet", "--initial-branch=main"], &seed);
        run(&["add", "--all"], &seed);
        run(
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "-m",
                "init",
            ],
            &seed,
        );
        run(
            &["push", "--quiet", bare.to_str().unwrap(), "HEAD:main"],
            &seed,
        );
        (dir, bare, checkout)
    }

    fn doc(slug: Option<&str>, title: Option<&str>, body: &str) -> Publish {
        Publish {
            slug: slug.map(str::to_string),
            title: title.map(str::to_string),
            kind: None,
            summary: None,
            file_name: "plan.md".into(),
            bytes: body.as_bytes().to_vec(),
            note: None,
            made_by: ArtifactMaker::Coordinator,
            task_id: None,
        }
    }

    #[test]
    fn slugs_come_from_titles() {
        assert_eq!(
            slugify("Migration plan: event log!"),
            "migration-plan-event-log"
        );
        assert_eq!(slugify("  ***  "), "artifact");
        assert!(check_slug("a-b-1").is_ok());
        assert!(check_slug("../x").is_err());
        assert!(check_slug("A").is_err());
        assert_eq!(clean_file_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_file_name(".env"), "env");
        assert_eq!(clean_file_name("artifact.json"), "content.json");
        assert_eq!(clean_file_name("my plan (v2).md"), "my_plan__v2_.md");
    }

    #[test]
    fn publishing_again_makes_a_version_and_every_version_reads_back() {
        let (_d, bare, checkout) = repo();
        let a = publish(
            &bare,
            &checkout,
            "p",
            doc(None, Some("Migration plan"), "one\n"),
            "2026-12-05T10:00:00Z",
        )
        .unwrap();
        assert_eq!(a.slug, "migration-plan");
        assert_eq!(a.kind, ArtifactType::Doc);
        assert_eq!(a.version.number, 1);
        assert_eq!(a.path, "library/migration-plan/plan.md");
        let b = publish(
            &bare,
            &checkout,
            "p",
            doc(Some("migration-plan"), None, "two\n"),
            "2026-12-05T11:00:00Z",
        )
        .unwrap();
        assert_eq!(
            (b.version.number, b.versions, b.title.as_str()),
            (2, 2, "Migration plan")
        );
        assert_eq!(b.created_at, "2026-12-05T10:00:00Z");

        let vs = versions(&bare, "migration-plan").unwrap();
        assert_eq!(vs.iter().map(|v| v.number).collect::<Vec<_>>(), vec![2, 1]);
        assert_eq!(
            content(&bare, &checkout, "migration-plan", Some(1))
                .unwrap()
                .0,
            b"one\n"
        );
        assert_eq!(
            content(&bare, &checkout, "migration-plan", None).unwrap().0,
            b"two\n"
        );

        // A second artifact with the same title gets its own folder.
        let c = publish(
            &bare,
            &checkout,
            "p",
            doc(None, Some("Migration plan"), "other\n"),
            "2026-12-05T12:00:00Z",
        )
        .unwrap();
        assert_eq!(c.slug, "migration-plan-2");
        let all = list(&bare, "p").unwrap();
        assert_eq!(
            all.iter().map(|a| a.slug.as_str()).collect::<Vec<_>>(),
            vec!["migration-plan-2", "migration-plan"]
        );
    }

    #[test]
    fn pins_and_archives_do_not_make_versions_and_restore_does() {
        let (_d, bare, checkout) = repo();
        publish(&bare, &checkout, "p", doc(None, Some("Notes"), "a\n"), "t1").unwrap();
        publish(&bare, &checkout, "p", doc(Some("notes"), None, "b\n"), "t2").unwrap();
        let u = update(
            &bare,
            &checkout,
            "p",
            "notes",
            &quark_systems::UpdateArtifact {
                pinned: Some(true),
                archived: Some(true),
                ..Default::default()
            },
            "t3",
        )
        .unwrap();
        assert!(u.pinned);
        assert_eq!(u.archived_at.as_deref(), Some("t3"));
        assert_eq!(u.version.number, 2);
        assert_eq!(versions(&bare, "notes").unwrap().len(), 2);

        let r = restore(
            &bare,
            &checkout,
            "p",
            "notes",
            1,
            ArtifactMaker::User { name: None },
            "t4",
        )
        .unwrap();
        assert_eq!(r.version.number, 3);
        assert_eq!(r.version.note.as_deref(), Some("Restored version 1"));
        assert_eq!(content(&bare, &checkout, "notes", None).unwrap().0, b"a\n");
    }

    #[test]
    fn binary_files_go_through_lfs_when_it_is_installed() {
        if !lfs_available() {
            return;
        }
        let (_d, bare, checkout) = repo();
        let png = [&[0x89u8, b'P', b'N', b'G'][..], &[7u8; 2000][..]].concat();
        let a = publish(
            &bare,
            &checkout,
            "p",
            Publish {
                file_name: "shot.png".into(),
                bytes: png.clone(),
                ..doc(None, Some("Shot"), "")
            },
            "t1",
        )
        .unwrap();
        assert_eq!(a.kind, ArtifactType::Image);
        let stored = git_bytes(&bare, &["show", "main:library/shot/shot.png"], None).unwrap();
        assert!(stored.starts_with(LFS_POINTER), "stored as an LFS pointer");
        assert_eq!(content(&bare, &checkout, "shot", None).unwrap().0, png);
        let attrs = git(Some(&bare), &["show", "main:.gitattributes"]).unwrap();
        assert!(attrs.contains("library/**/*.png filter=lfs"));
    }

    #[test]
    fn attributes_keep_other_rules_and_add_large_files_once() {
        let first = attributes("*.txt text\n", Some("library/a/big.bin")).unwrap();
        assert!(first.starts_with("*.txt text\n\n"));
        assert!(first.contains("library/a/big.bin filter=lfs"));
        assert_eq!(attributes(&first, Some("library/a/big.bin")), None);
        assert_eq!(attributes(&first, None), None);
    }

    #[test]
    fn agents_cannot_publish_files_outside_their_folder() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("wt");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("plan.md"), "x").unwrap();
        std::fs::write(d.path().join("secret"), "s").unwrap();
        assert_eq!(read_agent_file(&root, "plan.md").unwrap().0, "plan.md");
        assert!(read_agent_file(&root, "../secret").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.path().join("secret"), root.join("link")).unwrap();
            assert!(read_agent_file(&root, "link").is_err());
        }
    }
}
