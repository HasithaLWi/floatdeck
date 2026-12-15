import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

async function init() {
  const win = getCurrentWebviewWindow();
  const titleEl = document.getElementById("shot-title");
  const imgEl = document.getElementById("shot-img") as HTMLImageElement | null;
  const closeBtn = document.getElementById("btn-close");

  closeBtn?.addEventListener("click", () => {
    void win.close();
  });

  try {
    const [title, dataUrl] = await invoke<[string, string]>("get_sticky_payload", {
      label: win.label,
    });
    if (titleEl) titleEl.textContent = `📌 ${title}`;
    if (imgEl) imgEl.src = dataUrl;
  } catch (err) {
    if (titleEl) titleEl.textContent = `Snapshot error: ${String(err)}`;
  }
}

void init();
