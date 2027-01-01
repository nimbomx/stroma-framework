// El sitio funciona sin esto, salvo lo que cambia en vivo y las mediciones.
const vivo = (ruta) => {
  const ws = new WebSocket(new URL(ruta, location.href).href.replace(/^http/, "ws"));
  // 1008: esta persona ya no tiene acceso. Al recargar, la página la manda a entrar.
  ws.addEventListener("close", (e) => { if (e.code === 1008) location.reload(); });
  return ws;
};

// La sala: cada mensaje llega a todas las ventanas. Si se corta, vuelve a conectar.
const sala = document.querySelector("[data-sala]");
if (sala) {
  const lista = sala.querySelector("ol"), error = sala.querySelector("[role=alert]"), estado = sala.querySelector("[data-estado]");
  const forma = sala.querySelector("form"), texto = forma.elements.texto;
  let ws, espera = 1000;
  const abajo = () => { lista.scrollTop = lista.scrollHeight; };
  const conectar = () => {
    ws = vivo("/sala/vivo");
    ws.onopen = () => { espera = 1000; estado.textContent = "En vivo"; };
    ws.onclose = () => { estado.textContent = "Sin conexión. Intentando de nuevo…"; setTimeout(conectar, espera); espera = Math.min(espera * 2, 30000); };
    ws.onmessage = (e) => {
      const m = JSON.parse(e.data);
      error.textContent = m.error ?? "";
      if (m.error) return;
      const li = document.createElement("li"), autor = document.createElement("strong");
      autor.textContent = m.autor;
      li.append(autor, " ", m.texto);
      lista.append(li);
      if (lista.children.length > 200) lista.firstChild.remove();
      abajo();
    };
  };
  forma.addEventListener("submit", (e) => {
    e.preventDefault();
    if (ws.readyState !== WebSocket.OPEN || !texto.value.trim()) return;
    ws.send(texto.value);
    texto.value = "";
    texto.focus();
  });
  abajo();
  conectar();
}

// Los pedidos: el trabajo que cobra avisa, y la fila cambia sola.
const pedidos = document.querySelector("[data-pedidos] table");
if (pedidos) {
  vivo("/cuenta/vivo").onmessage = (e) => {
    const { pedido, estado } = JSON.parse(e.data);
    const celda = pedidos.querySelector(`[data-pedido="${Number(pedido)}"]`);
    if (celda) celda.textContent = estado;
  };
}

// Las mediciones.
const resultados = document.querySelector("[data-resultados] tbody");
const anotar = (nombre, tiempos, errores, ms) => {
  tiempos.sort((a, b) => a - b);
  const en = (p) => tiempos.length ? `${tiempos[Math.min(tiempos.length - 1, Math.floor(tiempos.length * p))].toFixed(1)} ms` : "—";
  const fila = document.createElement("tr");
  for (const x of [nombre, tiempos.length, Math.round(tiempos.length / ms * 1000).toLocaleString("es-MX"), en(0.5), en(0.99), errores]) {
    const td = document.createElement("td");
    td.textContent = x;
    fila.append(td);
  }
  resultados.prepend(fila);
};
const medir = (forma, prueba) => forma?.addEventListener("submit", async (e) => {
  e.preventDefault();
  const boton = forma.querySelector("button"), n = Number(forma.elements.cuantas.value), m = Number(forma.elements.juntas.value);
  boton.disabled = true;
  try { await prueba(n, m, forma); } finally { boton.disabled = false; }
});

medir(document.querySelector("[data-carga]"), async (cuantas, juntas, forma) => {
  const elegida = forma.elements.ruta.selectedOptions[0], [ruta, metodo] = elegida.value.split(" ").reverse();
  const pide = metodo === "POST"
    ? { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ producto_id: 1, cliente: "Demo", cantidad: 1 }) }
    : { cache: "no-store" };
  const tiempos = [], inicio = performance.now();
  let faltan = cuantas, errores = 0;
  await Promise.all(Array.from({ length: Math.min(juntas, cuantas) }, async () => {
    while (faltan-- > 0) {
      const t = performance.now();
      try {
        const r = await fetch(ruta, pide);
        await r.arrayBuffer();
        if (r.ok) tiempos.push(performance.now() - t); else errores++;
      } catch { errores++; }
    }
  }));
  anotar(`${elegida.textContent}, ${juntas} a la vez`, tiempos, errores, performance.now() - inicio);
});

medir(document.querySelector("[data-ecos]"), async (conexiones, mensajes) => {
  const tiempos = [], abiertas = [];
  let errores = 0;
  // Una por una: el navegador frena muchas conexiones pendientes al mismo sitio.
  for (let i = 0; i < conexiones; i++) {
    const ws = vivo("/api/eco");
    if (await new Promise((listo) => { ws.onopen = () => listo(true); ws.onerror = () => listo(false); })) abiertas.push(ws); else errores++;
  }
  const inicio = performance.now();
  await Promise.all(abiertas.map((ws) => new Promise((listo) => {
    let van = 0, t;
    const manda = () => { t = performance.now(); ws.send(`hola ${van}`); };
    ws.onmessage = () => { tiempos.push(performance.now() - t); ++van < mensajes ? manda() : ws.close(); };
    ws.onclose = () => { errores += mensajes - van; listo(); };
    manda();
  })));
  anotar(`WebSockets, ${abiertas.length} abiertos`, tiempos, errores, performance.now() - inicio);
});
