import { daemonUrl, enc, req } from "./client";

// The Project's library (artifacts design, slice A2): documents, pages, diagrams and files that the
// coordinator, workers or you published. Each is a folder in the Project repo's `library/`; each
// version is a commit.
export type ArtifactType = "doc" | "page" | "diagram" | "image" | "data" | "file";
export const ARTIFACT_TYPES: ArtifactType[] = ["doc", "page", "diagram", "image", "data", "file"];

export type ArtifactMaker =
  | { by: "coordinator" }
  | { by: "worker"; task_id: string; task_title?: string | null }
  | { by: "user"; name?: string | null };

export interface ArtifactVersion {
  number: number; commit: string; file: string; bytes: number; note?: string | null;
  made_by: ArtifactMaker; created_at: string;
}

export interface Artifact {
  slug: string; project_id: string; title: string; type: ArtifactType; summary?: string | null;
  made_by: ArtifactMaker; task_id?: string | null; pinned: boolean; archived_at?: string | null;
  version: ArtifactVersion; versions: number;
  /** Path of the current file in the Project repo, e.g. `library/migration-plan/plan.md`. */
  path: string; content_type: string; created_at: string; updated_at: string;
}

export interface UpdateArtifact { title?: string; summary?: string; pinned?: boolean; archived?: boolean }

const base = (pid: string) => `/v1/projects/${enc(pid)}/artifacts`;

/** The URL a version's content is served at; HTML and SVG come with a sandbox CSP. */
export function artifactContentUrl(pid: string, slug: string, version?: number): string {
  return `${daemonUrl()}${base(pid)}/${enc(slug)}/content${version ? `?version=${version}` : ""}`;
}

export const artifactsApi = {
  artifacts: (pid: string, archived = false) => req<Artifact[]>("GET", `${base(pid)}${archived ? "?archived=true" : ""}`),
  artifact: (pid: string, slug: string) => req<Artifact>("GET", `${base(pid)}/${enc(slug)}`),
  artifactVersions: (pid: string, slug: string) => req<ArtifactVersion[]>("GET", `${base(pid)}/${enc(slug)}/versions`),
  /** A version's content as text (documents, pages, diagrams, data). */
  artifactText: async (pid: string, slug: string, version?: number): Promise<string> => {
    const r = await fetch(artifactContentUrl(pid, slug, version));
    if (!r.ok) throw new Error(`could not read the artifact (${r.status})`);
    return r.text();
  },
  updateArtifact: (pid: string, slug: string, u: UpdateArtifact) => req<Artifact>("PATCH", `${base(pid)}/${enc(slug)}`, u),
  restoreArtifact: (pid: string, slug: string, version: number) =>
    req<Artifact>("POST", `${base(pid)}/${enc(slug)}:restore`, { version }),
  /** Adds a file as a new artifact. */
  addArtifact: (pid: string, file: File, title: string, by?: string) => {
    const q = new URLSearchParams({ title, name: file.name, ...(by ? { by } : {}) });
    return req<Artifact>("POST", `${base(pid)}?${q}`, file);
  },
};

/** Who made it, in words. */
export function makerLabel(m: ArtifactMaker): string {
  switch (m.by) {
    case "coordinator": return "Coordinator";
    case "worker": return m.task_title ? `Worker · ${m.task_title}` : "Worker";
    case "user": return m.name || "You";
  }
}

/** The types the app renders as text. */
export const isTextual = (a: Pick<Artifact, "type" | "content_type">) =>
  a.type === "doc" || a.type === "data" || a.content_type.startsWith("text/") || a.content_type === "application/json";
