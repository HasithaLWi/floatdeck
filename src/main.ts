import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

type HubTab = "active" | "launch" | "shots";
type PriorityTier = "normal" | "pinned" | "high";
type WindowKind = "native" | "web" | "sticky_shot";
type LaunchTargetKind = "native_app" | "web_view" | "built_in_tool";
type SnapPreset =
  | "mini_top_right"
  | "mini_bottom_right"
  | "floating_card"
  | "side_strip_left"
  | "side_strip_right";

interface ManagedWindow {
  id: string;
  label: string | null;
  hwnd: number;
  pid: number;
  title: string;
  processName: string;
  kind: WindowKind;
  priority: PriorityTier;
  hiddenToBubble: boolean;
  opacity: number;
  clickThrough: boolean;
  url: string | null;
}

interface OpenDesktopWindow {
  hwnd: number;
  pid: number;
  title: string;
  processName: string;
  alreadyManaged: boolean;
}

interface LauncherItem {
  id: string;
  name: string;
  subtitle: string;
  kind: LaunchTargetKind;
  target: string;
  args: string[];
  category: string;
  custom: boolean;
  defaultPriority: PriorityTier;
}

interface ScreenshotRecord {
  id: string;
  windowId: string;
  windowTitle: string;
  filePath: string;
  fileName: string;
  width: number;
  height: number;
  createdAt: string;
  previewDataUrl: string;
}

interface ShortcutStatus {
  combo: string;
  action: string;
  registered: boolean;
}

interface AppInfo {
  version: string;
  author: string;
  team: string;
  githubUrl: string;
  shortcuts: ShortcutStatus[];
}

interface QuitImpact {
  hiddenCount: number;
  ghostCount: number;
}

const currentWin = getCurrentWebviewWindow();

let isExpanded = false;
let selectedCategory = "All";
let searchQuery = "";
let githubUrl = "https://github.com/HasithaLWi/floatdeck";

let managedWindows: ManagedWindow[] = [];
let openDesktopWindows: OpenDesktopWindow[] = [];
let launcherItems: LauncherItem[] = [];
let screenshots: ScreenshotRecord[] = [];
let detachedTabs = new Set<HubTab>();

const bubbleView = document.getElementById("bubble-view")!;
const hudView = document.getElementById("hud-view")!;
const bubbleBadge = document.getElementById("bubble-badge")!;
const toastBar = document.getElementById("toast-bar")!;
const quitConfirmEl = document.getElementById("quit-confirm")!;
const quitConfirmTextEl = document.getElementById("quit-confirm-text")!;
const managedListEl = document.getElementById("managed-list")!;
const hiddenChipsEl = document.getElementById("hidden-chips")!;
const openSelectEl = document.getElementById("open-windows-select") as HTMLSelectElement;
const launcherListEl = document.getElementById("launcher-list")!;
const launcherCatsEl = document.getElementById("launcher-categories")!;
const shotsListEl = document.getElementById("shots-list")!;
const countActiveEl = document.getElementById("count-active")!;
const countShotsEl = document.getElementById("count-shots")!;
const brandVersionEl = document.getElementById("brand-version")!;
const footerCreditsEl = document.getElementById("footer-credits")!;
const footerGithubEl = document.getElementById("footer-github")!;
const shortcutWarnEl = document.getElementById("shortcut-warn")!;

let toastTimer: number | null = null;

function esc(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function showToast(message: string, isError = false) {
  toastBar.textContent = message;
  toastBar.classList.toggle("error", isError);
  toastBar.classList.remove("hidden");
  if (toastTimer !== null) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    toastBar.classList.add("hidden");
  }, 3400);
}

function switchTab(target: HubTab) {
  document
    .querySelectorAll<HTMLButtonElement>(".tab-btn")
    .forEach((b) => b.classList.toggle("active", b.dataset.tab === target));
  document
    .querySelectorAll(".tab-panel")
    .forEach((p) => p.classList.toggle("active", p.id === `tab-${target}`));
  if (target === "shots") void refreshScreenshots();
  if (target === "active") void Promise.all([refreshManaged(), refreshOpenDesktop()]);
}

function applyHubModeVisual(expanded: boolean) {
  isExpanded = expanded;
  document.body.classList.toggle("mode-hud", expanded);
  document.body.classList.toggle("mode-bubble", !expanded);
  bubbleView.classList.toggle("hidden", expanded);
  hudView.classList.toggle("hidden", !expanded);
  if (!expanded) quitConfirmEl.classList.add("hidden");
}

async function setExpanded(expanded: boolean) {
  try {
    await invoke<boolean>("set_hub_expanded", { expanded });
    applyHubModeVisual(expanded);
    if (expanded) {
      await Promise.all([
        refreshManaged(),
        refreshOpenDesktop(),
        refreshLauncher(),
        refreshScreenshots(),
        refreshTabIcons(),
      ]);
    }
  } catch (err) {
    showToast(String(err), true);
  }
}

function updateBubbleBadge() {
  const hiddenCount = managedWindows.filter((w) => w.hiddenToBubble).length;
  const total = hiddenCount > 0 ? hiddenCount : managedWindows.length;
  bubbleBadge.textContent = String(total);
  bubbleBadge.classList.toggle("hidden", total === 0);
}

async function refreshAppInfo() {
  try {
    const info = await invoke<AppInfo>("get_app_info");
    githubUrl = info.githubUrl;
    brandVersionEl.textContent = `v${info.version}`;
    footerCreditsEl.textContent = `${info.author} · ${info.team}`;
    footerGithubEl.textContent = info.githubUrl.replace(/^https?:\/\//, "");
    footerGithubEl.title = `Click to copy ${info.githubUrl}`;

    const failed = info.shortcuts.filter((s) => !s.registered);
    if (failed.length > 0) {
      shortcutWarnEl.classList.remove("hidden");
      shortcutWarnEl.title = `In use by another app: ${failed.map((f) => f.combo).join(", ")}`;
    } else {
      shortcutWarnEl.classList.add("hidden");
    }
  } catch (err) {
    showToast(String(err), true);
  }
}

async function refreshTabIcons() {
  try {
    const tabs = await invoke<HubTab[]>("list_tab_float_icons");
    detachedTabs = new Set(tabs);
    document.querySelectorAll<HTMLButtonElement>("[data-float-tab]").forEach((btn) => {
      const tab = btn.dataset.floatTab as HubTab;
      const isDetached = detachedTabs.has(tab);
      btn.classList.toggle("detached", isDetached);
      btn.textContent = isDetached ? "●" : "↗";
      btn.title = isDetached
        ? `Dock ${tab} floating icon back`
        : `Pop out separate floating icon for ${tab} tab`;
    });
  } catch (err) {
    showToast(String(err), true);
  }
}

async function refreshManaged() {
  try {
    managedWindows = await invoke<ManagedWindow[]>("list_managed_windows");
    countActiveEl.textContent = String(managedWindows.length);
    updateBubbleBadge();
    renderManagedWindows();
  } catch (err) {
    showToast(String(err), true);
  }
}

async function refreshOpenDesktop() {
  try {
    openDesktopWindows = await invoke<OpenDesktopWindow[]>("list_desktop_windows");
    const available = openDesktopWindows.filter((w) => !w.alreadyManaged);
    openSelectEl.innerHTML =
      `<option value="">Attach open desktop window (${available.length})...</option>` +
      available
        .map(
          (w) =>
            `<option value="${w.hwnd}">${esc(w.title)} (${esc(w.processName)})</option>`
        )
        .join("");
  } catch (err) {
    showToast(String(err), true);
  }
}

async function refreshLauncher() {
  try {
    launcherItems = await invoke<LauncherItem[]>("get_launcher_items");
    renderLauncher();
  } catch (err) {
    showToast(String(err), true);
  }
}

async function refreshScreenshots() {
  try {
    screenshots = await invoke<ScreenshotRecord[]>("list_screenshots");
    countShotsEl.textContent = String(screenshots.length);
    renderScreenshots();
  } catch (err) {
    showToast(String(err), true);
  }
}

function renderManagedWindows() {
  const hiddenOnes = managedWindows.filter((w) => w.hiddenToBubble);
  if (hiddenOnes.length > 0) {
    hiddenChipsEl.classList.remove("hidden");
    hiddenChipsEl.innerHTML =
      `<span class="muted">Collapsed in bubble:</span>` +
      hiddenOnes
        .map(
          (w) =>
            `<button class="chip-restore" data-restore="${esc(w.id)}" title="Restore ${esc(w.title)}">↗ ${esc(w.title.slice(0, 22))}</button>`
        )
        .join("");
  } else {
    hiddenChipsEl.classList.add("hidden");
    hiddenChipsEl.innerHTML = "";
  }

  if (managedWindows.length === 0) {
    managedListEl.innerHTML = `
      <div class="empty-state">
        No floating windows tracked yet.<br />
        Launch a mini-app from <b>Launch</b> or attach any open desktop window above.
      </div>`;
    return;
  }

  managedListEl.innerHTML = managedWindows
    .map((w) => {
      const tierClass =
        w.priority === "high"
          ? "priority-high"
          : w.priority === "pinned"
          ? "priority-pinned"
          : "";
      const opacityPct = Math.round((w.opacity / 255) * 100);
      return `
      <article class="win-card ${tierClass}" data-id="${esc(w.id)}">
        <div class="win-top">
          <div class="win-title-wrap">
            <div class="win-title" title="${esc(w.title)}">${esc(w.title)}</div>
            <div class="win-meta">
              <span>${esc(w.processName)}</span>
              <span class="tag ${w.priority}">${w.priority === "high" ? "P1 High" : w.priority}</span>
              ${w.hiddenToBubble ? `<span class="tag">In Bubble</span>` : ""}
              ${w.clickThrough ? `<span class="tag">Ghost</span>` : ""}
            </div>
          </div>
          <div class="win-actions">
            <button class="mini-btn" data-action="focus" title="Bring to front">Focus</button>
            <button class="mini-btn" data-action="snap-shot" title="Take separate screenshot of this window">📷</button>
            <button class="mini-btn ${w.hiddenToBubble ? "active" : ""}" data-action="toggle-hide" title="Hide into floating bubble / Restore">${w.hiddenToBubble ? "Show" : "Hide"}</button>
            <button class="mini-btn" data-action="detach" title="Stop tracking without closing the app">Detach</button>
            <button class="mini-btn danger" data-action="close" title="Close the actual app window">×</button>
          </div>
        </div>

        <div class="win-actions">
          <span class="muted">Priority:</span>
          <button class="mini-btn ${w.priority === "normal" ? "active" : ""}" data-priority="normal">Normal</button>
          <button class="mini-btn ${w.priority === "pinned" ? "active" : ""}" data-priority="pinned">Pinned</button>
          <button class="mini-btn ${w.priority === "high" ? "active" : ""}" data-priority="high">Top P1</button>
          <button class="mini-btn ${w.clickThrough ? "active" : ""}" data-action="ghost" title="Toggle click-through ghost mode">👻 Ghost</button>
        </div>

        <div class="snap-row">
          <span class="muted">Float:</span>
          <button class="mini-btn" data-snap="mini_top_right">↗ Top-R</button>
          <button class="mini-btn" data-snap="mini_bottom_right">↘ Bot-R</button>
          <button class="mini-btn" data-snap="floating_card">◱ Card</button>
          <button class="mini-btn" data-snap="side_strip_left">◧ Left</button>
          <button class="mini-btn" data-snap="side_strip_right">◨ Right</button>
        </div>

        <div class="win-sliders">
          <span>Opacity ${opacityPct}%</span>
          <input type="range" min="75" max="255" value="${w.opacity}" data-action="opacity" />
        </div>
      </article>`;
    })
    .join("");
}

function renderLauncher() {
  const categories = ["All", ...Array.from(new Set(launcherItems.map((i) => i.category)))];
  launcherCatsEl.innerHTML = categories
    .map(
      (c) =>
        `<button class="cat-chip ${selectedCategory === c ? "active" : ""}" data-cat="${esc(c)}">${esc(c)}</button>`
    )
    .join("");

  const q = searchQuery.trim().toLowerCase();
  const filtered = launcherItems.filter((item) => {
    const catOk = selectedCategory === "All" || item.category === selectedCategory;
    const textOk =
      q === "" ||
      item.name.toLowerCase().includes(q) ||
      item.subtitle.toLowerCase().includes(q) ||
      item.target.toLowerCase().includes(q);
    return catOk && textOk;
  });

  if (filtered.length === 0) {
    launcherListEl.innerHTML = `<div class="empty-state">No matching apps found.</div>`;
    return;
  }

  launcherListEl.innerHTML = filtered
    .map(
      (item) => `
      <div class="launch-item">
        <div class="launch-info">
          <div class="launch-name">${esc(item.name)} <span class="tag">${esc(item.category)}</span></div>
          <div class="launch-sub" title="${esc(item.target)}">${esc(item.subtitle)}</div>
        </div>
        <div class="win-actions">
          ${item.custom ? `<button class="mini-btn danger" data-remove-custom="${esc(item.id)}" title="Remove custom item">×</button>` : ""}
          <button class="btn-accent" data-launch="${esc(item.id)}">Open</button>
        </div>
      </div>`
    )
    .join("");
}

function renderScreenshots() {
  if (screenshots.length === 0) {
    shotsListEl.innerHTML = `
      <div class="empty-state">
        No per-window screenshots yet.<br />
        Click <b>📷</b> on any window card or press <b>Alt+Shift+S</b>.
      </div>`;
    return;
  }

  shotsListEl.innerHTML = screenshots
    .map(
      (s) => `
      <div class="shot-card">
        <img class="shot-thumb" src="${s.previewDataUrl}" alt="${esc(s.windowTitle)}" />
        <div class="shot-foot">
          <div class="launch-info">
            <div class="launch-name">${esc(s.windowTitle)}</div>
            <div class="launch-sub">${s.width}×${s.height} • ${esc(s.fileName)}</div>
          </div>
          <button class="btn-accent" data-pin-shot="${esc(s.id)}">📌 Pin Float</button>
        </div>
      </div>`
    )
    .join("");
}

function setupBubblePointerInteraction() {
  let startX = 0;
  let startY = 0;
  let dragging = false;
  let activePointer = false;

  bubbleView.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    activePointer = true;
    dragging = false;
    startX = e.screenX;
    startY = e.screenY;
  });

  window.addEventListener("pointermove", (e) => {
    if (!activePointer || dragging || isExpanded) return;
    const dx = Math.abs(e.screenX - startX);
    const dy = Math.abs(e.screenY - startY);
    if (dx > 4 || dy > 4) {
      dragging = true;
      activePointer = false;
      void currentWin.startDragging();
    }
  });

  window.addEventListener("pointerup", () => {
    if (!activePointer) return;
    const wasClick = !dragging && !isExpanded;
    activePointer = false;
    dragging = false;
    if (wasClick) {
      void setExpanded(true);
    }
  });
}

function bindEvents() {
  setupBubblePointerInteraction();

  document.getElementById("btn-collapse")?.addEventListener("click", () => {
    void setExpanded(false);
  });

  document.getElementById("btn-snap-hub")?.addEventListener("click", async () => {
    try {
      await invoke("snap_hub_to_edge");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("btn-quit")?.addEventListener("click", async () => {
    try {
      const impact = await invoke<QuitImpact>("get_quit_impact");
      const total = impact.hiddenCount + impact.ghostCount;
      if (total > 0) {
        const parts: string[] = [];
        if (impact.hiddenCount > 0) parts.push(`${impact.hiddenCount} hidden`);
        if (impact.ghostCount > 0) parts.push(`${impact.ghostCount} ghost`);
        quitConfirmTextEl.textContent = `Restore ${parts.join(" & ")} window(s) and quit?`;
        quitConfirmEl.classList.remove("hidden");
      } else {
        await invoke("quit_floatdeck");
      }
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("btn-quit-cancel")?.addEventListener("click", () => {
    quitConfirmEl.classList.add("hidden");
  });

  document.getElementById("btn-quit-confirm")?.addEventListener("click", () => {
    void invoke("quit_floatdeck");
  });

  document.getElementById("btn-panic-restore")?.addEventListener("click", () => {
    void invoke("panic_restore_windows");
  });

  footerGithubEl.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(githubUrl);
      showToast(`Copied ${githubUrl}`);
    } catch {
      showToast(githubUrl);
    }
  });

  document.querySelectorAll<HTMLButtonElement>(".tab-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      switchTab(btn.dataset.tab as HubTab);
    });
  });

  document.querySelectorAll<HTMLButtonElement>("[data-float-tab]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const tab = btn.dataset.floatTab as HubTab;
      try {
        if (detachedTabs.has(tab)) {
          await invoke("remove_tab_float_icon", { tab });
          showToast(`Docked ${tab} icon back`);
        } else {
          await invoke("spawn_tab_float_icon", { tab });
          showToast(`Floated separate ${tab} icon`);
        }
        await refreshTabIcons();
      } catch (err) {
        showToast(String(err), true);
      }
    });
  });

  document.getElementById("btn-refresh-open")?.addEventListener("click", () => {
    void refreshOpenDesktop();
  });

  document.getElementById("btn-attach-selected")?.addEventListener("click", async () => {
    const hwnd = Number(openSelectEl.value);
    if (!hwnd) return;
    try {
      await invoke("attach_desktop_window", { hwnd, priority: "pinned" });
      await Promise.all([refreshManaged(), refreshOpenDesktop()]);
      showToast("Attached window to FloatDeck");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  hiddenChipsEl.addEventListener("click", async (e) => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>("[data-restore]");
    if (!btn) return;
    const id = btn.dataset.restore!;
    try {
      await invoke("toggle_window_hidden", { id, hidden: false });
      await refreshManaged();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  managedListEl.addEventListener("click", async (e) => {
    const target = e.target as HTMLElement;
    const card = target.closest<HTMLElement>(".win-card");
    if (!card) return;
    const id = card.dataset.id!;
    const win = managedWindows.find((w) => w.id === id);
    if (!win) return;

    const prioBtn = target.closest<HTMLButtonElement>("[data-priority]");
    if (prioBtn) {
      const priority = prioBtn.dataset.priority as PriorityTier;
      try {
        await invoke("set_window_priority", { id, priority });
        await refreshManaged();
      } catch (err) {
        showToast(String(err), true);
      }
      return;
    }

    const snapBtn = target.closest<HTMLButtonElement>("[data-snap]");
    if (snapBtn) {
      const preset = snapBtn.dataset.snap as SnapPreset;
      try {
        await invoke("snap_window", { id, preset });
      } catch (err) {
        showToast(String(err), true);
      }
      return;
    }

    const actionBtn = target.closest<HTMLButtonElement>("[data-action]");
    if (!actionBtn) return;
    const action = actionBtn.dataset.action;

    try {
      if (action === "focus") {
        await invoke("focus_managed_window", { id });
      } else if (action === "toggle-hide") {
        await invoke("toggle_window_hidden", { id, hidden: !win.hiddenToBubble });
        await refreshManaged();
      } else if (action === "ghost") {
        await invoke("set_window_click_through", { id, enabled: !win.clickThrough });
        await refreshManaged();
      } else if (action === "snap-shot") {
        const shot = await invoke<ScreenshotRecord>("capture_window_screenshot", { id });
        await refreshScreenshots();
        showToast(`Captured ${shot.fileName} (${shot.width}×${shot.height})`);
      } else if (action === "detach") {
        await invoke("untrack_or_close_window", { id, closeApp: false });
        await Promise.all([refreshManaged(), refreshOpenDesktop()]);
        showToast(`Detached "${win.title}" (app kept running)`);
      } else if (action === "close") {
        await invoke("untrack_or_close_window", { id, closeApp: true });
        await Promise.all([refreshManaged(), refreshOpenDesktop()]);
      }
    } catch (err) {
      showToast(String(err), true);
    }
  });

  managedListEl.addEventListener("change", async (e) => {
    const input = e.target as HTMLInputElement;
    if (input.dataset.action !== "opacity") return;
    const card = input.closest<HTMLElement>(".win-card");
    if (!card) return;
    try {
      await invoke("set_window_opacity", { id: card.dataset.id!, opacity: Number(input.value) });
      await refreshManaged();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  // Launcher events
  const searchEl = document.getElementById("launch-search") as HTMLInputElement;
  searchEl.addEventListener("input", () => {
    searchQuery = searchEl.value;
    renderLauncher();
  });

  launcherCatsEl.addEventListener("click", (e) => {
    const chip = (e.target as HTMLElement).closest<HTMLButtonElement>("[data-cat]");
    if (!chip) return;
    selectedCategory = chip.dataset.cat!;
    renderLauncher();
  });

  const customForm = document.getElementById("custom-form") as HTMLFormElement;
  document.getElementById("btn-toggle-custom")?.addEventListener("click", () => {
    customForm.classList.toggle("hidden");
  });

  customForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const name = (document.getElementById("custom-name") as HTMLInputElement).value;
    const kind = (document.getElementById("custom-kind") as HTMLSelectElement)
      .value as LaunchTargetKind;
    const target = (document.getElementById("custom-target") as HTMLInputElement).value;
    const defaultPriority = (document.getElementById("custom-priority") as HTMLSelectElement)
      .value as PriorityTier;

    try {
      await invoke("add_custom_launcher_item", {
        req: { name, kind, target, defaultPriority },
      });
      customForm.reset();
      customForm.classList.add("hidden");
      await refreshLauncher();
      showToast(`Pinned "${name}" to Launcher`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  launcherListEl.addEventListener("click", async (e) => {
    const target = e.target as HTMLElement;
    const removeBtn = target.closest<HTMLButtonElement>("[data-remove-custom]");
    if (removeBtn) {
      try {
        await invoke("remove_custom_launcher_item", { id: removeBtn.dataset.removeCustom! });
        await refreshLauncher();
      } catch (err) {
        showToast(String(err), true);
      }
      return;
    }

    const launchBtn = target.closest<HTMLButtonElement>("[data-launch]");
    if (!launchBtn) return;
    const item = launcherItems.find((i) => i.id === launchBtn.dataset.launch);
    if (!item) return;

    launchBtn.disabled = true;
    launchBtn.textContent = "...";
    try {
      await invoke("launch_item", { item });
      await refreshManaged();
      showToast(`Opened ${item.name} in separate floating window`);
    } catch (err) {
      showToast(String(err), true);
    } finally {
      launchBtn.disabled = false;
      launchBtn.textContent = "Open";
    }
  });

  // Screenshots gallery
  document.getElementById("btn-open-shots-dir")?.addEventListener("click", async () => {
    try {
      await invoke("open_screenshots_folder");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  shotsListEl.addEventListener("click", async (e) => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>("[data-pin-shot]");
    if (!btn) return;
    const shot = screenshots.find((s) => s.id === btn.dataset.pinShot);
    if (!shot) return;
    try {
      await invoke("pin_screenshot_window", {
        req: {
          filePath: shot.filePath,
          title: shot.windowTitle,
          width: shot.width,
          height: shot.height,
        },
      });
      await refreshManaged();
      showToast(`Pinned screenshot of ${shot.windowTitle}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && isExpanded) {
      if (!quitConfirmEl.classList.contains("hidden")) {
        quitConfirmEl.classList.add("hidden");
      } else {
        void setExpanded(false);
      }
    }
  });
}

async function init() {
  bindEvents();
  applyHubModeVisual(false);

  await listen("floatdeck://state-updated", () => {
    void refreshManaged();
    if (isExpanded) void refreshOpenDesktop();
  });

  await listen("floatdeck://launcher-updated", () => {
    void refreshLauncher();
  });

  await listen("floatdeck://screenshots-updated", () => {
    void refreshScreenshots();
  });

  await listen("floatdeck://tab-icons-updated", () => {
    void refreshTabIcons();
  });

  await listen<ScreenshotRecord>("floatdeck://screenshot-taken", (event) => {
    void refreshScreenshots();
    showToast(`Captured ${event.payload.windowTitle}`);
  });

  await listen<string>("floatdeck://toast", (event) => {
    showToast(event.payload);
  });

  await listen<HubTab>("floatdeck://open-tab", (event) => {
    switchTab(event.payload);
  });

  await listen<boolean>("floatdeck://hub-mode", (event) => {
    applyHubModeVisual(event.payload);
    if (event.payload) {
      void Promise.all([
        refreshManaged(),
        refreshOpenDesktop(),
        refreshLauncher(),
        refreshScreenshots(),
        refreshTabIcons(),
      ]);
    }
  });

  await Promise.all([refreshAppInfo(), refreshManaged(), refreshTabIcons()]);
}

void init();
