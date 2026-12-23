import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

type HubTab = "active" | "launch" | "shots";

interface TabFloatIconPayload {
  tab: HubTab;
  label: string;
  title: string;
  shortLabel: string;
  badgeCount: number;
}

const ICONS: Record<HubTab, string> = {
  active: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="4" width="12" height="10" rx="2"/><rect x="9" y="10" width="12" height="10" rx="2"/></svg>`,
  launch: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/></svg>`,
  shots: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 8h3l2-3h6l2 3h3a1 1 0 0 1 1 1v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V9a1 1 0 0 1 1-1z"/><circle cx="12" cy="13.5" r="3.5"/></svg>`,
};

const currentWin = getCurrentWebviewWindow();
const shell = document.getElementById("tab-shell")!;
const orb = document.getElementById("tab-orb")!;
const iconEl = document.getElementById("tab-icon")!;
const lblEl = document.getElementById("tab-lbl")!;
const badgeEl = document.getElementById("tab-badge")!;

let currentTab: HubTab = "active";

async function refresh() {
  try {
    const payload = await invoke<TabFloatIconPayload>("get_tab_float_icon_payload", {
      label: currentWin.label,
    });
    currentTab = payload.tab;
    orb.className = `orb tab-${payload.tab}`;
    iconEl.innerHTML = ICONS[payload.tab];
    lblEl.textContent = payload.shortLabel;
    shell.title = `${payload.title} • Click: Open • Drag: Move • Right-click: Dock back`;

    badgeEl.textContent = String(payload.badgeCount);
    badgeEl.classList.toggle("hidden", payload.badgeCount === 0);
  } catch (err) {
    lblEl.textContent = "Err";
    shell.title = String(err);
  }
}

function setupPointer() {
  let startX = 0;
  let startY = 0;
  let dragging = false;
  let active = false;

  shell.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    active = true;
    dragging = false;
    startX = e.screenX;
    startY = e.screenY;
  });

  window.addEventListener("pointermove", (e) => {
    if (!active || dragging) return;
    if (Math.abs(e.screenX - startX) > 4 || Math.abs(e.screenY - startY) > 4) {
      dragging = true;
      active = false;
      void currentWin.startDragging();
    }
  });

  window.addEventListener("pointerup", () => {
    if (!active) return;
    const wasClick = !dragging;
    active = false;
    dragging = false;
    if (wasClick) {
      void invoke("activate_tab_float_icon", { tab: currentTab });
    }
  });

  shell.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    void invoke("remove_tab_float_icon", { tab: currentTab });
  });
}

async function init() {
  setupPointer();
  await refresh();

  await listen("floatdeck://state-updated", () => void refresh());
  await listen("floatdeck://screenshot-taken", () => void refresh());
  await listen("floatdeck://screenshots-updated", () => void refresh());
}

void init();
