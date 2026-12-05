// The Library tab: every document, page, diagram and file the coordinator, its workers or you
// published to the Project, as a grid of cards, pinned first. A card opens the artifact beside the
// coordinator; with a slug in the URL the artifact shows here at full width.
import React, { useEffect, useMemo, useRef, useState } from "react";
import { api, ARTIFACT_TYPES, makerLabel, type Artifact, type ArtifactType } from "../api";
import { go, href } from "../nav";
import { loadArtifacts, putArtifact, useStore } from "../store";
import { ago, errText, savedUser } from "../util";
import { ARTIFACT_TYPE_LABEL, ArtifactCard, Button, cx, TextInput, Toggle } from "../ui";
import { ArtifactView } from "../components/artifacts/ArtifactView";
import { Unavailable } from "../components/Unavailable";
import { openArtifact } from "../shell/projectPanel";

type Filter = "all" | ArtifactType;

/** The artifacts to show, pinned first, then the most recently changed. */
export function libraryView(all: Artifact[], f: { type: Filter; q: string; archived: boolean }): { pinned: Artifact[]; rest: Artifact[] } {
  const q = f.q.trim().toLowerCase();
  const shown = all
    .filter((a) => f.archived || !a.archived_at)
    .filter((a) => f.type === "all" || a.type === f.type)
    .filter((a) => !q || a.title.toLowerCase().includes(q) || (a.summary ?? "").toLowerCase().includes(q))
    .sort((x, y) => y.updated_at.localeCompare(x.updated_at));
  return { pinned: shown.filter((a) => a.pinned), rest: shown.filter((a) => !a.pinned) };
}

export function Library({ project: pid, slug }: { project: string; slug?: string }) {
  if (slug) return <div className="library-full"><ArtifactView key={slug} pid={pid} slug={slug} full /></div>;
  return <LibraryGrid pid={pid} />;
}

function LibraryGrid({ pid }: { pid: string }) {
  const loaded = useStore((s) => s.artifacts[pid]);
  const [status, setStatus] = useState<"ok" | "unavailable" | string>("ok");
  const [type, setType] = useState<Filter>("all");
  const [q, setQ] = useState("");
  const [archived, setArchived] = useState(false);
  const [adding, setAdding] = useState<string | null>(null);
  const file = useRef<HTMLInputElement>(null);

  useEffect(() => {
    loadArtifacts(pid).then(setStatus, (e) => setStatus(errText(e)));
  }, [pid]);

  const all = useMemo(() => Object.values(loaded ?? {}), [loaded]);
  const counts = useMemo(() => {
    const c: Partial<Record<ArtifactType, number>> = {};
    for (const a of all) if (!a.archived_at) c[a.type] = (c[a.type] ?? 0) + 1;
    return c;
  }, [all]);
  const { pinned, rest } = useMemo(() => libraryView(all, { type, q, archived }), [all, type, q, archived]);

  if (status === "unavailable") return <Unavailable what="The library" endpoint={`/v1/projects/${pid}/artifacts`} />;

  const open = (a: Artifact) => { openArtifact(pid, a.slug); go({ name: "artifact", project: pid, slug: a.slug }); };
  const add = (f: File | undefined) => {
    if (!f) return;
    setAdding(`Adding ${f.name}…`);
    const title = f.name.replace(/\.[^.]+$/, "") || f.name;
    api.addArtifact(pid, f, title, savedUser() || undefined)
      .then((a) => { putArtifact(a); setAdding(null); }, (e) => setAdding(errText(e)));
  };
  const card = (a: Artifact) => (
    <ArtifactCard key={a.slug} type={a.type} title={a.title} summary={a.summary ?? undefined} maker={makerLabel(a.made_by)}
      version={a.versions} updated={ago(a.updated_at)} pinned={a.pinned} archived={!!a.archived_at}
      href={href({ name: "artifact", project: pid, slug: a.slug })} onOpen={() => open(a)} />
  );

  return (
    <div className="library" data-testid="library">
      <div className="library-bar">
        <div className="library-filters" role="tablist" aria-label="Type">
          {(["all", ...ARTIFACT_TYPES] as Filter[]).filter((t) => t === "all" || counts[t] || type === t).map((t) => (
            <button key={t} role="tab" aria-selected={type === t} className={cx("library-filter", type === t && "on")}
              onClick={() => setType(t)} data-testid={`library-filter-${t}`}>
              {t === "all" ? "All" : ARTIFACT_TYPE_LABEL[t]}
              {t !== "all" && <span className="faint">{counts[t] ?? 0}</span>}
            </button>
          ))}
        </div>
        <span className="spacer" />
        <TextInput className="library-search" aria-label="Search the library" placeholder="Search" value={q} onChange={(e) => setQ(e.target.value)} />
        <span className="library-archived"><Toggle checked={archived} onCheckedChange={setArchived} label="Show archived artifacts" testid="library-archived" />Archived</span>
        <Button onClick={() => file.current?.click()} data-testid="library-add">Add file</Button>
        <input ref={file} type="file" hidden onChange={(e) => { add(e.target.files?.[0]); e.target.value = ""; }} />
      </div>
      {adding && <div className="library-note" role="status">{adding}</div>}
      {status !== "ok" && <div className="library-note" role="alert">{status}</div>}
      {loaded && !all.length && (
        <div className="library-empty" data-testid="library-empty">
          <p>Nothing in the library yet.</p>
          <p className="faint">Reports, plans, pages and diagrams that the coordinator or its workers publish land here, versioned in the Project repo. Ask the coordinator to write one up, or add a file.</p>
        </div>
      )}
      {pinned.length > 0 && <section className="library-section">
        <h3 className="library-section-head">Pinned</h3>
        <div className="artifact-grid">{pinned.map(card)}</div>
      </section>}
      {rest.length > 0 && <section className="library-section">
        {pinned.length > 0 && <h3 className="library-section-head">Everything else</h3>}
        <div className="artifact-grid">{rest.map(card)}</div>
      </section>}
      {loaded && all.length > 0 && !pinned.length && !rest.length && <p className="library-note faint">Nothing matches.</p>}
    </div>
  );
}
