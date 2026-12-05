import { describe, expect, it } from "vitest";
import type { Artifact, TranscriptItem } from "./api";
import { applyEvent, initialState } from "./store";
import { resolveRef } from "./objectRefs";
import { actionTitle, coordinatorAction } from "./components/transcript/actions";
import type { Step } from "./components/transcript/turns";
import { libraryView } from "./screens/Library";
import { parseDelimited } from "./components/artifacts/ArtifactView";

const art = (over: Partial<Artifact> = {}): Artifact => ({
  slug: "plan", project_id: "p1", title: "Migration plan", type: "doc", summary: "How we move it", made_by: { by: "coordinator" },
  pinned: false, versions: 1, path: "library/plan/plan.md", content_type: "text/markdown",
  version: { number: 1, commit: "abc", file: "plan.md", bytes: 10, made_by: { by: "coordinator" }, created_at: "2026-12-05T10:00:00Z" },
  created_at: "2026-12-05T10:00:00Z", updated_at: "2026-12-05T10:00:00Z", ...over,
});

describe("artifacts in the store", () => {
  it("keeps a loaded library current and ignores one not loaded", () => {
    const ev = (a: Artifact, seq = 1) => ({ seq, type: "artifact.published", payload: a, project_id: a.project_id, ts: "" });
    expect(applyEvent(initialState, ev(art()))).toBe(initialState);
    const loaded = { ...initialState, artifacts: { p1: {} } };
    const s = applyEvent(loaded, ev(art({ versions: 2 })));
    expect(s.artifacts.p1.plan.versions).toBe(2);
    const u = applyEvent(s, { ...ev(art({ pinned: true }), 2), type: "artifact.updated" });
    expect(u.artifacts.p1.plan.pinned).toBe(true);
  });
});

describe("artifact references", () => {
  const lookup = { tasks: {}, pullRequests: {}, decisions: {}, artifacts: { p1: { plan: art({ versions: 3 }) } } };
  it("shows an artifact with its type and version, opened beside the coordinator", () => {
    expect(resolveRef({ title: "old", link: "#/p/p1/a/plan" }, lookup)).toEqual({
      kind: "artifact", tag: "doc · v3", title: "Migration plan", status: undefined, href: "#/p/p1/a/plan", project: "p1",
    });
    expect(resolveRef({ title: "Given", link: "#/p/p1/library/other" }, lookup)).toMatchObject({ kind: "artifact", title: "Given", tag: undefined });
    expect(resolveRef({ title: "Library", link: "#/p/p1/library" }, lookup)).toMatchObject({ kind: "page" });
  });
});

describe("publish_artifact in the coordinator's transcript", () => {
  const step = (input: unknown, result: string, status: Step["status"] = "ok"): Step => {
    const call: TranscriptItem = {
      id: 1, role: "tool_call", text: JSON.stringify(input), tool_name: "mcp__quark-coordinator__publish_artifact", is_error: false, truncated: false,
    };
    const res: TranscriptItem = { id: 2, role: "tool_result", text: result, is_error: false, truncated: false };
    return { key: 1, call, result: res, status };
  };
  it("reads the slug and version from the tool's reply", () => {
    const a = coordinatorAction(step({ title: "Migration plan", content: "# x", file_name: "plan.md" },
      "Added Migration plan to the library (artifact migration-plan, doc). The user can open it beside your conversation."));
    expect(a).toEqual({ kind: "artifact", slug: "migration-plan", title: "Migration plan", version: 1 });
    expect(actionTitle(a!)).toBe("Added to the library");
    const v2 = coordinatorAction(step({ slug: "migration-plan", path: "plan.md" }, "Published Migration plan version 2 (artifact migration-plan)."));
    expect(v2).toEqual({ kind: "artifact", slug: "migration-plan", title: "migration-plan", version: 2 });
    expect(actionTitle(v2!)).toBe("Published version 2");
  });
  it("ignores a failed publish", () => {
    expect(coordinatorAction(step({ title: "x" }, "error: give `path` or `content`", "error"))).toBeNull();
    expect(coordinatorAction(step({ title: "x" }, "something else"))).toBeNull();
  });
});

describe("the library grid", () => {
  it("puts pinned first, newest first, and hides archived unless asked", () => {
    const all = [
      art({ slug: "a", updated_at: "2026-12-01T00:00:00Z" }),
      art({ slug: "b", updated_at: "2026-12-03T00:00:00Z" }),
      art({ slug: "c", pinned: true, updated_at: "2026-11-01T00:00:00Z" }),
      art({ slug: "d", archived_at: "2026-12-04T00:00:00Z" }),
      art({ slug: "e", type: "page", title: "Release board", summary: null }),
    ];
    const v = libraryView(all, { type: "all", q: "", archived: false });
    expect(v.pinned.map((a) => a.slug)).toEqual(["c"]);
    expect(v.rest.map((a) => a.slug)).toEqual(["e", "b", "a"]);
    expect(libraryView(all, { type: "page", q: "", archived: false }).rest.map((a) => a.slug)).toEqual(["e"]);
    expect(libraryView(all, { type: "all", q: "BOARD", archived: false }).rest.map((a) => a.slug)).toEqual(["e"]);
    expect(libraryView(all, { type: "all", q: "", archived: true }).rest.map((a) => a.slug)).toContain("d");
  });
  it("reads CSV with quoted fields", () => {
    expect(parseDelimited('name,note\r\na,"x, y"\nb,"say ""hi"""\n', ",")).toEqual([["name", "note"], ["a", "x, y"], ["b", 'say "hi"']]);
  });
});
