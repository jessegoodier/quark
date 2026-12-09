import { describe, expect, it } from "vitest";
import { buildEditorUrl } from "./ProjectHeader";

describe("buildEditorUrl", () => {
  it("preserves slashes and encodes path segments for ://file/ schemes", () => {
    expect(buildEditorUrl("vscodium://file/{path}", "/Users/me/my ws/proj")).toBe(
      "vscodium://file/Users/me/my%20ws/proj",
    );
    expect(buildEditorUrl("vscode://file/{path}", "/home/jesse/quark")).toBe(
      "vscode://file/home/jesse/quark",
    );
  });

  it("uses encodeURIComponent for query-parameter templates", () => {
    expect(buildEditorUrl("/code/?folder={path}", "/home/jesse/my ws")).toBe(
      "/code/?folder=%2Fhome%2Fjesse%2Fmy%20ws",
    );
  });
});
