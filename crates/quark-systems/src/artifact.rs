//! Artifacts: documents, pages, diagrams, images, data and files that the
//! coordinator, a worker or the user added to a Project's library.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What an artifact is, which picks how it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactType {
    /// Markdown.
    Doc,
    /// One self-contained HTML page, shown in a sandboxed frame.
    Page,
    /// Mermaid or SVG.
    Diagram,
    /// PNG, JPEG, GIF or WebP.
    Image,
    /// CSV or a JSON array, shown as a table.
    Data,
    /// Anything else, offered for download.
    File,
}

impl ArtifactType {
    pub fn as_str(self) -> &'static str {
        match self {
            ArtifactType::Doc => "doc",
            ArtifactType::Page => "page",
            ArtifactType::Diagram => "diagram",
            ArtifactType::Image => "image",
            ArtifactType::Data => "data",
            ArtifactType::File => "file",
        }
    }

    pub fn parse(s: &str) -> Option<ArtifactType> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "doc" | "document" | "markdown" => ArtifactType::Doc,
            "page" | "html" => ArtifactType::Page,
            "diagram" | "mermaid" | "svg" => ArtifactType::Diagram,
            "image" => ArtifactType::Image,
            "data" | "csv" | "table" => ArtifactType::Data,
            "file" => ArtifactType::File,
            _ => return None,
        })
    }

    /// The kind a file name suggests: its extension, `file` when unknown.
    pub fn from_file_name(name: &str) -> ArtifactType {
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        match ext.as_deref() {
            Some("md" | "markdown") => ArtifactType::Doc,
            Some("html" | "htm") => ArtifactType::Page,
            Some("mmd" | "mermaid" | "svg") => ArtifactType::Diagram,
            Some("png" | "jpg" | "jpeg" | "gif" | "webp") => ArtifactType::Image,
            Some("csv" | "json") => ArtifactType::Data,
            _ => ArtifactType::File,
        }
    }
}

/// Who made an artifact or one of its versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum ArtifactMaker {
    /// The Project's coordinator.
    Coordinator,
    /// A worker, by its task id and title.
    Worker {
        task_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task_title: Option<String>,
    },
    /// The person, through the app or the API.
    User {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
}

/// One version of an artifact: a commit in the Project repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ArtifactVersion {
    /// 1 for the first version.
    pub number: u32,
    /// Commit id on the Project repo's `main`.
    pub commit: String,
    /// The file's name in the artifact's folder.
    pub file: String,
    pub bytes: u64,
    /// What changed, as its maker put it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub made_by: ArtifactMaker,
    pub created_at: String,
}

/// An artifact in a Project's library: `library/<slug>/` in the Project repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Artifact {
    /// The folder name under `library/`; stable across versions.
    pub slug: String,
    pub project_id: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: ArtifactType,
    /// One line on what it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Who made the first version.
    pub made_by: ArtifactMaker,
    /// The task it came from, when a worker made it or the maker named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<String>,
    /// The current version.
    pub version: ArtifactVersion,
    /// How many versions there are.
    pub versions: u32,
    /// Path of the current file relative to the Project repo, e.g.
    /// `library/migration-plan/plan.md`.
    pub path: String,
    /// MIME type of the current file.
    pub content_type: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Body of `PATCH /v1/projects/{id}/artifacts/{slug}`: only the fields given change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct UpdateArtifact {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub pinned: Option<bool>,
    /// `true` archives it, `false` brings it back.
    #[serde(default)]
    pub archived: Option<bool>,
}

/// Body of `POST /v1/projects/{id}/artifacts/{slug}:restore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct RestoreArtifact {
    /// The version to copy as the new current version.
    pub version: u32,
}
