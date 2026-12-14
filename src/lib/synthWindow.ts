import { isTauri } from "./tauriBridge";

/** True when this webview is the detached synth window (?window=synth). */
export function isSynthWindow(): boolean {
  try { return new URLSearchParams(window.location.search).get("window") === "synth"; }
  catch { return false; }
}

/** Open (or focus) the detached synth window. No-op fallback opens a browser window in demo mode. */
export async function openSynthWindow(): Promise<void> {
  if (!isTauri()) {
    window.open("?window=synth", "noizmaker-synth", "width=1240,height=640");
    return;
  }
  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  const existing = await WebviewWindow.getByLabel("synth");
  if (existing) { await existing.setFocus(); return; }
  const win = new WebviewWindow("synth", {
    title: "NoizMaker — Synth (detached)",
    url: "index.html?window=synth",
    width: 1240, height: 640, minWidth: 720, minHeight: 420,
    resizable: true, decorations: true,
  });
  win.once("tauri://created", () => { void win.setFocus(); });
}

/** Whether the detached synth window exists (main window hides its inline rack then). */
export async function synthWindowOpen(): Promise<boolean> {
  if (!isTauri()) return false;
  try {
    const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
    return (await WebviewWindow.getByLabel("synth")) !== null;
  } catch { return false; }
}

/** Close this (synth) window. */
export async function closeSynthWindow(): Promise<void> {
  if (!isTauri()) { window.close(); return; }
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().close();
}
