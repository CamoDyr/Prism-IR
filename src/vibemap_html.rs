//! Self-contained VibeMap Native HTML renderer (zero dependencies, deterministic).

const HEAD: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Prism-IR · VibeMap Native</title>
<style>
:root{--bg:#0a0916;--bg2:#111027;--panel:rgba(18,19,42,.78);--line:rgba(148,163,184,.18);--txt:#eef2ff;--muted:#94a3b8;--violet:#8b5cf6;--cyan:#22d3ee;--amber:#f59e0b;--rose:#fb7185;--mono:ui-monospace,SFMono-Regular,Consolas,monospace}
*{box-sizing:border-box}html,body{height:100%;margin:0}
body{font:14px/1.45 system-ui,-apple-system,Segoe UI,sans-serif;color:var(--txt);background:radial-gradient(1200px 700px at 12% -10%,#2e1065 0%,transparent 55%),radial-gradient(900px 600px at 95% 0%,#083344 0%,transparent 50%),linear-gradient(160deg,var(--bg),var(--bg2));overflow:hidden}
#app{height:100%;display:flex;flex-direction:column}
header{display:flex;align-items:center;justify-content:space-between;gap:16px;padding:14px 20px;border-bottom:1px solid var(--line);background:rgba(10,9,22,.55);backdrop-filter:blur(12px)}
.brand{display:flex;align-items:center;gap:12px}.logo{width:38px;height:38px;border-radius:12px;display:grid;place-items:center;font-size:20px;background:linear-gradient(135deg,#7c3aed,#06b6d4);box-shadow:0 0 26px rgba(124,58,237,.55);color:#fff}
h1{font-size:17px;margin:0;letter-spacing:.2px}h1 span{color:var(--cyan)}header p{margin:0;color:var(--muted);font-size:11px;font-family:var(--mono)}
.stats{display:flex;flex-wrap:wrap;gap:8px;justify-content:flex-end}.chip{padding:5px 10px;border-radius:999px;border:1px solid var(--line);background:rgba(30,41,59,.5);font-size:11px;font-family:var(--mono);color:#cbd5e1}.chip b{color:#fff}
.layout{flex:1;min-height:0;display:grid;grid-template-columns:270px minmax(0,1fr) 300px;gap:12px;padding:12px}
.panel{border:1px solid var(--line);border-radius:16px;background:var(--panel);backdrop-filter:blur(14px);min-height:0;display:flex;flex-direction:column;overflow:hidden}
.search{padding:12px;border-bottom:1px solid var(--line)}.search input{width:100%;padding:9px 11px;border-radius:10px;border:1px solid var(--line);background:rgba(2,6,23,.65);color:var(--txt);outline:none;font:inherit}.search input:focus{border-color:var(--violet);box-shadow:0 0 0 3px rgba(139,92,246,.18)}
.legend{display:flex;flex-wrap:wrap;gap:6px;padding:10px 12px;border-bottom:1px solid var(--line)}.lg{font-size:10px;font-family:var(--mono);color:#cbd5e1;padding:2px 7px;border-radius:999px;border:1px solid var(--line);display:flex;align-items:center;gap:5px}.dot{width:7px;height:7px;border-radius:50%;display:inline-block}
.list{overflow:auto;padding:8px;flex:1}.mod-title{font:11px var(--mono);color:var(--muted);padding:8px 6px 4px;text-transform:uppercase;letter-spacing:.08em}
.fn-item{width:100%;text-align:left;border:1px solid transparent;background:transparent;color:var(--txt);border-radius:10px;padding:7px 8px;display:flex;align-items:center;gap:8px;cursor:pointer;font:12px var(--mono)}.fn-item:hover,.fn-item.active{background:rgba(139,92,246,.14);border-color:rgba(139,92,246,.4)}
.fn-item .nm{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:1}.fn-item .tag{font-size:9px;color:var(--muted)}
.canvas-wrap{position:relative;min-width:0;min-height:0;border:1px solid var(--line);border-radius:16px;background:radial-gradient(800px 500px at 50% 35%,rgba(76,29,149,.18),transparent 70%),rgba(8,10,24,.55);overflow:hidden}
.hint{position:absolute;left:14px;top:12px;z-index:2;font:10px var(--mono);color:var(--muted);pointer-events:none;background:rgba(8,10,24,.5);padding:5px 8px;border-radius:8px}
svg#map{width:100%;height:100%;display:block;cursor:grab}svg#map.dragging{cursor:grabbing}
.edge{fill:none;stroke:rgba(148,163,184,.5);stroke-width:1.6;transition:opacity .18s,stroke .18s}.edge.hot{stroke:var(--cyan);stroke-width:2.4}
.edge-label{font:9px var(--mono);fill:#94a3b8;paint-order:stroke;stroke:#080a18;stroke-width:3px}
.node{cursor:pointer;transition:opacity .18s}.node rect{stroke-width:1.4;filter:drop-shadow(0 6px 14px rgba(0,0,0,.35));transition:stroke .15s}.node:hover rect,.node.active rect{stroke:#f8fafc;stroke-width:2.4}
.node text{font-family:var(--mono);fill:#f8fafc}.node .name{font-size:11px;font-weight:700}.node .meta{font-size:8.5px;fill:#cbd5e1}.node .badge{font-size:7.5px;fill:#a5b4fc}
.dim{opacity:.14}.details{padding:14px;overflow:auto}.details h2{font-size:12px;text-transform:uppercase;letter-spacing:.1em;color:var(--muted);margin:0 0 10px}
.muted{color:var(--muted);font-size:12px}.detail-key{font:10px var(--mono);color:var(--muted);text-transform:uppercase;letter-spacing:.07em;margin-top:10px}.detail-val{font:12px var(--mono);color:var(--txt);word-break:break-word;line-height:1.5;white-space:pre-line}
.pill{display:inline-block;padding:2px 7px;border-radius:999px;font:10px var(--mono);border:1px solid var(--line);margin:2px 4px 2px 0;color:#e2e8f0}
@media(max-width:1100px){.layout{grid-template-columns:230px minmax(0,1fr)}.details{display:none}}
@media(max-width:760px){.layout{grid-template-columns:1fr;grid-template-rows:190px 1fr}.stats{display:none}}
</style>
</head>
<body>
<div id="app">
  <header>
    <div class="brand"><div class="logo">◈</div><div><h1>VibeMap <span>Native</span></h1><p>Prism-IR program map · prism.map/1 · zero-dependency MVP</p></div></div>
    <div class="stats" id="stats"></div>
  </header>
  <div class="layout">
    <aside class="panel">
      <div class="search"><input id="search" placeholder="Filter functions or modules…" autocomplete="off" aria-label="Filter functions"></div>
      <div class="legend" id="legend"></div>
      <div class="list" id="list"></div>
    </aside>
    <main class="canvas-wrap">
      <div class="hint">Click node to inspect · drag canvas to pan · scroll to zoom</div>
      <svg id="map" role="img" aria-label="Prism-IR program call map"></svg>
    </main>
    <section class="panel details">
      <h2>Inspector</h2>
      <div id="detail-body" class="muted">Select a node to inspect capabilities, contracts, I/O and call edges.</div>
    </section>
  </div>
</div>
<script>
const PRISM_MAP = __DATA__;
"##;

const FOOT: &str = r##"</script>
</body>
</html>
"##;

pub fn render(json: &str) -> String {
    let safe = json
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let head = HEAD.replace("__DATA__", &safe);
    format!("{}{}{}", head, crate::vibemap_js::JS, FOOT)
}
