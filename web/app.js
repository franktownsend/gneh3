// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
"use strict";
// The gneh3 dashboard. Plain JavaScript, no build step.
// Text from settings and plugins is always inserted as text, never as HTML.

const $ = (selector, root = document) => root.querySelector(selector);
const SCREEN = { w: 800, h: 480, margin: 14 };
const TEXT_SIZES = [["small", "S"], ["medium", "M"], ["large", "L"]];
const INK_NAMES = new Set(["black", "white", "yellow", "red", "blue", "green", "orange"]);
// A screen's look. "accent" in a plugin's color options means "the screen's highlight color".
const BORDERS = [["line", "Line"], ["double", "Double"], ["dashed", "Dashed"], ["ascii", "ASCII"], ["none", "None"]];
const STYLE_INKS = ["white", "yellow", "red", "green", "blue", "orange"];
const STYLE_DEFAULT = { border: "line", lines: "white", accent: "white" };
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");

// Icons: fixed SVG markup written here, never built from data.
const ICONS = {
  weather: '<path d="M12 2.8v1.6M5.2 5.2l1.1 1.1M2.8 12h1.6M18.8 5.2l-1.1 1.1"/><path d="M8.3 12.4a3.9 3.9 0 0 1 7.2-2.9"/><path d="M8.2 20.6h8.6a3.4 3.4 0 0 0 .5-6.8 4.9 4.9 0 0 0-9.4 1.1 2.9 2.9 0 0 0 .3 5.7z"/>',
  markets: '<path d="M3.5 3.5v17h17"/><path d="m7.5 14.5 3.5-4 3 2.5 5.5-6.5"/><path d="M15.5 6.5h4v4"/>',
  photo: '<rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="9" cy="9.5" r="1.8"/><path d="m21 15.5-4.8-4.8L6.5 20"/>',
  date: '<rect x="3.5" y="5" width="17" height="15.5" rx="3"/><path d="M8 3v4M16 3v4M3.5 10h17"/><path d="M8 14h2.5M13.5 14H16M8 17h2.5"/>',
  note: '<path d="M5 6h14M5 10h14M5 14h10M5 18h6"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  puzzle: '<path d="M9.5 4.5a2.5 2.5 0 0 1 5 0V6h4v4h-1.5a2.5 2.5 0 0 0 0 5H18.5v4h-4v-1.5a2.5 2.5 0 0 0-5 0V19h-4v-4H7a2.5 2.5 0 0 0 0-5H5.5V6h4z"/>',
  "split-row": '<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M12 4v16"/>',
  "split-column": '<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M3 12h18"/>',
  left: '<path d="M19 12H5M11 6l-6 6 6 6"/>',
  right: '<path d="M5 12h14M13 6l6 6-6 6"/>',
  up: '<path d="M12 19V5M6 11l6-6 6 6"/>',
  down: '<path d="M12 5v14M6 13l6 6 6-6"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  refresh: '<path d="M20 11.5A8 8 0 1 1 17.6 6"/><path d="M20 4v5h-5"/>',
  send: '<path d="M4 12.5 20 4l-5.5 16-3.2-6.8z"/><path d="m11.3 13.2 4.2-4.2"/>',
  screen: '<rect x="2.5" y="4.5" width="19" height="13" rx="2.5"/><path d="M9 20.5h6"/>',
  pointer: '<path d="M5.5 3.5 19 10l-6 1.8-2.3 6.2z"/>',
};

let config = null;       // the working copy being edited
let savedJSON = "";      // what the Pi has, to spot unsaved changes
let plugins = {};        // plugin id -> info
let pluginList = [];
let pluginProblems = [];
let panels = [];
let limits = { depth: 6, widgets: 12 };
let status = {};
let screenId = null;
let selected = null;     // id of the selected widget
let view = recall("gneh3-view", "preview");
let live = recall("gneh3-live", "0") === "1";
let hasPreview = false;
let previewTimer = null;
let previewSeq = 0;
let statusTimer = null;
let software = null;     // from /api/update: this version, whether updating from here works, progress
let release = null;      // the latest release, after "Check for updates"
let checking = false;
let updateTimer = null;  // set while waiting for the Pi to finish an update

// ---------- small helpers ----------

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === false || value === null || value === undefined) continue;
    if (key === "class") node.className = value;
    else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value === true ? "" : value);
  }
  for (const child of children.flat(Infinity)) {
    if (child !== null && child !== undefined && child !== false) {
      node.append(child instanceof Node ? child : String(child));
    }
  }
  return node;
}

function icon(name) {
  const span = document.createElement("span");
  span.className = "icon";
  span.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name] || ICONS.puzzle}</svg>`;
  return span;
}

function recall(key, fallback) {
  try { return localStorage.getItem(key) ?? fallback; } catch { return fallback; }
}

function remember(key, value) {
  try { localStorage.setItem(key, value); } catch { /* private mode: fine */ }
}

async function api(path, body) {
  const options = body === undefined ? {} : {
    method: "POST",
    // The secret handshake. Not secret, but other websites can't do it without asking first.
    headers: { "Content-Type": "application/json", "X-Gneh3": "1" },
    body: JSON.stringify(body),
  };
  const response = await fetch(path, options);
  const data = await response.json().catch(() => ({}));
  if (!response.ok) {
    const error = new Error(data.error || response.statusText);
    error.status = response.status;
    error.data = data;
    throw error;
  }
  return data;
}

function toast(message) {
  const box = $("#toast");
  box.textContent = message;
  box.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { box.hidden = true; }, 4500);
}

function transition(update) {
  if (!document.startViewTransition || reduceMotion.matches) return update();
  document.startViewTransition(update);
}

function newId() {
  return [...crypto.getRandomValues(new Uint8Array(3))].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function clock(seconds) {
  return new Date(seconds * 1000).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" });
}

function confirmAction(text, okLabel, danger = true) {
  const dialog = $("#confirm");
  $("#confirm-text").textContent = text;
  $("#confirm-ok").textContent = okLabel;
  $("#confirm-ok").className = danger ? "btn danger solid" : "btn primary";
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "ok"), { once: true });
  });
}

// ---------- the layout tree ----------
// A split: {split: "row" | "column", sizes: [...], children: [...]}  ("row" = side by side)
// A widget: {id, plugin, text, settings}

function widget(plugin = "", text = "medium", settings = {}) {
  return { id: newId(), plugin, text, settings };
}

function screen() {
  return config.screens.find((s) => s.id === screenId) || config.screens[0];
}

function walk(node, visit, parent = null, index = 0, depth = 0) {
  visit(node, parent, index, depth);
  if (node.split) node.children.forEach((child, i) => walk(child, visit, node, i, depth + 1));
}

function locate(target) {
  let hit = null;
  walk(screen().layout, (node, parent, index, depth) => {
    if (node === target || (!node.split && node.id === target)) hit = { node, parent, index, depth };
  });
  return hit;
}

function countWidgets(node) {
  let count = 0;
  walk(node, (n) => { if (!n.split) count += 1; });
  return count;
}

function replaceNode(old, replacement) {
  const hit = locate(old);
  if (!hit.parent) screen().layout = replacement;
  else hit.parent.children[hit.index] = replacement;
}

function splitWidget(id, direction) {
  const hit = locate(id);
  if (countWidgets(screen().layout) >= limits.widgets) {
    return toast(`A screen can hold at most ${limits.widgets} widgets.`);
  }
  const fresh = widget("", hit.node.text);
  const parent = hit.parent;
  if (parent && parent.split === direction) {
    const half = Math.max(0.1, parent.sizes[hit.index] / 2);
    parent.sizes[hit.index] = half;
    parent.children.splice(hit.index + 1, 0, fresh);
    parent.sizes.splice(hit.index + 1, 0, half);
  } else {
    if (hit.depth + 1 > limits.depth) return toast("That part can't be split any further.");
    replaceNode(hit.node, { split: direction, sizes: [1, 1], children: [hit.node, fresh] });
  }
  selected = fresh.id;
  changed();
}

function removeWidget(id) {
  const hit = locate(id);
  if (!hit.parent) {  // the only widget: just empty it
    hit.node.plugin = "";
    hit.node.settings = {};
    return changed();
  }
  const parent = hit.parent;
  parent.children.splice(hit.index, 1);
  parent.sizes.splice(hit.index, 1);
  if (parent.children.length === 1) {
    const only = parent.children[0];
    const outer = locate(parent);
    if (outer.parent && only.split && only.split === outer.parent.split) {
      // Same direction as the level above: merge the parts into it.
      const share = outer.parent.sizes[outer.index];
      const total = only.sizes.reduce((a, b) => a + b, 0);
      outer.parent.children.splice(outer.index, 1, ...only.children);
      outer.parent.sizes.splice(outer.index, 1, ...only.sizes.map((s) => Math.max(0.1, (s / total) * share)));
    } else {
      replaceNode(parent, only);
    }
  }
  selected = null;
  changed();
}

function moveWidget(id, step) {
  const hit = locate(id);
  const parent = hit.parent;
  const to = hit.index + step;
  if (!parent || to < 0 || to >= parent.children.length) return;
  [parent.children[hit.index], parent.children[to]] = [parent.children[to], parent.children[hit.index]];
  [parent.sizes[hit.index], parent.sizes[to]] = [parent.sizes[to], parent.sizes[hit.index]];
  changed();
}

// Same math as Rect::split in src/render.rs, so the sizes shown match the screen.
function splitBox(box, direction, weights) {
  const length = direction === "row" ? box.w : box.h;
  const total = weights.reduce((a, b) => a + b, 0) || 1;
  const boxes = [];
  let start = 0;
  let used = 0;
  weights.forEach((weight, i) => {
    used += weight;
    const end = i === weights.length - 1 ? length : Math.round((length * used) / total);
    boxes.push(direction === "row" ? { w: end - start, h: box.h } : { w: box.w, h: end - start });
    start = end;
  });
  return boxes;
}

function widgetSizes() {
  const sizes = new Map();
  const visit = (node, box) => {
    if (node.split) splitBox(box, node.split, node.sizes).forEach((part, i) => visit(node.children[i], part));
    else sizes.set(node.id, box);
  };
  visit(screen().layout, { w: SCREEN.w - 2 * SCREEN.margin, h: SCREEN.h - 2 * SCREEN.margin });
  return sizes;
}

// ---------- drawing the page ----------

function renderAll() {
  renderTabs();
  renderLayout();
  renderInspector();
  renderDirty();
}

function renderTabs() {
  const current = screen().id;
  $("#tabs").replaceChildren(
    ...config.screens.map((s) => el("button", {
      type: "button", class: "tab", role: "tab", "aria-selected": String(s.id === current),
      title: s.enabled ? "In rotation" : "Not in rotation",
      onclick: () => switchScreen(s.id),
    },
    el("span", { class: `dot${s.enabled ? " on" : ""}` }),
    s.name || s.id,
    status.current === s.id ? el("span", { title: "On the e-paper now" }, icon("screen")) : null)),
    el("button", {
      type: "button", class: "tab add", popovertarget: "templates", title: "New screen", "aria-label": "New screen",
    }, icon("plus")),
  );
}

function switchScreen(id) {
  if (id === screen().id) return;
  transition(() => {
    screenId = id;
    selected = null;
    renderAll();
  });
  schedulePreview(0);
}

function renderLayout() {
  const sizes = widgetSizes();
  $("#layout").replaceChildren(nodeElement(screen().layout, sizes));
  $("#screen").classList.toggle("show-layout", view === "layout" || !hasPreview);
  for (const button of document.querySelectorAll("#view button")) {
    button.setAttribute("aria-pressed", String(button.dataset.view === view));
  }
}

function nodeElement(node, sizes) {
  if (node.split) {
    const wrap = el("div", { class: `split ${node.split}` });
    node.children.forEach((child, i) => {
      if (i) wrap.append(divider(node, i - 1, wrap));
      const part = nodeElement(child, sizes);
      part.style.flex = `${node.sizes[i]} 1 0`;
      wrap.append(part);
    });
    return wrap;
  }
  const info = plugins[node.plugin];
  const box = sizes.get(node.id);
  const name = !node.plugin ? "Empty" : info ? info.name : `${node.plugin} (missing)`;
  const classes = ["leaf"];
  if (node.id === selected) classes.push("selected");
  if (node.plugin && !info) classes.push("missing");
  return el("button", {
    type: "button", class: classes.join(" "), "aria-pressed": String(node.id === selected),
    "aria-label": `${name}, ${box.w} by ${box.h} pixels`,
    onclick: (event) => { event.stopPropagation(); select(node.id); },
  },
  el("span", { class: "ring" }),
  el("span", { class: "chip" }, icon(node.plugin || "plus"), name),
  el("span", { class: "info" }, icon(node.plugin || "plus"), el("strong", {}, name), el("small", {}, `${box.w}×${box.h}`)));
}

function divider(node, i, wrap) {
  const bar = el("div", { class: "divider", title: "Drag to resize" });
  bar.addEventListener("pointerdown", (down) => {
    down.preventDefault();
    down.stopPropagation();
    bar.setPointerCapture(down.pointerId);
    bar.classList.add("dragging");
    const across = node.split === "row";
    const rect = wrap.getBoundingClientRect();
    const length = across ? rect.width : rect.height;
    const total = node.sizes.reduce((a, b) => a + b, 0);
    const begin = across ? down.clientX : down.clientY;
    const pair = node.sizes[i] + node.sizes[i + 1];
    const first = node.sizes[i];
    const smallest = Math.min(Math.max(0.1, total * 0.06), pair / 2);
    const parts = [...wrap.children].filter((c) => !c.classList.contains("divider"));
    const move = (event) => {
      const delta = (((across ? event.clientX : event.clientY) - begin) / length) * total;
      const a = Math.round(Math.min(Math.max(first + delta, smallest), pair - smallest) * 100) / 100;
      node.sizes[i] = a;
      node.sizes[i + 1] = Math.round((pair - a) * 100) / 100;
      parts[i].style.flex = `${node.sizes[i]} 1 0`;
      parts[i + 1].style.flex = `${node.sizes[i + 1]} 1 0`;
    };
    const up = () => {
      bar.removeEventListener("pointermove", move);
      bar.removeEventListener("pointerup", up);
      bar.removeEventListener("pointercancel", up);
      changed();
    };
    bar.addEventListener("pointermove", move);
    bar.addEventListener("pointerup", up);
    bar.addEventListener("pointercancel", up);
  });
  return bar;
}

function select(id) {
  const fresh = selected !== id;
  selected = id;
  renderLayout();
  renderInspector();
  // The page never scrolls, only the settings panel: start a newly chosen widget's settings at the top.
  if (fresh) $("#inspector").scrollTop = 0;
}

function deselect() {
  if (!selected) return;
  selected = null;
  renderLayout();
  renderInspector();
}

// ---------- the settings panel ----------

function renderInspector() {
  const panel = $("#inspector");
  const hit = selected ? locate(selected) : null;
  if (selected && !hit) selected = null;
  panel.replaceChildren(...(hit ? widgetPanel(hit) : screenPanel()).filter(Boolean));
  paintStyle();
}

function field(id, label, control, help) {
  return el("div", { class: "field" },
    el("label", { class: "label", for: id }, label), control,
    help ? el("p", { class: "help" }, help) : null);
}

function toggle(id, label, checked, onChange) {
  const input = el("input", { type: "checkbox", id });
  input.checked = checked;
  input.addEventListener("change", () => onChange(input.checked));
  return el("label", { class: "switch", for: id }, input, el("span", { class: "track" }), el("span", {}, label));
}

function segmented(options, current, onPick, label) {
  const group = el("div", { class: "seg full", role: "group", "aria-label": label });
  for (const [value, text] of options) {
    const button = el("button", { type: "button", "aria-pressed": String(value === current) }, text);
    button.addEventListener("click", () => {
      for (const b of group.children) b.setAttribute("aria-pressed", String(b === button));
      onPick(value);
    });
    group.append(button);
  }
  return group;
}

function swatches(options, current, onPick, label) {
  const colors = panelColors();
  const group = el("div", { class: "swatches", role: "radiogroup", "aria-label": label });
  for (const option of options) {
    const follows = option === "accent";
    const missing = !follows && colors.length && !colors.includes(option);
    const swatch = el("button", {
      type: "button", class: `swatch${missing ? " unavailable" : ""}`, "data-color": option, role: "radio",
      "aria-checked": String(option === String(current)), "aria-label": follows ? "highlight color" : option,
      title: follows ? "The screen's highlight color"
        : missing ? `${option}: this screen has no ${option} ink, so it shows as ${option === "orange" ? "red" : "white"}` : option,
    });
    swatch.addEventListener("click", () => {
      for (const s of group.children) s.setAttribute("aria-checked", String(s === swatch));
      onPick(option);
    });
    group.append(swatch);
  }
  return group;
}

function borderPicker(style, onPick) {
  const group = el("div", { class: "border-pick", role: "radiogroup", "aria-label": "Border" });
  for (const [value, text] of BORDERS) {
    const option = el("button", {
      type: "button", class: "border-opt", role: "radio", "aria-checked": String(value === style.border), "data-border": value,
    }, el("span", { class: "demo", "aria-hidden": "true" }, value === "ascii" ? ["+--+", "|  |", "+--+"].join("\n") : ""),
    el("span", {}, text));
    option.addEventListener("click", () => {
      for (const o of group.children) o.setAttribute("aria-checked", String(o === option));
      onPick(value);
    });
    group.append(option);
  }
  return group;
}

function styleSection(s) {
  if (!s.style) s.style = { ...STYLE_DEFAULT };
  const style = s.style;
  const store = (key) => (value) => {
    style[key] = value;
    paintStyle();
    renderDirty();
    schedulePreview(300);
  };
  return el("section", { class: "group" }, el("h3", {}, "Style"),
    el("div", { class: "field" }, el("span", { class: "label" }, "Border"), borderPicker(style, store("border"))),
    el("div", { class: "field" }, el("span", { class: "label" }, "Line color"), swatches(STYLE_INKS, style.lines, store("lines"), "Line color")),
    el("div", { class: "field" }, el("span", { class: "label" }, "Highlight color"),
      swatches(STYLE_INKS, style.accent, store("accent"), "Highlight color"),
      el("p", { class: "help" }, "Big numbers, names and titles. White keeps the screen black and white; photos and market changes keep their colors.")));
}

const ACCENT_INK = { white: "#16150f", yellow: "#1c1600", orange: "#1f1100", red: "#fff", green: "#fff", blue: "#fff" };

function paintStyle() {
  // The dashboard's highlight, and the border previews, follow the screen's colors.
  const style = screen().style || STYLE_DEFAULT;
  const root = document.documentElement.style;
  root.setProperty("--screen-line", `var(--ink-${style.lines})`);
  root.setProperty("--screen-accent", `var(--ink-${style.accent})`);
  root.setProperty("--accent", `var(--ink-${style.accent})`);
  root.setProperty("--accent-ink", ACCENT_INK[style.accent] || ACCENT_INK.white);
}

function screenPanel() {
  const s = screen();
  const name = el("input", { class: "title-input", id: "screen-name", maxlength: 40, autocomplete: "off", "aria-label": "Screen name" });
  name.value = s.name;
  name.addEventListener("input", () => { s.name = name.value; renderTabs(); renderDirty(); });
  const model = el("select", { id: "panel" }, panels.map((p) => el("option", { value: p.key }, p.name)));
  model.value = config.panel;
  model.addEventListener("change", () => { config.panel = model.value; changed(); });
  return [
    el("div", { class: "panel-head" }, el("div", {}, el("p", { class: "eyebrow" }, "Screen"), name)),
    el("section", { class: "group" },
      el("div", { class: "tip" }, icon("pointer"),
        el("p", {}, "Tap any part of the screen to choose what it shows. Drag the lines between parts to resize them."))),
    styleSection(s),
    el("section", { class: "group" }, el("h3", {}, "Rotation"),
      toggle("screen-enabled", "Show this screen in turn", s.enabled, (on) => { s.enabled = on; renderTabs(); renderDirty(); }),
      el("p", { class: "help" }, "Screens take turns, one per update: every hour from 6am to 10pm.")),
    el("section", { class: "group" }, el("h3", {}, "Display"),
      field("panel", "Screen model", model, "Colors in the preview are approximate. Real e-paper is softer.")),
    pluginProblems.length ? el("section", { class: "group alert" }, el("h3", {}, "Plugins that didn't load"),
      el("ul", {}, pluginProblems.map((p) => el("li", {}, `${p.plugin}: ${p.error}`)))) : null,
    softwareSection(),
    el("section", { class: "group" },
      el("button", { type: "button", class: "btn danger", disabled: config.screens.length < 2, onclick: deleteScreen },
        icon("trash"), "Delete this screen")),
  ];
}

function widgetPanel(hit) {
  const node = hit.node;
  const info = plugins[node.plugin];
  const box = widgetSizes().get(node.id);
  const parent = hit.parent;
  const across = parent?.split === "row";
  const title = info ? info.name : node.plugin ? `${node.plugin} (missing)` : "Empty";
  const cards = el("div", { class: "plugin-grid", role: "radiogroup", "aria-label": "What this part shows" },
    pluginList.map((p) => pluginCard(node, p)),
    node.plugin && !info ? pluginCard(node, { id: node.plugin, name: node.plugin, missing: true }) : null,
    pluginCard(node, { id: "", name: "Empty" }));
  // The tiles only have room for names, so the chosen one's description sits below them, in full.
  const about = info ? info.description : node.plugin ? "This plugin isn't installed." : "Leave this part blank.";
  return [
    el("div", { class: "panel-head" },
      el("span", { class: "head-icon" }, icon(node.plugin || "plus")),
      el("div", {}, el("p", { class: "eyebrow" }, `Widget · ${box.w}×${box.h}`), el("h2", {}, title)),
      el("button", { type: "button", class: "btn ghost icon-btn", "aria-label": "Close", title: "Close (Esc)", onclick: deselect }, icon("x"))),
    el("section", { class: "group" }, el("h3", {}, "Shows"), cards, about ? el("p", { class: "help" }, about) : null),
    el("section", { class: "group" }, el("h3", {}, "Text size"),
      segmented(TEXT_SIZES, node.text, (size) => { node.text = size; renderDirty(); schedulePreview(); }, "Text size"),
      el("p", { class: "help" }, "Bigger text shows less. Each widget fits what it can.")),
    info && info.settings.length ? el("section", { class: "group" }, el("h3", {}, "Settings"),
      info.settings.map((setting) => settingField(node, setting))) : null,
    el("section", { class: "group" }, el("h3", {}, "Arrange"),
      el("div", { class: "arrange" },
        action("split-row", "Split side by side", () => splitWidget(node.id, "row")),
        action("split-column", "Split top / bottom", () => splitWidget(node.id, "column")),
        action(across ? "left" : "up", across ? "Move left" : "Move up", () => moveWidget(node.id, -1), !parent || hit.index === 0),
        action(across ? "right" : "down", across ? "Move right" : "Move down", () => moveWidget(node.id, 1),
          !parent || hit.index === parent.children.length - 1),
        action("trash", parent ? "Remove" : "Clear", () => removeWidget(node.id), false, "danger wide"))),
  ];
}

function action(name, text, onClick, disabled = false, extra = "") {
  // Only the remove button keeps its words; the rest are icons, named in their tooltips.
  const words = extra.includes("danger");
  return el("button", {
    type: "button", class: `btn ${extra}`.trim(), disabled, onclick: onClick, title: text, "aria-label": text,
  }, icon(name), words ? text : null);
}

function pluginCard(node, p) {
  const chosen = node.plugin === p.id;
  return el("button", {
    type: "button", class: `plugin-card${p.missing ? " missing" : ""}`, role: "radio", "aria-checked": String(chosen),
    title: p.description || p.name, onclick: () => choosePlugin(node, p.id),
  },
  icon(p.id || "plus"),
  el("span", { class: "name" }, p.name, p.source === "yours" ? el("em", {}, "yours") : null));
}

function choosePlugin(node, id) {
  if (node.plugin === id) return;
  const keys = new Set((plugins[id]?.settings || []).map((s) => s.key));
  node.plugin = id;
  node.settings = Object.fromEntries(Object.entries(node.settings).filter(([key]) => keys.has(key)));
  changed();
}

function panelColors() {
  return panels.find((p) => p.key === config.panel)?.colors || [];
}

function settingField(node, setting) {
  const id = `setting-${setting.key}`;
  const label = setting.label || setting.key;
  const current = node.settings[setting.key] ?? setting.default ?? "";
  const options = (setting.options || []).map(String);
  const store = (value) => {
    if (value === undefined) delete node.settings[setting.key];
    else node.settings[setting.key] = value;
    renderLayout();
    renderDirty();
    schedulePreview();
  };
  const help = setting.help ? el("p", { class: "help" }, setting.help) : null;

  if (setting.type === "bool") {
    return el("div", { class: "field" }, toggle(id, label, Boolean(current), store), help);
  }
  if (setting.type === "select" && options.length && options.every((o) => INK_NAMES.has(o) || o === "accent")) {
    return el("div", { class: "field" }, el("span", { class: "label" }, label), swatches(options, current, store, label), help);
  }
  if (setting.type === "select" && options.length && options.length <= 3 && options.every((o) => o.length <= 9)) {
    return el("div", { class: "field" }, el("span", { class: "label" }, label),
      segmented(options.map((o) => [o, o]), String(current), store, label), help);
  }
  let input;
  if (setting.type === "select") {
    input = el("select", { id }, options.map((o) => el("option", { value: o }, o)));
    input.value = String(current);
    input.addEventListener("change", () => store(input.value));
  } else if (setting.type === "number" && setting.min !== undefined && setting.max !== undefined) {
    const range = el("input", { type: "range", id, min: setting.min, max: setting.max, step: setting.step ?? 1 });
    const value = el("output", { class: "range-value", for: id }, String(current));
    range.value = current;
    range.addEventListener("input", () => { value.textContent = range.value; store(Number(range.value)); });
    input = el("div", { class: "range-row" }, range, value);
  } else if (setting.type === "number") {
    input = el("input", { id, type: "number", step: "any" });
    input.value = current;
    input.addEventListener("input", () => {
      const value = parseFloat(input.value);
      store(Number.isFinite(value) ? value : undefined);
    });
  } else if (setting.type === "textarea") {
    input = el("textarea", { id, rows: 5 });
    input.value = current;
    input.addEventListener("input", () => store(input.value));
  } else {
    input = el("input", { id, type: "text", autocomplete: "off" });
    input.value = current;
    input.addEventListener("input", () => store(input.value));
  }
  return field(id, label, input, setting.help);
}

function renderDirty() {
  const dirty = JSON.stringify(config) !== savedJSON;
  $("#save").disabled = !dirty;
  $("#revert").disabled = !dirty;
  return dirty;
}

function changed() {
  renderAll();
  schedulePreview();
}

// ---------- screens ----------

const TEMPLATES = [
  {
    name: "Weather, markets, photo", about: "The classic: big readable info on the left, a photo filling the right.",
    mini: [["row", [2, 1]], [["column", [1, 1]], "w", "m"], "p"],
    make: (city) => ({ split: "row", sizes: [2, 1], children: [
      { split: "column", sizes: [1, 1], children: [widget("weather", "medium", city), widget("markets", "large")] },
      widget("photo", "medium", { fit: "fill" })] }),
  },
  {
    name: "Photo frame", about: "One photo, edge to edge.", mini: ["p"],
    make: () => widget("photo", "medium", { fit: "fill" }),
  },
  {
    name: "Today", about: "The date, the weather and a note.",
    mini: [["row", [1, 1.4]], [["column", [1, 1]], "d", "n"], "w"],
    make: (city) => ({ split: "row", sizes: [1, 1.4], children: [
      { split: "column", sizes: [1, 1], children: [widget("date", "medium"), widget("note", "large")] },
      widget("weather", "medium", city)] }),
  },
  { name: "Blank", about: "Start empty and split it up yourself.", mini: [""], make: () => widget() },
];

function miniLayout(spec) {
  // spec: "w" (a box) or [[direction, sizes], ...children]
  if (!Array.isArray(spec)) return el("i", { class: spec || "" });
  if (spec.length === 1) return miniLayout(spec[0]);
  const [[direction, sizes], ...children] = spec;
  const wrap = el("span", { class: `split ${direction}` });
  children.forEach((child, i) => {
    const part = miniLayout(child);
    part.style.flex = `${sizes[i]} 1 0`;
    wrap.append(part);
  });
  return wrap;
}

function renderTemplates() {
  $("#template-list").replaceChildren(...TEMPLATES.map((t) => el("button", {
    type: "button", class: "template", onclick: () => addScreen(t),
  }, el("span", { class: "mini" }, miniLayout(t.mini)), el("strong", {}, t.name), el("small", {}, t.about))));
}

function knownCity() {
  // Reuse the city from any weather widget, so a new screen works right away.
  for (const s of config.screens) {
    let found = null;
    walk(s.layout, (n) => { if (!found && n.plugin === "weather" && n.settings.city) found = n.settings; });
    if (found) return { city: found.city, units: found.units || "F" };
  }
  return {};
}

function addScreen(template) {
  $("#templates").hidePopover?.();
  const ids = new Set(config.screens.map((s) => s.id));
  let n = config.screens.length + 1;
  while (ids.has(`screen${n}`)) n += 1;
  transition(() => {
    config.screens.push({
      id: `screen${n}`, name: template.name === "Blank" ? `Screen ${n}` : template.name, enabled: true,
      layout: template.make(knownCity()), style: { ...(screen().style || STYLE_DEFAULT) },
    });
    screenId = `screen${n}`;
    selected = null;
    renderAll();
  });
  schedulePreview(0);
}

async function deleteScreen() {
  if (config.screens.length < 2) return;
  if (!(await confirmAction(`Delete the screen "${screen().name}"? You can still undo until you save.`, "Delete"))) return;
  transition(() => {
    config.screens = config.screens.filter((s) => s.id !== screen().id);
    screenId = config.screens[0].id;
    selected = null;
    renderAll();
  });
  schedulePreview(0);
}

// ---------- saving ----------

function adopt(newConfig) {
  config = newConfig;
  savedJSON = JSON.stringify(newConfig);
  if (!config.screens.some((s) => s.id === screenId)) screenId = config.screens[0].id;
  if (selected && !locate(selected)) selected = null;
}

async function save() {
  const button = $("#save");
  button.disabled = true;
  try {
    const result = await api("/api/config", { config });
    adopt(result.config);
    renderAll();
    toast("Saved. The next update uses it.");
    return true;
  } catch (error) {
    renderDirty();
    toast(`Couldn't save: ${error.message}`);
    return false;
  }
}

$("#save").addEventListener("click", save);
$("#revert").addEventListener("click", () => {
  adopt(JSON.parse(savedJSON));
  renderAll();
  schedulePreview(0);
});
window.addEventListener("beforeunload", (event) => {
  if (config && JSON.stringify(config) !== savedJSON) event.preventDefault();
});
document.addEventListener("keydown", (event) => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
    event.preventDefault();
    if (renderDirty()) save();
  } else if (event.key === "Escape" && selected && !overlayOpen()) {
    deselect();
  }
});

function overlayOpen() {
  if (document.querySelector("dialog[open]")) return true;
  try { return Boolean(document.querySelector(":popover-open")); } catch { return false; }
}
$("#device").addEventListener("click", (event) => {
  if (event.target === event.currentTarget || event.target.id === "layout") deselect();
});

// ---------- preview ----------

function note(text, bad = false) {
  const box = $("#preview-note");
  box.textContent = text;
  box.classList.toggle("bad", bad);
}

// Waits until you stop fiddling for 0.7 seconds, so dragging a slider doesn't ask a
// Pi Zero for forty previews.
function schedulePreview(delay = 700) {
  clearTimeout(previewTimer);
  if (live && delay) {
    note("Live data · press refresh to update");
    return;
  }
  previewTimer = setTimeout(runPreview, delay);
}

async function runPreview() {
  const seq = ++previewSeq;
  const stage = $("#screen");
  stage.classList.add("loading");
  note(live ? "Fetching live data…" : "Drawing…");
  try {
    const result = await api("/api/preview", { config, screen: screen().id, demo: !live });
    if (seq !== previewSeq) return;
    const img = $("#preview-img");
    img.src = result.image;
    $("#glow").src = result.image;
    await img.decode().catch(() => {});
    img.classList.remove("settle");
    void img.offsetWidth;  // restart the animation
    img.classList.add("settle");
    if (!hasPreview) {
      hasPreview = true;
      renderLayout();
    }
    note(live ? "Live data" : "Sample data");
    $("#problems").replaceChildren(...result.problems.map((p) =>
      el("li", {}, el("b", {}, plugins[p.plugin]?.name || p.plugin || "Widget"), p.error)));
  } catch (error) {
    if (seq === previewSeq) note(`Preview failed: ${error.message}`, true);
  } finally {
    if (seq === previewSeq) stage.classList.remove("loading");
  }
}

$("#preview-btn").append(icon("refresh"));
$("#preview-btn").addEventListener("click", () => schedulePreview(0));
$("#live").checked = live;
$("#live").addEventListener("change", (event) => {
  live = event.target.checked;
  remember("gneh3-live", live ? "1" : "0");
  schedulePreview(0);
});
for (const button of document.querySelectorAll("#view button")) {
  button.addEventListener("click", () => {
    view = button.dataset.view;
    remember("gneh3-view", view);
    renderLayout();
  });
}

// ---------- drawing on the e-paper ----------

function showButton(drawing) {
  const button = $("#show-btn");
  button.classList.toggle("busy", drawing);
  button.disabled = drawing;
  button.replaceChildren(drawing ? el("span", { class: "spinner" }) : icon("send"), drawing ? "Drawing…" : "Send to e-paper");
  button.title = !drawing && status.wait ? `The screen needs a rest between refreshes: ready in ${status.wait} s` : "";
}

$("#show-btn").addEventListener("click", async () => {
  if (renderDirty() && !(await save())) return;
  try {
    await api("/api/show", { screen: screen().id });
    toast("Drawing on the e-paper. It takes about 30 seconds and flashes while it works.");
    showButton(true);
    $("#screen").classList.add("refreshing");
    clearTimeout(statusTimer);
    statusTimer = setTimeout(pollStatus, 1500);
  } catch (error) {
    toast(error.message);
  }
});

function showStatus(next) {
  const before = status.current;
  status = next || {};
  // "running" is written by whichever process draws; ignore it if that process died long ago.
  const drawing = Boolean(status.busy || (status.running && Date.now() / 1000 - (status.time || 0) < 300));
  const failed = !drawing && /^Failed/.test(status.message || "");
  let text;
  if (drawing) text = `${status.message || "Drawing"}…`;
  else if (status.last_refresh) text = `${status.message || "Updated"} · ${clock(status.last_refresh)}`;
  else text = "Not drawn by this version yet";
  $("#status-text").textContent = text;
  $("#status").className = `status${drawing ? " drawing" : failed ? " failed" : ""}`;
  $("#screen").classList.toggle("refreshing", drawing);
  showButton(drawing);
  if (config && before !== status.current) renderTabs();
  return drawing;
}

async function pollStatus() {
  clearTimeout(statusTimer);
  let drawing = false;
  try {
    drawing = showStatus(await api("/api/status"));
  } catch {
    // try again later
  }
  // While drawing, check every 3 seconds. Otherwise every 30: it's e-paper, nothing happens fast.
  statusTimer = setTimeout(pollStatus, drawing ? 3000 : 30000);
}

// ---------- updates ----------
// The Pi only installs releases signed with the release key, newer than what it runs, and
// only when asked from its own network. This page can only ask: a root service on the Pi
// does the work, and reports how it's going.

const UPDATE_STEPS = new Set(["checking", "downloading", "installing", "restarting"]);

function updating() {
  const s = software?.status;
  return Boolean(updateTimer || (s && UPDATE_STEPS.has(s.step) && Date.now() / 1000 - (s.time || 0) < 900));
}

function softwareSection() {
  const box = el("section", { class: "group", id: "software" }, el("h3", {}, "Software"));
  if (!software) return box;
  if (software.error) {
    box.append(el("p", { class: "help" }, software.error));
    return box;
  }
  const busy = updating();
  box.append(el("div", { class: "inline" },
    el("span", { class: "version" }, `gneh3 ${software.version}`),
    el("button", { type: "button", class: "btn", disabled: checking || busy || !software.ready, onclick: checkUpdate },
      checking ? el("span", { class: "spinner" }) : icon("refresh"), checking ? "Checking…" : "Check for updates")));
  if (!software.ready) {
    box.append(el("p", { class: "help" }, "To update from here, run install.sh on the Pi once more. After that, this button does it."));
  } else if (busy) {
    box.append(el("p", { class: "update-note" }, el("span", { class: "spinner" }), `${software.status?.message || "Asking the Pi"}…`));
  } else if (release?.newer && release.for_this_pi) {
    box.append(el("div", { class: "release" },
      el("strong", {}, `${release.version} is out`),
      release.notes ? el("p", { class: "help" }, release.notes) : null,
      el("button", { type: "button", class: "btn primary", onclick: installUpdate }, `Install ${release.version}`)));
  } else if (release?.newer) {
    box.append(el("p", { class: "help" }, `${release.version} is out, but has nothing for this Pi (${software.arch}).`));
  } else if (release) {
    box.append(el("p", { class: "help" }, "You're on the latest."));
  }
  const last = software.status || {};
  if (!busy && last.step === "failed") box.append(el("p", { class: "help bad" }, `The last update didn't work: ${last.message}`));
  if (!busy && software.previous) {
    box.append(el("button", { type: "button", class: "btn ghost small", onclick: rollbackUpdate }, `Switch back to ${software.previous}`));
  }
  return box;
}

function renderSoftware() {
  $("#software")?.replaceWith(softwareSection());
}

async function loadSoftware() {
  try {
    software = await api("/api/update");
  } catch (error) {
    software = { error: error.message };
  }
  renderSoftware();
}

async function checkUpdate() {
  checking = true;
  renderSoftware();
  try {
    release = await api("/api/update/check", {});
  } catch (error) {
    toast(error.message);
  }
  checking = false;
  renderSoftware();
}

async function installUpdate() {
  const target = release.version;
  if (!(await confirmAction(`Install gneh3 ${target}? The dashboard restarts for a moment. The screen keeps its picture.`, "Install", false))) return;
  await askUpdate("/api/update/install", (s) => s.version === target);
}

async function rollbackUpdate() {
  const from = software.version;
  if (!(await confirmAction(`Switch back to ${software.previous}? The dashboard restarts for a moment.`, "Switch back", false))) return;
  await askUpdate("/api/update/rollback", (s) => s.version !== from);
}

// Ask, then watch: the dashboard goes away while the Pi restarts it, and comes back as the new version.
async function askUpdate(path, finished) {
  if (renderDirty() && !(await save())) return; // the page reloads at the end
  const before = software.status?.time || 0;
  try {
    await api(path, {});
  } catch (error) {
    toast(error.message);
    return;
  }
  toast("Asked the Pi. Updates take a minute or two.");
  const deadline = Date.now() + 10 * 60 * 1000;
  const poll = async () => {
    try {
      software = await api("/api/update");
      if (finished(software)) {
        toast(`Now on ${software.version}. Reloading…`);
        setTimeout(() => location.reload(), 1500);
        return;
      }
      const s = software.status || {};
      if ((s.step === "failed" || s.step === "done") && (s.time || 0) > before) {
        updateTimer = null;
        renderSoftware();
        toast(s.message);
        return;
      }
    } catch {
      // the dashboard is restarting
    }
    if (Date.now() > deadline) {
      updateTimer = null;
      renderSoftware();
      toast("The update is taking a while. Reload this page in a bit.");
      return;
    }
    updateTimer = setTimeout(poll, 2000);
    renderSoftware();
  };
  updateTimer = setTimeout(poll, 1500);
  renderSoftware();
}

// ---------- start ----------

async function start() {
  showButton(false);
  renderTemplates();
  try {
    const state = await api("/api/state");
    pluginList = state.plugins;
    plugins = Object.fromEntries(pluginList.map((p) => [p.id, p]));
    pluginProblems = state.plugin_problems;
    panels = state.panels;
    limits = state.limits;
    adopt(state.config);
    showStatus(state.status);
    renderAll();
    statusTimer = setTimeout(pollStatus, 30000);
    schedulePreview(0);
    loadSoftware();
  } catch (error) {
    $("#status-text").textContent = `Couldn't load: ${error.message}`;
    $("#status").className = "status failed";
  }
}

start();
