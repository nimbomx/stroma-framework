// The page of the panel. It draws what `/api/state` says, and every button is one of the asks that the panel knows.
"use strict";
const $ = (id) => document.getElementById(id);
const el = (tag, props = {}, ...kids) => {
  const e = Object.assign(document.createElement(tag), props);
  if (props.is) { e.dataset.is = props.is; }
  e.append(...kids.filter((k) => k !== null && k !== undefined));
  return e;
};

// The key leaves the address bar at once, and lives as long as the tab...
const given = location.hash.slice(1);
if (/^[0-9a-f]{48}$/.test(given)) {
  sessionStorage.setItem("key", given);
  history.replaceState(null, "", "/#aqui");
}
const key = sessionStorage.getItem("key") ?? "";
const web = () => location.hash === "#internet";
let s = null;
let tab = "here";

const call = (path, body) =>
  fetch(path, { method: body ? "POST" : "GET", headers: { "x-stroma-key": key, ...(body && { "content-type": "application/json" }) }, body: body && JSON.stringify(body) });

async function ask(what, more = {}) {
  tab = web() ? "web" : "here";
  await call("/api/ask", { do: what, ...more });
  await refresh();
}

// A region is drawn again only when what it shows changed, so focus and open details stay...
const drawn = new Map();
function draw(node, data, ...kids) {
  const now = JSON.stringify(data);
  if (drawn.get(node) === now) { return; }
  drawn.set(node, now);
  node.replaceChildren(...kids.map((k) => (typeof k === "function" ? k() : k)).flat().filter((k) => k !== null));
}

const ago = (at, now) => {
  const m = Math.max(0, Math.round((now - at) / 60));
  if (m < 1) { return "hace un momento"; }
  const rel = new Intl.RelativeTimeFormat("es", { numeric: "auto" });
  return m < 60 ? rel.format(-m, "minute") : m < 1440 ? rel.format(-Math.round(m / 60), "hour") : rel.format(-Math.round(m / 1440), "day");
};
const time = (us) => (us === null || us === undefined ? "–" : us < 1000 ? "< 1 ms" : us < 1e6 ? `${Math.round(us / 1000)} ms` : `${(us / 1e6).toFixed(1)} s`);
const button = (text, act, kind = "") => el("button", { type: "button", textContent: text, className: kind, disabled: !s.job.done, onclick: act });
const link = (url, text) => (/^https?:\/\//.test(url) ? el("a", { href: url, target: "_blank", rel: "noreferrer", className: "button", textContent: text }) : null);

function title(where, is, text, note) {
  const h = $(`${where}-title`);
  h.dataset.is = is;
  if (h.textContent !== text) { h.textContent = text; }
  if ($(`${where}-note`).textContent !== note) { $(`${where}-note`).textContent = note; }
}

function traffic(node, t, now) {
  const most = Math.max(...t.minutes, 1);
  const figure = (name, value, bad) => el("div", {}, el("dt", { textContent: name }), el("dd", { textContent: value, className: bad ? "bad" : "" }));
  draw(node, t, () => {
    if (!t.count) { return el("p", { className: "muted", textContent: "Nadie ha pedido nada en la última media hora." }); }
    const tip = el("div", { className: "tip", hidden: true, role: "status" });
    const bars = t.minutes.map((n, i) => {
      const text = `${n === 1 ? "1 petición" : `${n} peticiones`}, ${i === 29 ? "este minuto" : `hace ${29 - i} min`}`;
      const bar = el("span", { tabIndex: n ? 0 : -1, ariaLabel: text, role: "img" });
      if (n) { const i = el("i"); i.style.height = `${Math.max(3, (n / most) * 100)}%`; bar.append(i); }
      const show = () => { tip.textContent = text; tip.hidden = false; tip.style.left = `${Math.min(90, Math.max(10, ((i + 0.5) / 30) * 100))}%`; };
      bar.onmouseenter = bar.onfocus = show;
      bar.onmouseleave = bar.onblur = () => { tip.hidden = true; };
      return bar;
    });
    return [
      el("dl", { className: "figures" },
        figure("Peticiones en media hora", t.count.toLocaleString("es")),
        figure("Lo normal en responder", time(t.typical)),
        figure("Las más lentas", time(t.slow)),
        figure("Fallas del programa", t.errors, t.errors > 0)),
      el("div", { className: "plot" }, tip, el("div", { className: "bars" }, ...bars)),
      el("div", { className: "ends" }, el("span", { textContent: "hace 30 min" }), el("span", { textContent: `máximo ${most} por minuto` }), el("span", { textContent: "ahora" })),
      t.failed.length ? el("ul", { className: "rows" }, ...t.failed.map((f) => el("li", {}, el("span", { textContent: `Falló ${f.method} ${f.path} (${f.status})` }), el("span", { className: "muted", textContent: ago(f.at, now) })))) : null,
    ];
  });
}

function trouble(error) {
  const [why, ...rest] = error.split("\n");
  const detail = rest.join("\n").trim();
  const copy = el("button", { type: "button", textContent: "Copiar para tu agente" });
  copy.onclick = async () => {
    await navigator.clipboard.writeText(`En el proyecto ${s.project} (${s.dir}), al usar «${s.job.name}» en el panel de Stroma falló esto:\n\n${error}`);
    copy.textContent = "Copiado";
  };
  return el("div", { className: "callout", role: "alert" }, el("p", { textContent: why }), detail ? el("details", {}, el("summary", { textContent: "Ver el detalle" }), el("pre", { textContent: detail })) : null, el("div", { className: "actions" }, copy));
}

function job() {
  for (const node of document.querySelectorAll(".job")) {
    const j = node.dataset.tab === tab && s.job.steps.length && (!s.job.done || s.job.error) ? s.job : null;
    draw(node, j, () => j === null ? null : [
      el("ol", { className: "steps" }, ...j.steps.map((p) => el("li", { is: p.state }, el("span", { textContent: p.text }), el("small", { textContent: p.note })))),
      j.error ? trouble(j.error) : null,
    ]);
  }
}

function here() {
  const { app, base, job: j } = s;
  const place = { none: "Al encender se crea una base de datos para este proyecto.", file: "La base es un archivo.", ours: "", other: "" }[base.kind];
  if (app.fell !== null) { title("here", "bad", "El programa se detuvo solo", app.fell.split("\n").at(-1) || "No dijo por qué."); }
  else if (!app.on) { title("here", "off", "Apagado", place); }
  else if (app.well === false) { title("here", "bad", "Encendido, pero algo falla", base.on === false ? "La base de datos no responde." : "El programa dice que no está bien."); }
  else if (app.stale) { title("here", "warn", "Hay cambios sin aplicar", "El código cambió después de encender."); }
  else { title("here", "ok", "Todo funciona", `${app.url}, encendido ${ago(app.since, s.now)}`); }
  draw($("here-actions"), [app.on, app.stale, app.url, j.done], () => [
    app.on ? link(app.url, "Abrir") : null,
    app.on ? button("Apagar", () => ask("stop")) : null,
    app.on && !app.stale ? null : button(app.on ? "Aplicar cambios" : "Encender", () => ask("start"), "primary"),
  ]);
  traffic($("here-traffic"), s.traffic, s.now);
  const c = s.changes;
  draw($("changes"), [c, Math.floor(s.now / 60)], () => [
    c.open ? el("p", { textContent: c.open === 1 ? "Hay 1 archivo con cambios sin guardar en Git." : `Hay ${c.open} archivos con cambios sin guardar en Git.` }) : null,
    c.saved.length ? el("ul", { className: "rows" }, ...c.saved.slice(0, 6).map((x) => el("li", {}, el("span", { textContent: x.what }), el("span", { className: "muted", textContent: ago(x.at, s.now) })))) : el("p", { className: "muted", textContent: "Todavía no hay cambios guardados." }),
  ]);
  draw($("tests"), [s.tests, j.done, Math.floor(s.now / 60)], () => [
    el("p", { className: s.tests ? "" : "muted", textContent: s.tests ? `${s.tests.note}, ${ago(s.tests.at, s.now)}.` : "No las has corrido desde que abriste el panel." }),
    button("Correr las pruebas", () => ask("test")),
  ]);
}

function internet() {
  const { server, remote: r, job: j } = s;
  const seen = r && !r.error;
  for (const id of ["vars-section", "releases-section", "web-monitor"]) { $(id).hidden = !seen; }
  const vars = seen ? r.vars : [];
  const base = vars.includes("BASE_URL");
  const running = !j.done && tab === "web";
  if (!server) { title("web", "off", "Sin servidor", "Di dónde quieres publicar. Se compila aquí y solo se sube el resultado."); }
  else if (!r) { title("web", "off", "Preguntando al servidor", server.place); }
  else if (r.error) { title("web", "bad", r.error.split("\n")[0], server.place); }
  else if (r.locked || (r.lost.length && !r.on)) { title("web", "bad", "Apagado: el servidor se reinició", r.own_database && !base ? "Dale otra vez su base, y manda las variables que faltan." : "Manda otra vez las variables que faltan."); }
  else if (r.ready?.why) { title("web", "bad", r.ready.why, server.place); }
  else if (!r.current) { title("web", "off", "Listo para publicar", base ? server.origin : "Falta la base de datos del servidor."); }
  else if (r.on) { title("web", "ok", "Publicado y funcionando", `${server.origin}, encendido ${ago(r.since, r.now)}. Usa ${Math.round(r.used / 1e6)} MB de memoria.`); }
  else { title("web", "bad", "Publicado, pero apagado", "El programa no se mantiene encendido."); }
  draw($("web-actions"), [seen, r?.current, r?.ready, r?.postgres, r?.own_database, base, server?.origin, j.done], () => !seen || r.ready?.why ? [] : [
    r.current ? link(server.origin, "Abrir") : null,
    !base && r.postgres ? button(r.own_database ? "Darle otra vez su base" : "Crear la base en el servidor", () => ask("database"), "primary") : null,
    r.ready === false ? button("Instalar lo que falta aquí", () => confirm_tools(), base ? "primary" : "") : null,
    base && r.ready === true ? button("Publicar", () => ask("publish"), "primary") : null,
  ]);
  if (seen) {
    traffic($("web-traffic"), r.traffic, r.now);
    draw($("vars"), [vars, r.lost, j.done], () => [...vars, ...r.lost].sort().map((k) => {
      if (r.lost.includes(k)) {
        return el("li", {}, el("code", { textContent: k }), el("span", {}, el("span", { className: "muted", textContent: "falta mandarla" }), k === "BASE_URL" || s.fixed.includes(k) ? null : button("Escribir", () => { const f = $("var-form").elements; f.key.value = k; f.value.focus(); }, "ghost"), s.fixed.includes(k) ? null : button("Ya no hace falta", () => ask("vars", { set: [[k, ""]] }), "ghost")));
      }
      const fixed = s.fixed.includes(k);
      return el("li", {}, el("code", { textContent: k }), fixed ? el("span", { className: "muted", textContent: "de los datos del servidor" }) : button("Quitar", () => ask("vars", { set: [[k, ""]] }), "ghost"));
    }));
    draw($("releases"), [r.releases, r.current, j.done], () => r.releases.length ? r.releases.map((x) => el("li", {},
      el("span", { textContent: x.about || "Sin descripción" }, el("br"), el("span", { className: "muted", textContent: when(x.id) })),
      x.id === r.current ? el("span", { className: "muted", textContent: "en uso" }) : button("Volver a esta", () => ask("back", { release: x.id })))) : el("li", {}, el("span", { className: "muted", textContent: "Todavía no publicas ninguna." })));
  }
  if (!filled) { fill(server); }
  if (running) { $("server-box").open = false; }
}

const when = (id) => {
  const p = id.match(/^(\d{4})(\d\d)(\d\d)-(\d\d)(\d\d)(\d\d)$/);
  return p ? new Date(Date.UTC(p[1], p[2] - 1, p[3], p[4], p[5], p[6])).toLocaleString("es", { dateStyle: "medium", timeStyle: "short" }) : id;
};

let sure = false;
function confirm_tools() {
  if (sure) { sure = false; ask("tools"); return; }
  sure = true;
  $("web-note").textContent = "";
  title("web", "warn", "¿Instalar zig en esta computadora?", "Sirve para compilar para el procesador de tu servidor. Ocupa unos 400 MB, en ~/.cache/stroma. Presiona otra vez para aceptar.");
}

let filled = false;
function fill(server) {
  filled = true;
  $("server-box").open = !server;
  if (!server) { return; }
  const f = $("server-form").elements;
  for (const k of ["place", "origin", "port", "ssh"]) { f[k].value = server[k]; }
  f.ram.value = server.ram ? "1" : "";
}

$("server-form").onsubmit = (e) => {
  e.preventDefault();
  const f = e.target.elements;
  ask("server", { place: f.place.value.trim(), origin: f.origin.value.trim().replace(/\/$/, ""), port: Number(f.port.value), ssh: Number(f.ssh.value), ram: f.ram.value === "1" });
};
$("var-form").onsubmit = (e) => {
  e.preventDefault();
  const f = e.target.elements;
  ask("vars", { set: [[f.key.value.trim(), f.value.value]] });
  e.target.reset();
};

async function refresh() {
  try {
    const r = await call(`/api/state?remote=${web()}`);
    if (!r.ok) { throw new Error("cerrado"); }
    s = await r.json();
  } catch {
    $("lost").hidden = false;
    $("here").hidden = $("web").hidden = true;
    return;
  }
  $("lost").hidden = true;
  $("here").hidden = web();
  $("web").hidden = !web();
  $("to-here").ariaCurrent = web() ? null : "page";
  $("to-web").ariaCurrent = web() ? "page" : null;
  $("project").textContent = s.project;
  $("dir").textContent = s.dir;
  document.title = `${s.project}: panel de Stroma`;
  for (const b of document.querySelectorAll("form button")) { b.disabled = !s.job.done; }
  job();
  here();
  if (!sure) { internet(); }
}
addEventListener("hashchange", () => { sure = false; refresh(); });
(async function watch() {
  if (!document.hidden) { await refresh(); }
  setTimeout(watch, s && !s.job.done ? 700 : 2000);
})();
