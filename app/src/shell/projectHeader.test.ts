import { afterEach, describe, expect, it } from "vitest";
import { buildEditorUrl } from "./ProjectHeader";
import {
  readLastDesktopApp,
  resolvePrimaryDesktopApp,
  writeLastDesktopApp,
} from "./OpenInEditor";

afterEach(() => {
  try { localStorage.clear(); } catch { /* node without storage */ }
});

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

describe("desktop open-in preference", () => {
  it("prefers the remembered app when installed, otherwise falls back to first installed", () => {
    const both = new Set(["vscodium", "finder"]);
    const finderOnly = new Set(["finder"]);

    expect(resolvePrimaryDesktopApp("finder", both)).toBe("finder");
    expect(resolvePrimaryDesktopApp("vscodium", both)).toBe("vscodium");
    expect(resolvePrimaryDesktopApp(null, both)).toBe("vscodium");
    expect(resolvePrimaryDesktopApp("vscodium", finderOnly)).toBe("finder");
    expect(resolvePrimaryDesktopApp(null, finderOnly)).toBe("finder");
  });

  it("persists and restores valid desktop app choices", () => {
    const store = new Map<string, string>();
    Object.defineProperty(globalThis, "localStorage", {
      value: {
        getItem: (k: string) => store.get(k) ?? null,
        setItem: (k: string, v: string) => { store.set(k, v); },
        clear: () => store.clear(),
      },
      configurable: true,
    });
    expect(readLastDesktopApp()).toBeNull();
    writeLastDesktopApp("finder");
    expect(readLastDesktopApp()).toBe("finder");
    writeLastDesktopApp("vscodium");
    expect(readLastDesktopApp()).toBe("vscodium");
  });
});
