// One artifact from the Project's library: its header (type, title, version, who made it), its
// content shown by type, and its versions. It opens beside the coordinator as a project panel tab,
// or at full width from the Library.
import React, { useEffect, useMemo, useState } from "react";
import { api, artifactContentUrl, isTextual, makerLabel, type Artifact, type ArtifactVersion } from "../../api";
import { href } from "../../nav";
import { loadArtifacts, putArtifact, useStore } from "../../store";
import { ago, errText } from "../../util";
import { ARTIFACT_TYPE_LABEL, ArtifactMark, BeadMarkdown, Button, ButtonLink, Select } from "../../ui";

/** The library entry for `slug`, loading the Project's library once when the store does not have it. */
export function useArtifact(pid: string, slug: string): { artifact: Artifact | undefined; missing: boolean } {
  const loaded = useStore((s) => s.artifacts[pid]);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (loaded) return;
    loadArtifacts(pid).then((r) => setFailed(r === "unavailable"), () => setFailed(true));
  }, [pid, loaded]);
  const artifact = loaded?.[slug];
  return { artifact, missing: failed || (!!loaded && !artifact) };
}

export function ArtifactView({ pid, slug, full = false }: { pid: string; slug: string; full?: boolean }) {
  const { artifact: a, missing } = useArtifact(pid, slug);
  const [version, setVersion] = useState<number | null>(null);
  const [versions, setVersions] = useState<ArtifactVersion[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const current = a?.version.number;
  // A new version shows itself; an older one stays picked until you pick again.
  useEffect(() => { setVersion(null); }, [current]);
  useEffect(() => {
    if (!a) return;
    let live = true;
    api.artifactVersions(pid, slug).then((v) => { if (live) setVersions(v); }, () => { if (live) setVersions(null); });
    return () => { live = false; };
  }, [pid, slug, a?.versions]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!a) return <div className="empty" data-testid="artifact-missing">{missing ? "This artifact is not in the library." : "Loading…"}</div>;
  const shown = versions?.find((v) => v.number === (version ?? current)) ?? a.version;
  const old = shown.number !== a.version.number;

  const act = (f: () => Promise<Artifact>) => { setError(null); f().then(putArtifact, (e) => setError(errText(e))); };

  return (
    <div className={"artifact-view" + (full ? " full" : "")} data-testid="artifact-view">
      <header className="artifact-view-head">
        <ArtifactMark type={a.type} size={24} />
        <div className="artifact-view-title">
          <h2 className="ellipsis" title={a.title}>{a.title}</h2>
          <div className="artifact-view-meta">
            <span>{ARTIFACT_TYPE_LABEL[a.type]}</span>
            <span>{makerLabel(shown.made_by)}</span>
            <span>{ago(shown.created_at)}</span>
            {a.archived_at && <span>Archived</span>}
          </div>
        </div>
        <div className="artifact-view-actions">
          {versions && versions.length > 1 ? (
            <Select aria-label="Version" value={String(shown.number)} onValueChange={(v) => setVersion(Number(v))}>
              {versions.map((v) => <option key={v.number} value={String(v.number)}>{`v${v.number}${v.number === a.version.number ? " (current)" : ""}`}</option>)}
            </Select>
          ) : <span className="artifact-view-version" data-testid="artifact-version">v{a.version.number}</span>}
          <Button kind="quiet" onClick={() => act(() => api.updateArtifact(pid, slug, { pinned: !a.pinned }))} data-testid="artifact-pin">
            {a.pinned ? "Unpin" : "Pin"}
          </Button>
          {full ? <ButtonLink kind="quiet" href={href({ name: "artifact", project: pid, slug })}>Beside the coordinator</ButtonLink>
            : <ButtonLink kind="quiet" href={href({ name: "library", project: pid, slug })} data-testid="artifact-expand">Expand</ButtonLink>}
          <ButtonLink kind="quiet" href={artifactContentUrl(pid, slug, shown.number)} target="_blank" rel="noreferrer" download={shown.file}>Download</ButtonLink>
        </div>
      </header>
      {old && (
        <div className="artifact-view-old" data-testid="artifact-old-version">
          <span>You are looking at version {shown.number} of {a.version.number}{shown.note ? `: ${shown.note}` : "."}</span>
          <Button onClick={() => act(() => api.restoreArtifact(pid, slug, shown.number))} data-testid="artifact-restore">Restore this version</Button>
        </div>
      )}
      {error && <div className="artifact-view-error" role="alert">{error}</div>}
      {a.summary && !old && <p className="artifact-view-summary">{a.summary}</p>}
      <div className="artifact-view-body">
        <ArtifactBody artifact={a} version={shown} />
      </div>
      <footer className="artifact-view-foot">
        <span className="mono ellipsis" title={a.path}>{a.path}</span>
        {a.task_id && <a href={href({ name: "task", id: a.task_id })}>From its worker</a>}
        <span className="spacer" />
        <Button kind="quiet" onClick={() => act(() => api.updateArtifact(pid, slug, { archived: !a.archived_at }))} data-testid="artifact-archive">
          {a.archived_at ? "Bring back" : "Archive"}
        </Button>
      </footer>
    </div>
  );
}

/** The content of one version, as its type reads best. */
function ArtifactBody({ artifact: a, version }: { artifact: Artifact; version: ArtifactVersion }) {
  const pid = a.project_id;
  const url = artifactContentUrl(pid, a.slug, version.number);
  const isSvg = version.file.toLowerCase().endsWith(".svg");
  const isPng = /\.(png|jpe?g|gif|webp)$/i.test(version.file);
  const textual = !isSvg && !isPng && a.type !== "page" && (isTextual(a) || a.type === "diagram");
  const text = useFetched(textual ? url : null, "text");
  const blob = useFetched(isSvg || isPng || a.type === "image" ? url : null, "blob");

  if (a.type === "page") {
    // Served from the daemon's origin with a sandbox CSP: no access to the app, its storage or its API.
    return <iframe className="artifact-frame" title={a.title} src={url} sandbox="allow-scripts" referrerPolicy="no-referrer" data-testid="artifact-frame" />;
  }
  if (isSvg || isPng || a.type === "image") {
    if (blob.error) return <div className="empty">{blob.error}</div>;
    return blob.value ? <img className="artifact-image" src={blob.value} alt={a.title} /> : <div className="empty">Loading…</div>;
  }
  if (!textual) {
    return (
      <div className="empty" data-testid="artifact-file">
        {version.file} · {formatBytes(version.bytes)}. <a href={url} download={version.file}>Download</a> to open it.
      </div>
    );
  }
  if (text.error) return <div className="empty">{text.error}</div>;
  if (text.value === null) return <div className="empty">Loading…</div>;
  return <TextBody file={version.file} text={text.value} project={pid} />;
}

function TextBody({ file, text, project }: { file: string; text: string; project: string }) {
  const ext = file.toLowerCase().split(".").pop() ?? "";
  const pretty = useMemo(() => {
    if (ext !== "json") return text;
    try { return JSON.stringify(JSON.parse(text), null, 2); } catch { return text; }
  }, [ext, text]);
  if (ext === "md" || ext === "markdown") return <BeadMarkdown className="md artifact-prose" text={text} project={project} data-testid="artifact-prose" />;
  if (ext === "csv" || ext === "tsv") return <Table text={text} sep={ext === "tsv" ? "\t" : ","} />;
  return <pre className="artifact-code" data-testid="artifact-code">{pretty}</pre>;
}

/** A CSV or TSV file as a table, the first row as its header. Quoted fields with the separator are kept whole. */
function Table({ text, sep }: { text: string; sep: string }) {
  const rows = useMemo(() => parseDelimited(text, sep).slice(0, 1000), [text, sep]);
  if (!rows.length) return <div className="empty">Empty.</div>;
  const [head, ...body] = rows;
  return (
    <div className="artifact-table-wrap">
      <table className="artifact-table" data-testid="artifact-table">
        <thead><tr>{head.map((c, i) => <th key={i}>{c}</th>)}</tr></thead>
        <tbody>{body.map((r, i) => <tr key={i}>{r.map((c, j) => <td key={j}>{c}</td>)}</tr>)}</tbody>
      </table>
    </div>
  );
}

export function parseDelimited(text: string, sep: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [], cell = "", quoted = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quoted) {
      if (ch === '"' && text[i + 1] === '"') { cell += '"'; i++; }
      else if (ch === '"') quoted = false;
      else cell += ch;
    } else if (ch === '"' && cell === "") quoted = true;
    else if (ch === sep) { row.push(cell); cell = ""; }
    else if (ch === "\n" || ch === "\r") {
      if (ch === "\r" && text[i + 1] === "\n") i++;
      row.push(cell); rows.push(row); row = []; cell = "";
    } else cell += ch;
  }
  if (cell !== "" || row.length) { row.push(cell); rows.push(row); }
  return rows;
}

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/** A URL's content as text, or as an object URL for a blob (revoked when it changes). */
function useFetched(url: string | null, as: "text" | "blob"): { value: string | null; error: string | null } {
  const [state, setState] = useState<{ value: string | null; error: string | null }>({ value: null, error: null });
  useEffect(() => {
    setState({ value: null, error: null });
    if (!url) return;
    let live = true, made: string | null = null;
    fetch(url).then(async (r) => {
      if (!r.ok) throw new Error(`Could not read it (${r.status}).`);
      const v = as === "text" ? await r.text() : (made = URL.createObjectURL(await r.blob()));
      if (live) setState({ value: v, error: null });
    }).catch((e) => { if (live) setState({ value: null, error: errText(e) }); });
    return () => { live = false; if (made) URL.revokeObjectURL(made); };
  }, [url, as]);
  return state;
}
