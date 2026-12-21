// The window itself: pages, the Tinytosh on the left and the screen gallery.
const { invoke } = window.__TAURI__.core;

const LIVE_INTERVAL_MS = 33;
const GALLERY_INTERVAL_MS = 700;
const DRAFT_DELAY_MS = 120;       // after the last change, so dragging a slider stays smooth
const GALLERY_BATCH = 4;          // the device answers a few pictures at a time
const VISUALIZER = "15";
const GAME = "16";
const FPS_STATUS_INTERVAL_MS = 2000;
const HISTORY = 60;               // usage graphs, one sample a second

const $ = id => document.getElementById(id);
const items = () => [...document.querySelectorAll(".sortable-item")];
const itemFor = id => document.querySelector(`.sortable-item[data-id="${id}"]`);
const nameOf = id => itemFor(id)?.querySelector(".item-name").innerText;

let page = "home";
let selected = null;              // screen whose options are open
let liveId = null;
let liveFrame = null;
let seenRevision = 0;
let previews = {};
let galleryNext = 0;
let drafting = false;             // there are unsaved changes, so previews differ from the live screen
let draftTimer = null;
let settings = null;              // { json, save } from main.js

// ---- Pictures ----

// The OLED's own layout: 8 rows of 128 bytes, each byte is a column of 8 pixels
function paint(canvas, picture) {
  const context = canvas.getContext("2d");
  const image = context.createImageData(128, 64);
  const bytes = picture ? atob(picture) : "";
  for (let y = 0; y < 64; y++) for (let x = 0; x < 128; x++) {
    const on = bytes.charCodeAt(x + (y >> 3) * 128) >> (y & 7) & 1;
    image.data.set(on ? [205, 238, 255, 255] : [3, 5, 9, 255], (y * 128 + x) * 4);
  }
  context.putImageData(image, 0, 0);
}

const previewing = () => page === "screens" && selected !== null && (drafting || selected !== liveId);

function renderStage() {
  paint($("oled"), previewing() ? previews[selected] : liveFrame);
  const connected = document.body.classList.contains("connected");
  $("stage-mode").innerText = !connected ? "Not connected" : previewing() ? "Preview" : "On Tinytosh now";
  $("stage-name").innerText = !connected ? "Plug Tinytosh into USB" : nameOf(previewing() ? selected : liveId) || "Starting";
  $("show-screen").classList.toggle("away", !connected || !previewing());
  $("oled").setAttribute("aria-label", $("stage-mode").innerText + ": " + $("stage-name").innerText);
  items().forEach(i => i.classList.toggle("live", connected && i.dataset.id === liveId));
}

async function pollScreen() {
  if (document.hidden) return;
  const screen = await invoke("get_screen", { seen: seenRevision }).catch(() => null);
  if (!screen) return;
  const id = screen.id === null ? null : String(screen.id);
  const changed = id !== liveId || screen.frame || Object.keys(screen.previews).length;
  if (!changed) return;
  liveId = id;
  seenRevision = screen.revision;
  if (screen.frame) liveFrame = screen.frame;
  for (const [key, picture] of Object.entries(screen.previews)) {
    previews[key] = picture;
    const thumb = itemFor(key)?.querySelector("canvas");
    if (thumb) paint(thumb, picture);
  }
  renderStage();
}

function requestPreviews() {
  if (document.hidden || page !== "screens" || !document.body.classList.contains("connected")) return;
  if (selected !== null) {
    if (selected !== VISUALIZER) invoke("request_previews", { ids: [Number(selected)] }).catch(() => {});
    return;
  }
  const ids = items().map(i => Number(i.dataset.id));
  const batch = Array.from({ length: GALLERY_BATCH }, (_, i) => ids[(galleryNext + i) % ids.length]);
  galleryNext = (galleryNext + GALLERY_BATCH) % ids.length;
  invoke("request_previews", { ids: batch }).catch(() => {});
}

// The visualizer moves, so its preview is asked for often enough to look alive
function requestVisualizer() {
  if (!document.hidden && previewing() && selected === VISUALIZER) invoke("request_previews", { ids: [15] }).catch(() => {});
}

export function setConnected(connected) {
  if (document.body.classList.contains("connected") === connected) return;
  document.body.classList.toggle("connected", connected);
  if (!connected) { liveId = null; liveFrame = null; previews = {}; document.querySelectorAll(".thumb").forEach(c => paint(c)); }
  renderStage();
}

export function showCycling(on) {
  $("lock-btn").setAttribute("aria-pressed", String(!on));
  $("lock-btn").querySelector("span").innerText = on ? "Hold screen" : "Holding";
}

// ---- Pages ----

export function showPage(next) {
  page = next;
  document.body.dataset.page = page;
  document.querySelectorAll("[data-goto]").forEach(b => {
    if (b.dataset.goto === page) b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
  });
  openScreen(null);
}

function openScreen(id) {
  selected = id;
  document.body.classList.toggle("editing", id !== null);
  document.querySelectorAll("#dynamic-panels-container > .panel").forEach(p => p.classList.toggle("current", p.id === "panel-" + id));
  document.querySelector("main").scrollTop = 0;
  renderStage();
  requestPreviews();
  refreshFpsStatus();
}

export function refreshSwitches() {
  items().forEach(i => i.querySelector(".switch").setAttribute("aria-checked", String($(i.dataset.target).checked)));
}

function initGallery(onReorder) {
  const list = $("sortable-list");
  items().forEach(i => paint(i.querySelector("canvas")));

  list.addEventListener("click", e => {
    const item = e.target.closest(".sortable-item");
    if (!item || e.target.closest(".move-btn")) return;
    if (e.target.closest(".switch")) $(item.dataset.target).click();
    else if (e.target.closest(".edit-screen")) openScreen(item.dataset.id);
    else if (e.target.closest(".open-screen")) invoke("show_screen", { id: Number(item.dataset.id) }).catch(() => {});
  });

  let dragged = null;
  list.addEventListener("dragstart", e => {
    dragged = e.target.closest(".sortable-item");
    dragged.classList.add("dragging");
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", dragged.dataset.id);
  });
  list.addEventListener("dragover", e => {
    const over = e.target.closest(".sortable-item");
    if (!dragged) return;
    e.preventDefault();
    if (!over || over === dragged || over.classList.contains("disabled")) return;
    const all = items();
    list.insertBefore(dragged, all.indexOf(dragged) < all.indexOf(over) ? over.nextSibling : over);
  });
  list.addEventListener("drop", e => e.preventDefault());
  list.addEventListener("dragend", () => {
    dragged?.classList.remove("dragging");
    dragged = null;
    onReorder();
  });
}

// ---- Usage graphs ----

const history = { cpu: [], ram: [], net: [] };

function drawLine(id, samples, max) {
  const points = samples.map((v, i) => `${(HISTORY - samples.length + i) / (HISTORY - 1) * 100},${30 - Math.min(v / max, 1) * 28}`);
  if (points.length < 2) return;
  $(id + "-line").setAttribute("points", points.join(" "));
  $(id + "-area").setAttribute("points", `${points[0].split(",")[0]},30 ${points.join(" ")} 100,30`);
}

export function pushStats(data) {
  const add = (key, value) => {
    if (typeof value !== "number") return;
    history[key].push(value);
    if (history[key].length > HISTORY) history[key].shift();
  };
  add("cpu", data.cpu_percent);
  add("ram", data.mem_percent);
  add("net", data.net_down_kb);
  drawLine("cpu", history.cpu, 100);
  drawLine("ram", history.ram, 100);
  drawLine("net", history.net, Math.max(100, ...history.net));
  $("game-name").innerText = data.game || "No game";
  $("game-fps").innerText = data.fps || "--";
  if (typeof data.disk_percent === "number") $("disk-fill").style.width = Math.min(data.disk_percent, 100) + "%";
}

// The device draws unsaved settings too, but only for the previews
async function sendDraft() {
  if (!document.body.classList.contains("connected")) return;
  await invoke("set_draft", { jsonPayload: settings.json() }).catch(() => {});
  requestPreviews();
}

// Puts the screen that is being set up on the device, with the changes made to it
async function showSelected() {
  const id = Number(selected);
  if (drafting && !await settings.save()) return;
  invoke("show_screen", { id }).catch(() => {});
}

// ---- Counting frames ----

const FPS_NOTES = {
  denied: "To count frames, Windows needs your permission once. Until then this screen shows the graphics card's load instead.",
  sign_out: "Almost done. Sign out of Windows and in again, then Tinytosh can count frames.",
};

async function refreshFpsStatus() {
  if (document.hidden || selected !== GAME) return;
  const status = await invoke("fps_status").catch(() => "unknown");
  $("fps-permission").classList.toggle("hidden", !(status in FPS_NOTES));
  $("fps-note").innerText = FPS_NOTES[status] || "";
  $("allow-fps").classList.toggle("hidden", status !== "denied");
}

async function allowFps() {
  $("allow-fps").disabled = true;
  const problem = await invoke("allow_fps").then(() => "", String);
  $("allow-fps").disabled = false;
  await refreshFpsStatus();
  if (problem) $("fps-note").innerText = problem + ".";
}

export function showDirty(dirty) {
  $("save-bar").classList.toggle("dirty", dirty);
  drafting = dirty;
  clearTimeout(draftTimer);
  if (dirty) draftTimer = setTimeout(sendDraft, DRAFT_DELAY_MS);
  renderStage();
  if (dirty) $("save-note").innerText = "Unsaved changes";
}

export function initUi(onReorder, settingsForm) {
  settings = settingsForm;
  document.querySelectorAll("[data-goto]").forEach(b => b.addEventListener("click", () => showPage(b.dataset.goto)));
  $("back-to-screens").addEventListener("click", () => openScreen(null));
  $("show-screen").addEventListener("click", showSelected);
  $("allow-fps").addEventListener("click", allowFps);
  initGallery(onReorder);
  showPage("home");
  setInterval(pollScreen, LIVE_INTERVAL_MS);
  setInterval(requestPreviews, GALLERY_INTERVAL_MS);
  setInterval(requestVisualizer, 80);
  setInterval(refreshFpsStatus, FPS_STATUS_INTERVAL_MS);
}
