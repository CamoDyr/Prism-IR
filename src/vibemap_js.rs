//! Embedded VibeMap Native vanilla JS (no external dependencies, deterministic).

pub(crate) const JS: &str = r##"
const NS = ["http:","//www.w3.org","/2000/svg"].join("");
const CAP_COLORS = {none:"#64748b", fs_read:"#0ea5e9", fs_write:"#f59e0b"};
const CAP_LABELS = {none:"pure", fs_read:"fs_read", fs_write:"fs_write"};
const svg = document.getElementById("map");
const byId = new Map(PRISM_MAP.nodes.map(n => [n.id, n]));
const edgesByFrom = new Map(), edgesByTo = new Map();
PRISM_MAP.edges.forEach((e, i) => {
  if (!edgesByFrom.has(e.from)) edgesByFrom.set(e.from, []);
  if (!edgesByTo.has(e.to)) edgesByTo.set(e.to, []);
  edgesByFrom.get(e.from).push(i); edgesByTo.get(e.to).push(i);
});
const levelMemo = new Map();
function levelOf(id, visiting) {
  if (levelMemo.has(id)) return levelMemo.get(id);
  let best = 0;
  for (const ei of edgesByTo.get(id) || []) {
    const from = PRISM_MAP.edges[ei].from;
    if (visiting && visiting.has(from)) continue;
    const next = new Set(visiting || []); next.add(id);
    best = Math.max(best, levelOf(from, next) + 1);
  }
  levelMemo.set(id, best); return best;
}
const positions = new Map(), columns = new Map();
PRISM_MAP.nodes.forEach((n, i) => {
  const lv = PRISM_MAP.edges.length ? levelOf(n.id, new Set()) : 0;
  if (!columns.has(lv)) columns.set(lv, []);
  columns.get(lv).push(i);
});
const NODE_W = 208, NODE_H = 62, COL_W = 264, ROW_H = 88, PAD_X = 42, PAD_Y = 48;
let maxRows = 0;
[...columns.keys()].sort((a, b) => a - b).forEach(lv => {
  const col = columns.get(lv); maxRows = Math.max(maxRows, col.length);
  col.forEach((ni, row) => {
    const n = PRISM_MAP.nodes[ni];
    positions.set(n.id, {x: PAD_X + lv * COL_W, y: PAD_Y + row * ROW_H, w: NODE_W, h: NODE_H});
  });
});
const maxLv = Math.max(0, ...[...columns.keys()]);
const worldW = PAD_X * 2 + maxLv * COL_W + NODE_W;
const worldH = PAD_Y * 2 + Math.max(1, maxRows) * ROW_H;

function svgEl(tag, attrs, text) {
  const el = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs || {})) el.setAttribute(k, String(v));
  if (text !== undefined) el.textContent = String(text);
  return el;
}
function addDefs() {
  const defs = svgEl("defs");
  const marker = svgEl("marker", {id:"arrow", viewBox:"0 0 10 10", refX:"9", refY:"5", markerWidth:"7", markerHeight:"7", orient:"auto-start-reverse"});
  marker.appendChild(svgEl("path", {d:"M 0 0 L 10 5 L 0 10 z", fill:"#94a3b8"}));
  defs.appendChild(marker);
  const grad = svgEl("linearGradient", {id:"mapGlow", x1:"0", y1:"0", x2:"1", y2:"1"});
  grad.appendChild(svgEl("stop", {offset:"0%", "stop-color":"#8b5cf6"}));
  grad.appendChild(svgEl("stop", {offset:"100%", "stop-color":"#22d3ee"}));
  defs.appendChild(grad); svg.appendChild(defs);
}
const edgeEls = [], nodeEls = new Map();
function buildMap() {
  svg.innerHTML = ""; addDefs();
  svg.setAttribute("viewBox", `0 0 ${worldW} ${worldH}`);
  const edgeLayer = svgEl("g", {class:"edges"}), nodeLayer = svgEl("g", {class:"nodes"});
  PRISM_MAP.edges.forEach((e, i) => {
    const a = positions.get(e.from), b = positions.get(e.to);
    if (!a || !b) return;
    const x1 = a.x + a.w, y1 = a.y + a.h / 2, x2 = b.x, y2 = b.y + b.h / 2;
    const bend = Math.max(42, Math.abs(x2 - x1) * 0.45);
    const d = `M ${x1} ${y1} C ${x1 + bend} ${y1}, ${x2 - bend} ${y2}, ${x2} ${y2}`;
    const path = svgEl("path", {class:"edge", d, "marker-end":"url(#arrow)", "data-edge":i});
    edgeLayer.appendChild(path); edgeEls.push(path);
    if (e.count > 1) edgeLayer.appendChild(svgEl("text", {class:"edge-label", x:(x1+x2)/2, y:(y1+y2)/2 - 6, "text-anchor":"middle"}, "x" + e.count));
  });
  PRISM_MAP.nodes.forEach((n, ni) => {
    const p = positions.get(n.id); if (!p) return;
    const g = svgEl("g", {class:"node", "data-id":n.id, tabindex:"0"});
    const color = CAP_COLORS[n.cap] || "#64748b";
    g.appendChild(svgEl("rect", {x:p.x, y:p.y, width:p.w, height:p.h, rx:12, fill:"rgba(15,23,42,.94)", stroke:color}));
    g.appendChild(svgEl("rect", {x:p.x, y:p.y, width:5, height:p.h, rx:2.5, fill:color, opacity:"0.95"}));
    g.appendChild(svgEl("text", {class:"name", x:p.x + 15, y:p.y + 20}, n.name));
    const kind = n.exported ? "exported " : "";
    g.appendChild(svgEl("text", {class:"meta", x:p.x + 15, y:p.y + 35}, `${n.module} · ${kind}${n.cap} → ${n.ret}`));
    const badges = [];
    if (n.has_loop) badges.push("loop");
    if (n.io_forms.length) badges.push("io:" + n.io_forms.join("+"));
    badges.push(`${n.pre}/${n.post} contracts`);
    g.appendChild(svgEl("text", {class:"badge", x:p.x + 15, y:p.y + 51}, badges.join(" · ")));
    const title = svgEl("title", {}, `${n.id} · cap ${n.cap} · ${n.pre} pre / ${n.post} post · ${n.examples} examples`);
    g.appendChild(title);
    g.addEventListener("click", ev => { ev.stopPropagation(); select(n.id, true); });
    g.addEventListener("keydown", ev => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); select(n.id, true); } });
    nodeLayer.appendChild(g); nodeEls.set(n.id, g);
  });
  svg.appendChild(edgeLayer); svg.appendChild(nodeLayer);
}
function textEl(tag, cls, text) {
  const el = document.createElement(tag); if (cls) el.className = cls; el.textContent = text; return el;
}
let selectedId = null;
function select(id, fromMap) {
  selectedId = id;
  nodeEls.forEach((el, nid) => el.classList.toggle("active", nid === id));
  document.querySelectorAll(".fn-item").forEach(el => el.classList.toggle("active", el.dataset.id === id));
  const connected = new Set();
  PRISM_MAP.edges.forEach((e, i) => {
    const hot = e.from === id || e.to === id;
    edgeEls[i] && edgeEls[i].classList.toggle("hot", hot);
    if (hot) { connected.add(e.from); connected.add(e.to); }
  });
  nodeEls.forEach((el, nid) => {
    const keep = !selectedId || connected.has(nid) || nid === id;
    el.classList.toggle("dim", !!selectedId && !keep);
  });
  renderDetails(id);
  if (fromMap) {
    const item = document.querySelector(`.fn-item[data-id="${CSS.escape(id)}"]`);
    if (item) item.scrollIntoView({block:"nearest"});
  }
}
function pill(text, color) {
  const s = document.createElement("span"); s.className = "pill"; s.textContent = text;
  if (color) { s.style.borderColor = color; s.style.color = color; }
  return s;
}
function renderDetails(id) {
  const n = byId.get(id), box = document.getElementById("detail-body");
  if (!n) return;
  box.innerHTML = ""; box.className = "";
  box.appendChild(textEl("div", "detail-val", n.name));
  box.appendChild(textEl("div", "detail-key", "Node"));
  box.appendChild(textEl("div", "detail-val", n.id));
  box.appendChild(textEl("div", "detail-key", "Capability"));
  const capRow = document.createElement("div");
  capRow.appendChild(pill(n.cap, CAP_COLORS[n.cap]));
  if (n.exported) capRow.appendChild(pill("exported"));
  box.appendChild(capRow);
  box.appendChild(textEl("div", "detail-key", "Signature"));
  const sig = `fn ${n.name}(${n.params.join(", ")}) -> ${n.ret}`;
  box.appendChild(textEl("div", "detail-val", sig));
  box.appendChild(textEl("div", "detail-key", "Verification surface"));
  box.appendChild(textEl("div", "detail-val", `${n.pre} pre · ${n.post} post · ${n.examples} examples · line ${n.line}:${n.col}`));
  if (n.has_loop || n.io_forms.length) {
    box.appendChild(textEl("div", "detail-key", "Runtime guards"));
    const row = document.createElement("div");
    if (n.has_loop) row.appendChild(pill("fuel-metered loop", "#a5b4fc"));
    n.io_forms.forEach(f => row.appendChild(pill(f, "#fbbf24")));
    box.appendChild(row);
  }
  box.appendChild(textEl("div", "detail-key", `Calls (${n.calls.length})`));
  box.appendChild(textEl("div", "detail-val", n.calls.length ? n.calls.join("\n") : "—"));
  box.appendChild(textEl("div", "detail-key", `Called by (${n.callers.length})`));
  box.appendChild(textEl("div", "detail-val", n.callers.length ? n.callers.join("\n") : "—"));
}
function renderChrome() {
  const stats = document.getElementById("stats");
  const s = PRISM_MAP.summary;
  const chips = [
    ["functions", s.functions], ["edges", s.edges], ["call sites", s.call_sites], ["tests", s.tests],
    ["loops", s.loop_functions], ["I/O fns", s.io_functions], ["modules", s.modules]
  ];
  chips.forEach(([k, v]) => {
    const c = document.createElement("span"); c.className = "chip";
    const b = document.createElement("b"); b.textContent = v; c.appendChild(b);
    c.appendChild(document.createTextNode(" " + k)); stats.appendChild(c);
  });
  const legend = document.getElementById("legend");
  ["none", "fs_read", "fs_write"].forEach(cap => {
    const sp = document.createElement("span"); sp.className = "lg";
    const d = document.createElement("span"); d.className = "dot"; d.style.background = CAP_COLORS[cap];
    sp.appendChild(d); sp.appendChild(document.createTextNode(`${cap} (${s.by_capability[cap] || 0})`)); legend.appendChild(sp);
  });
  const list = document.getElementById("list");
  PRISM_MAP.modules.forEach(m => {
    const title = textEl("div", "mod-title", `${m.name} · ${m.kind} · ${m.functions}`);
    list.appendChild(title);
    PRISM_MAP.nodes.filter(n => n.module === m.name).forEach(n => {
      const b = document.createElement("button"); b.className = "fn-item"; b.dataset.id = n.id;
      const d = document.createElement("span"); d.className = "dot"; d.style.background = CAP_COLORS[n.cap] || "#64748b";
      b.appendChild(d);
      const nm = document.createElement("span"); nm.className = "nm"; nm.textContent = n.name; b.appendChild(nm);
      if (n.has_loop || n.io_forms.length) { const t = textEl("span", "tag", (n.has_loop ? "⟳ " : "") + (n.io_forms.length ? "io" : "")); b.appendChild(t); }
      b.addEventListener("click", () => select(n.id, true));
      list.appendChild(b);
    });
  });
}
const search = document.getElementById("search");
search.addEventListener("input", () => {
  const q = search.value.trim().toLowerCase();
  const matches = new Set();
  PRISM_MAP.nodes.forEach(n => {
    const hit = !q || n.name.toLowerCase().includes(q) || n.module.toLowerCase().includes(q) || n.cap.toLowerCase().includes(q) || n.id.toLowerCase().includes(q);
    if (hit) matches.add(n.id);
    const el = document.querySelector(`.fn-item[data-id="${CSS.escape(n.id)}"]`);
    if (el) el.style.display = hit ? "" : "none";
  });
  nodeEls.forEach((el, id) => {
    if (!q) { el.classList.remove("dim"); return; }
    const keep = matches.has(id) || (selectedId && (edgesByFrom.get(selectedId) || []).some(i => PRISM_MAP.edges[i].to === id));
    el.classList.toggle("dim", !keep);
  });
  edgeEls.forEach((el, i) => {
    if (!q) { el.classList.remove("dim"); return; }
    const e = PRISM_MAP.edges[i];
    el.classList.toggle("dim", !(matches.has(e.from) || matches.has(e.to)));
  });
});
let vb = null;
function applyView() { if (vb) svg.setAttribute("viewBox", `${vb.x} ${vb.y} ${vb.w} ${vb.h}`); }
let drag = null;
svg.addEventListener("pointerdown", ev => {
  if (ev.target.closest(".node") || !vb) return;
  drag = {x:ev.clientX, y:ev.clientY, vb:{...vb}}; svg.classList.add("dragging"); svg.setPointerCapture(ev.pointerId);
});
svg.addEventListener("pointermove", ev => {
  if (!drag) return;
  const r = svg.getBoundingClientRect();
  vb.x = drag.vb.x - (ev.clientX - drag.x) * (drag.vb.w / r.width);
  vb.y = drag.vb.y - (ev.clientY - drag.y) * (drag.vb.h / r.height);
  applyView();
});
function endDrag() { drag = null; svg.classList.remove("dragging"); }
svg.addEventListener("pointerup", endDrag); svg.addEventListener("pointercancel", endDrag);
svg.addEventListener("wheel", ev => {
  if (!vb) return; ev.preventDefault();
  const r = svg.getBoundingClientRect();
  const mx = vb.x + (ev.clientX - r.left) / r.width * vb.w;
  const my = vb.y + (ev.clientY - r.top) / r.height * vb.h;
  const k = ev.deltaY > 0 ? 1.12 : 0.89;
  vb.x = mx - (mx - vb.x) * k; vb.y = my - (my - vb.y) * k; vb.w *= k; vb.h *= k;
  applyView();
}, {passive:false});
svg.addEventListener("dblclick", ev => {
  if (!vb || ev.target.closest(".node")) return;
  vb = {x:0, y:0, w:worldW, h:worldH}; applyView();
});
renderChrome();
buildMap();
vb = {x:0, y:0, w:worldW, h:worldH}; applyView();
if (PRISM_MAP.nodes.length) select(null, false);
"##;
