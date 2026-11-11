import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";

interface CellView {
  logical: number;
  row: number;
  column: number;
  outputId: number;
  side: boolean;
  width: number;
  height: number;
}

interface PanelView {
  model: string;
  keyCount: number;
  cells: CellView[];
}

interface DeviceInfo {
  path: string;
  vendorId: number;
  productId: number;
  serialNumber: string | null;
  product: string | null;
  model: string;
  usagePage: number;
  usage: number;
}

interface KeyPayload {
  keyId: number;
  logical: number | null;
  pressed: boolean;
  heldMs: number | null;
}

const el = <T extends HTMLElement>(id: string): T => {
  const node = document.getElementById(id);
  if (!node) throw new Error(`missing element #${id}`);
  return node as T;
};

const deviceSelect = el<HTMLSelectElement>("device");
const statusBox = el<HTMLDivElement>("status");
const firmwareBox = el<HTMLSpanElement>("firmware");
const grid = el<HTMLDivElement>("grid");
const strip = el<HTMLDivElement>("strip");
const logBox = el<HTMLDivElement>("log");
const brightness = el<HTMLInputElement>("brightness");
const brightnessValue = el<HTMLOutputElement>("brightnessValue");
const backgroundInput = el<HTMLInputElement>("background");

const connectButton = el<HTMLButtonElement>("connect");
const disconnectButton = el<HTMLButtonElement>("disconnect");
const refreshButton = el<HTMLButtonElement>("refresh");
const testButton = el<HTMLButtonElement>("test");
const clearButton = el<HTMLButtonElement>("clear");
const backgroundButton = el<HTMLButtonElement>("setBackground");
const pickBackgroundButton = el<HTMLButtonElement>("pickBackground");
const wakeButton = el<HTMLButtonElement>("wake");
const sleepButton = el<HTMLButtonElement>("sleep");
const shutdownButton = el<HTMLButtonElement>("shutdown");
const profileSelect = el<HTMLSelectElement>("profile");
const newProfileButton = el<HTMLButtonElement>("newProfile");
const deleteProfileButton = el<HTMLButtonElement>("deleteProfile");
const applyProfileButton = el<HTMLButtonElement>("applyProfile");
const configPathBox = el<HTMLSpanElement>("configPath");
const widgetKeySelect = el<HTMLSelectElement>("widgetKey");
const clockButton = el<HTMLButtonElement>("clock");
const dateButton = el<HTMLButtonElement>("date");
const textWidgetButton = el<HTMLButtonElement>("textWidget");
const clockTick = el<HTMLInputElement>("clockTick");

let connected = false;
const keyNodes = new Map<number, HTMLDivElement>();

function log(message: string): void {
  const line = document.createElement("div");
  line.textContent = `${new Date().toLocaleTimeString()} ${message}`;
  logBox.prepend(line);
  while (logBox.childElementCount > 200) logBox.lastElementChild?.remove();
}

function setConnected(next: boolean): void {
  connected = next;
  statusBox.textContent = next ? "Connected" : "Not connected";
  statusBox.classList.toggle("connected", next);
  connectButton.disabled = next;
  disconnectButton.disabled = !next;
  testButton.disabled = !next;
  clearButton.disabled = !next;
  backgroundButton.disabled = !next;
  brightness.disabled = !next;
  wakeButton.disabled = !next;
  sleepButton.disabled = !next;
  shutdownButton.disabled = !next;
  applyProfileButton.disabled = !next;
  clockButton.disabled = !next;
  dateButton.disabled = !next;
  textWidgetButton.disabled = !next;
  if (!next) {
    firmwareBox.textContent = "";
    for (const node of keyNodes.values()) {
      node.classList.remove("painted", "down");
      node.textContent = "";
    }
  }
}

function renderPanel(panel: PanelView): void {
  grid.replaceChildren();
  strip.replaceChildren();
  keyNodes.clear();
  widgetKeySelect.replaceChildren();

  for (const cell of panel.cells) {
    const node = document.createElement("div");
    node.className = `key${cell.side ? " side" : ""}`;
    node.dataset["logical"] = String(cell.logical);

    const id = document.createElement("span");
    id.className = "id";
    // Show the 1-based number the hardware uses, plus the output id for
    // debugging the wiring.
    id.textContent = `${cell.logical + 1} · id ${cell.outputId}`;
    node.append(id);

    node.addEventListener("click", () => {
      if (!connected) return;
      void pickImageForKey(cell.logical);
    });

    (cell.side ? strip : grid).append(node);
    keyNodes.set(cell.logical, node);

    const option = document.createElement("option");
    option.value = String(cell.logical);
    option.textContent = `${cell.logical + 1} · id ${cell.outputId}`;
    widgetKeySelect.append(option);
  }

  statusBox.textContent = `${panel.model} · ${panel.keyCount} controls`;
}

/** Ask for an image with the native dialog, then paint that control. */
async function pickImageForKey(logical: number): Promise<void> {
  try {
    const picked = await open({
      multiple: false,
      directory: false,
      title: `Image for key ${logical + 1}`,
      filters: [{ name: "Images", extensions: ["jpg", "jpeg", "png", "webp", "bmp", "gif"] }],
    });
    if (!picked || Array.isArray(picked)) return;
    await invoke("set_key_from_file", { logical, path: picked });
    const profile = profileSelect.value;
    if (profile) {
      renderConfig(await invoke<ConfigView>("assign_key", { profile, logical, image: picked }));
    }
    const node = keyNodes.get(logical);
    if (node) {
      node.classList.add("painted");
      node.textContent = String(logical + 1);
      node.append(labelNode(logical));
    }
    log(`key ${logical + 1} painted from ${picked}`);
  } catch (error) {
    log(`paint failed: ${String(error)}`);
  }
}

async function paintTestCard(logical: number): Promise<void> {
  try {
    await invoke("paint_test_card", { logical });
    const node = keyNodes.get(logical);
    if (node) {
      node.classList.add("painted");
      node.textContent = String(logical + 1);
      node.append(labelNode(logical));
    }
    log(`painted key ${logical + 1}`);
  } catch (error) {
    log(`paint failed: ${String(error)}`);
  }
}

function labelNode(logical: number): HTMLSpanElement {
  const id = document.createElement("span");
  id.className = "id";
  id.textContent = `${logical + 1}`;
  return id;
}

async function refreshDevices(): Promise<void> {
  try {
    const devices = await invoke<DeviceInfo[]>("list_devices");
    const vendorOnly = devices.filter((device) => device.usagePage === 0xffa0);
    deviceSelect.replaceChildren();
    for (const device of vendorOnly) {
      const option = document.createElement("option");
      option.value = device.path;
      option.textContent = `${device.model} · ${device.serialNumber ?? "no serial"}`;
      option.dataset["model"] = device.model;
      deviceSelect.append(option);
    }
    if (vendorOnly.length === 0) {
      const option = document.createElement("option");
      option.textContent = "No supported Stream Dock found";
      option.value = "";
      deviceSelect.append(option);
      connectButton.disabled = true;
    }
    log(`${vendorOnly.length} vendor interface(s)`);
  } catch (error) {
    log(`enumeration failed: ${String(error)}`);
  }
}

connectButton.addEventListener("click", () => {
  void (async () => {
    const option = deviceSelect.selectedOptions[0];
    if (!option?.value) return;
    try {
      const panel = await invoke<PanelView>("connect", { path: option.value });
      renderPanel(panel);
      setConnected(true);
      const version = await invoke<string | null>("firmware");
      firmwareBox.textContent = version ? `firmware ${version}` : "firmware unknown";
      log(`connected to ${panel.model}`);
    } catch (error) {
      log(`connect failed: ${String(error)}`);
      setConnected(false);
    }
  })();
});

disconnectButton.addEventListener("click", () => {
  void (async () => {
    try {
      await invoke("disconnect");
      setConnected(false);
      log("disconnected");
    } catch (error) {
      log(`disconnect failed: ${String(error)}`);
    }
  })();
});

refreshButton.addEventListener("click", () => {
  void refreshDevices();
});

brightness.addEventListener("input", () => {
  brightnessValue.textContent = brightness.value;
});

brightness.addEventListener("change", () => {
  void (async () => {
    try {
      await invoke("set_brightness", { percent: Number(brightness.value) });
      log(`brightness ${brightness.value}`);
    } catch (error) {
      log(`brightness failed: ${String(error)}`);
    }
  })();
});

testButton.addEventListener("click", () => {
  void (async () => {
    try {
      const logicals = [...keyNodes.keys()];
      for (const logical of logicals) await paintTestCard(logical);
    } catch (error) {
      log(`test cards failed: ${String(error)}`);
    }
  })();
});

clearButton.addEventListener("click", () => {
  void (async () => {
    try {
      await invoke("clear_all");
      for (const node of keyNodes.values()) {
        node.classList.remove("painted");
        node.textContent = "";
      }
      log("cleared");
    } catch (error) {
      log(`clear failed: ${String(error)}`);
    }
  })();
});

pickBackgroundButton.addEventListener("click", () => {
  void (async () => {
    try {
      const picked = await open({
        multiple: false,
        directory: false,
        title: "Boot background",
        filters: [{ name: "Images", extensions: ["jpg", "jpeg", "png", "webp", "bmp", "gif"] }],
      });
      if (!picked || Array.isArray(picked)) return;
      backgroundInput.value = picked;
    } catch (error) {
      log(`picker failed: ${String(error)}`);
    }
  })();
});

backgroundButton.addEventListener("click", () => {
  const path = backgroundInput.value.trim();
  if (!path) return;
  const confirmed = window.confirm(
    "Replace the boot background?\n\n" +
      "This writes the image into the panel. It cannot be undone from the app, " +
      "and it is only visible at the next power-on. A shape the firmware will " +
      "not render leaves the boot screen blank.",
  );
  if (!confirmed) return;
  void (async () => {
    try {
      const bytes = await invoke<number>("set_boot_logo", {
        path,
        acknowledged: true,
      });
      renderConfig(await invoke<ConfigView>("remember_boot_background", { path }));
      log(`boot background written (${bytes} bytes). Power-cycle to see it.`);
    } catch (error) {
      log(`boot background failed: ${String(error)}`);
    }
  })();
});

wakeButton.addEventListener("click", () => {
  void invoke("wake").then(
    () => log("panel awake"),
    (error) => log(`wake failed: ${String(error)}`),
  );
});

sleepButton.addEventListener("click", () => {
  void invoke("sleep").then(
    () => log("panel asleep"),
    (error) => log(`sleep failed: ${String(error)}`),
  );
});

shutdownButton.addEventListener("click", () => {
  void invoke("shutdown").then(
    () => log("vendor logo restored, panel asleep"),
    (error) => log(`shutdown failed: ${String(error)}`),
  );
});

interface ConfigView {
  active: string | null;
  bootBackground: string | null;
  profiles: string[];
  path: string;
}

function renderConfig(view: ConfigView): void {
  const previous = profileSelect.value;
  profileSelect.replaceChildren();
  for (const name of view.profiles) {
    const option = document.createElement("option");
    option.value = name;
    option.textContent = name;
    profileSelect.append(option);
  }
  const wanted = view.active ?? view.profiles[0] ?? "";
  profileSelect.value = view.profiles.includes(previous) ? previous : wanted;
  configPathBox.textContent = view.path;
  deleteProfileButton.disabled = view.profiles.length <= 1;
  if (view.bootBackground) backgroundInput.value = view.bootBackground;
}

async function refreshConfig(): Promise<void> {
  try {
    renderConfig(await invoke<ConfigView>("read_config"));
  } catch (error) {
    log(`config failed: ${String(error)}`);
  }
}

newProfileButton.addEventListener("click", () => {
  const name = window.prompt("Profile name");
  if (!name) return;
  void invoke<ConfigView>("create_profile", { name }).then(renderConfig, (error) =>
    log(`create profile failed: ${String(error)}`),
  );
});

deleteProfileButton.addEventListener("click", () => {
  const name = profileSelect.value;
  if (!name) return;
  if (!window.confirm(`Delete profile "${name}"?`)) return;
  void invoke<ConfigView>("delete_profile", { name }).then(renderConfig, (error) =>
    log(`delete profile failed: ${String(error)}`),
  );
});

applyProfileButton.addEventListener("click", () => {
  const name = profileSelect.value;
  if (!name) return;
  void invoke<number>("apply_profile", { name }).then(
    (painted) => log(`profile "${name}" applied · ${painted} key(s) painted`),
    (error) => log(`apply failed: ${String(error)}`),
  );
});

function widgetKey(): number | null {
  const value = widgetKeySelect.value;
  return value === "" ? null : Number(value);
}

clockButton.addEventListener("click", () => {
  const logical = widgetKey();
  if (logical === null) return;
  void invoke("paint_clock", { logical }).then(
    () => log(`clock painted on key ${logical + 1}`),
    (error) => log(`clock failed: ${String(error)}`),
  );
});

dateButton.addEventListener("click", () => {
  const logical = widgetKey();
  if (logical === null) return;
  void invoke("paint_date", { logical }).then(
    () => log(`date painted on key ${logical + 1}`),
    (error) => log(`date failed: ${String(error)}`),
  );
});

textWidgetButton.addEventListener("click", () => {
  const logical = widgetKey();
  if (logical === null) return;
  const text = window.prompt("Text (use | to break lines, max 3)");
  if (!text) return;
  const widget = JSON.stringify({
    kind: "text",
    lines: text.split("|").slice(0, 3),
  });
  void invoke("paint_widget", { logical, widgetJson: widget }).then(
    () => log(`text painted on key ${logical + 1}`),
    (error) => log(`text failed: ${String(error)}`),
  );
});

// The clock only changes if something repaints it: the panel has no notion of
// time. Ten seconds keeps it close without hammering the USB.
window.setInterval(() => {
  if (!connected || !clockTick.checked) return;
  const logical = widgetKey();
  if (logical === null) return;
  void invoke("paint_clock", { logical }).catch((error) =>
    log(`clock tick failed: ${String(error)}`),
  );
}, 10_000);

void listen<KeyPayload>("key", ({ payload }) => {
  const logical = payload.logical;
  if (logical === null) return;
  const node = keyNodes.get(logical);
  if (!node) return;
  node.classList.toggle("down", payload.pressed);
  if (payload.pressed) {
    log(`key ${logical + 1} down`);
    // Fire on press: waiting for the release makes a launcher feel laggy.
    // `heldMs` still reaches the UI for long-press rules built on top.
    const profile = profileSelect.value;
    if (profile) {
      void invoke<number>("run_key_actions", { profile, logical })
        .then((steps) => {
          if (steps > 0) log(`key ${logical + 1} ran ${steps} action(s)`);
        })
        .catch((error) => log(`action failed: ${String(error)}`));
    }
  } else if (payload.heldMs !== null) {
    log(`key ${logical + 1} up · held ${payload.heldMs} ms`);
  }
});

void listen("reconnected", () => {
  log("panel reconnected · repaint needed");
});

void listen<string>("disconnected", ({ payload }) => {
  log(`panel lost: ${payload}`);
});

setConnected(false);
void refreshDevices();
void refreshConfig();
