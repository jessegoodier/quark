// Open a project's workspace folder in an editor or file manager.
//
// - In the web UI (or a plain browser), renders a single "Open in <VSCodium>" link opening the
//   configured web VSCodium URL (`QUARKD_EDITOR_URL`, default `/code/?folder={path}`) in a new tab.
// - In the macOS desktop app (Tauri), renders a split button whose primary action opens with the
//   remembered choice (`localStorage`) and whose dropdown switches between installed desktop apps
//   (VSCodium, Finder; extensible to Cursor, IBM Bob, etc.). An uninstalled app appears grayed out
//   and navigates to Setup (`#/setup`) when clicked so the person can install it with Homebrew.
import React, { useEffect, useState } from "react";
import { isHostedPage } from "../api";
import { go } from "../nav";
import { useCapabilities, useStore } from "../store";
import { Menu, type MenuAction } from "../ui";

export type DesktopAppId = "vscodium" | "finder";

export interface DesktopTarget {
  id: DesktopAppId;
  label: string;
  /** Setup check id to direct to when not installed. */
  setupCheckId?: string;
}

// Add future desktop targets (e.g. Cursor, IBM Bob) here and in `app/src-tauri/src/lib.rs`.
export const DESKTOP_TARGETS: readonly DesktopTarget[] = [
  { id: "vscodium", label: "VSCodium", setupCheckId: "vscodium" },
  { id: "finder", label: "Finder" },
];

const LAST_APP_KEY = "quark.openInApp";

interface TauriInternals {
  invoke?: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
}

export interface DesktopOpenerBridge {
  availableApps: () => Promise<string[]>;
  openInApp: (path: string, app: DesktopAppId) => Promise<void>;
}

declare global {
  interface Window {
    /** Test seam: stands in for the Tauri desktop app opener commands in tests. */
    __quarkDesktopOpener?: DesktopOpenerBridge;
  }
}

export function isDesktopApp(): boolean {
  if (typeof window === "undefined") return false;
  if (window.__quarkDesktopOpener) return true;
  const tauri = window.__TAURI_INTERNALS__ as TauriInternals | undefined;
  return typeof tauri?.invoke === "function";
}

function desktopBridge(): DesktopOpenerBridge | null {
  if (typeof window === "undefined") return null;
  if (window.__quarkDesktopOpener) return window.__quarkDesktopOpener;
  const tauri = window.__TAURI_INTERNALS__ as TauriInternals | undefined;
  if (typeof tauri?.invoke !== "function") return null;
  const invoke = tauri.invoke.bind(tauri);
  return {
    availableApps: () => invoke<string[]>("available_desktop_apps"),
    openInApp: (path, app) => invoke<void>("open_workspace_in_app", { path, app }),
  };
}

export function readLastDesktopApp(): DesktopAppId | null {
  try {
    const raw = localStorage.getItem(LAST_APP_KEY);
    if (DESKTOP_TARGETS.some((t) => t.id === raw)) return raw as DesktopAppId;
  } catch { /* storage unavailable */ }
  return null;
}

export function writeLastDesktopApp(app: DesktopAppId) {
  try { localStorage.setItem(LAST_APP_KEY, app); } catch { /* storage unavailable */ }
}

/** Picks the primary desktop target: remembered choice if installed, else first installed, else Finder. */
export function resolvePrimaryDesktopApp(
  remembered: DesktopAppId | null,
  available: ReadonlySet<string>,
): DesktopAppId {
  if (remembered && available.has(remembered)) return remembered;
  const firstInstalled = DESKTOP_TARGETS.find((t) => available.has(t.id));
  return firstInstalled?.id ?? "finder";
}

export function buildEditorUrl(template: string, workspacePath: string): string {
  if (template.includes("://file/")) {
    const encodedPath = workspacePath.split("/").map(encodeURIComponent).join("/");
    return template.replace("://file/{path}", `://file/${encodedPath.replace(/^\/+/, "")}`)
      .replaceAll("{path}", encodedPath);
  }
  return template.replaceAll("{path}", encodeURIComponent(workspacePath));
}

/** VSCodium ribbon logo mark (monochrome, inherits `currentColor`). */
export function VscodiumIcon({ size = 14 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M17.5 3.2L8.4 12l9.1 8.8 3.3-1.6V4.8l-3.3-1.6z" />
      <path d="M17.5 3.2v17.6" />
      <path d="M3.2 8.2L8.4 12l-5.2 3.8" />
    </svg>
  );
}

/** macOS Finder mark (monochrome, inherits `currentColor`). */
export function FinderIcon({ size = 14 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="3" y="3" width="18" height="18" rx="4" />
      <path d="M12.5 3c-1.3 3.4-1.7 6.3-1.5 9.2h2.2c-.3 2.7-.6 5.6-1.2 8.8" />
      <path d="M8.5 9.5v1.5M15.5 9.5v1.5" />
      <path d="M8.2 15.5c1.1 1 2.4 1.5 3.8 1.5s2.7-.5 3.8-1.5" />
    </svg>
  );
}

function targetIcon(id: DesktopAppId, size = 14): React.ReactNode {
  return id === "vscodium" ? <VscodiumIcon size={size} /> : <FinderIcon size={size} />;
}

const CHEVRON_DOWN = (
  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <polyline points="6 9 12 15 18 9" />
  </svg>
);

export function OpenInEditor({ workspacePath }: { workspacePath?: string | null }) {
  const path = workspacePath?.trim();
  const caps = useCapabilities();
  const hosted = useStore((s) => s.health?.hosted) || isHostedPage();
  const desktop = !hosted && isDesktopApp();
  const [available, setAvailable] = useState<Set<string>>(() => new Set(["finder"]));
  const [remembered, setRemembered] = useState<DesktopAppId | null>(() => readLastDesktopApp());

  useEffect(() => {
    if (!desktop) return;
    const bridge = desktopBridge();
    if (!bridge) return;
    let live = true;
    bridge.availableApps().then((list) => {
      if (live) setAvailable(new Set(list));
    }).catch(() => { /* keep Finder fallback */ });
    return () => { live = false; };
  }, [desktop]);

  if (!path) return null;

  // Desktop app (macOS Tauri): split button remembering last choice, with uninstalled apps grayed out -> Setup.
  if (desktop) {
    const primaryId = resolvePrimaryDesktopApp(remembered, available);
    const primary = DESKTOP_TARGETS.find((t) => t.id === primaryId) ?? DESKTOP_TARGETS[0];
    const openWith = (id: DesktopAppId) => {
      const bridge = desktopBridge();
      if (!bridge) return;
      writeLastDesktopApp(id);
      setRemembered(id);
      void bridge.openInApp(path, id).catch(() => {});
    };
    const actions: MenuAction[] = DESKTOP_TARGETS.map((t) => {
      const installed = available.has(t.id);
      if (!installed) {
        return {
          label: t.label,
          icon: targetIcon(t.id, 15),
          detail: "Install in Setup",
          muted: true,
          testid: `open-in-option-${t.id}`,
          onSelect: () => go({ name: "setup" }),
        };
      }
      return {
        label: t.label,
        icon: targetIcon(t.id, 15),
        detail: primaryId === t.id ? "Default" : undefined,
        testid: `open-in-option-${t.id}`,
        onSelect: () => openWith(t.id),
      };
    });

    // Opens project.workspace_path (the full project workspace); we may later ask which repo inside it to open if this proves awkward for multi-repo projects.
    return (
      <div className="ph-split" data-testid="open-in-split">
        <button
          type="button"
          className="ph-split-main"
          data-testid="open-in-primary"
          aria-label={`Open in ${primary.label}`}
          title={`Open ${path} in ${primary.label}`}
          onClick={() => openWith(primary.id)}
        >
          <span>Open in</span>
          {targetIcon(primary.id, 14)}
        </button>
        <Menu
          label="Open project folder with"
          align="end"
          groups={[{ label: "Open with", actions }]}
          trigger={
            <button
              type="button"
              className="ph-split-more"
              data-testid="open-in-menu"
              aria-label="Choose app to open project folder"
              title="Choose app to open project folder"
            >
              {CHEVRON_DOWN}
            </button>
          }
        />
      </div>
    );
  }

  // Web UI / plain browser: open web VSCodium in a new tab with "Open in <VSCodium logo>".
  const editorTpl = caps.editor_url_template?.trim();
  if (!editorTpl) return null;
  const editorUrl = buildEditorUrl(editorTpl, path);
  const openInNewTab = /^(https?:\/\/|\/)/.test(editorUrl);
  return (
    <a
      href={editorUrl}
      className="ph-settings ph-open-in"
      data-testid="open-in-vscode"
      aria-label="Open in VSCodium"
      title={`Open ${path} in VSCodium`}
      {...(openInNewTab ? { target: "_blank", rel: "noopener noreferrer" } : {})}
    >
      <span>Open in</span>
      <VscodiumIcon size={14} />
    </a>
  );
}
