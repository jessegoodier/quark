// One artifact in the Project's library: its type, title, one-line summary, who made it, its
// version and when it last changed. The Library grid shows these; a click opens the artifact
// beside the coordinator.
import React from "react";
import type { ArtifactType } from "../api/artifacts";
import { cx } from "./cx";
import "../components/artifacts/artifacts.css";

// 16px outline glyphs, one per artifact type.
const GLYPH: Record<ArtifactType, string> = {
  doc: "M4 2h5.5L12 4.5V14H4zM9.5 2v2.5H12M6 8h4M6 10.5h4",
  page: "M2.5 3.5h11v9h-11zM2.5 6h11M4.3 4.8h.01M5.8 4.8h.01",
  diagram: "M2.5 2.5h4v3h-4zM9.5 10.5h4v3h-4zM4.5 5.5v3.5h7v1.5",
  image: "M2.5 3h11v10h-11zM2.5 11l3.5-3.5 3 3 2-2 2.5 2.5M10.5 5.8h.01",
  data: "M2.5 3h11v10h-11zM2.5 6.3h11M2.5 9.7h11M6.2 3v10",
  file: "M4 2h5.5L12 4.5V14H4zM9.5 2v2.5H12",
};

export const ARTIFACT_TYPE_LABEL: Record<ArtifactType, string> = {
  doc: "Document", page: "Page", diagram: "Diagram", image: "Image", data: "Data", file: "File",
};

/** The type's glyph in a tinted square. */
export function ArtifactMark({ type, size = 28 }: { type: ArtifactType; size?: number }) {
  return (
    <span className={cx("artifact-mark", `artifact-mark-${type}`)} style={{ width: size, height: size }} aria-hidden="true">
      <svg viewBox="0 0 16 16" width={Math.round(size * 0.57)} height={Math.round(size * 0.57)}>
        <path d={GLYPH[type]} fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </span>
  );
}

export function ArtifactCard({ type, title, summary, maker, version, updated, pinned, archived, href, onOpen, testid = "artifact-card" }: {
  type: ArtifactType;
  title: React.ReactNode;
  summary?: React.ReactNode;
  /** Who made it, in words: Coordinator, a worker's task, or a person. */
  maker: string;
  /** The current version number. */
  version: number;
  /** When it last changed, in words ("4m ago"). */
  updated: string;
  pinned?: boolean;
  archived?: boolean;
  href: string;
  /** Called instead of following `href` on a plain click. */
  onOpen?: () => void;
  testid?: string;
}) {
  return (
    <a href={href} className={cx("artifact-card", archived && "archived")} data-testid={testid} data-type={type}
      onClick={onOpen ? (e) => { if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return; e.preventDefault(); onOpen(); } : undefined}>
      <span className="artifact-card-head">
        <ArtifactMark type={type} />
        <span className="artifact-card-type">{ARTIFACT_TYPE_LABEL[type]}</span>
        <span className="artifact-card-version">v{version}</span>
        {pinned && <span className="artifact-card-pin" title="Pinned" aria-label="Pinned">
          <svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true"><path d="M6 2h4l-.5 4 2.5 2.5H4L6.5 6zM8 8.5V14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinejoin="round" /></svg>
        </span>}
      </span>
      <span className="artifact-card-title">{title}</span>
      {summary && <span className="artifact-card-summary">{summary}</span>}
      <span className="artifact-card-foot">
        <span className="ellipsis">{maker}</span>
        <span>{archived ? "Archived" : updated}</span>
      </span>
    </a>
  );
}
