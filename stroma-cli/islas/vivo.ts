/** Escucha una ruta de WebSocket y se vuelve a conectar sola. `alAbrir` corre en cada conexión: ahí pide lo que pudo cambiar mientras no oía. */
export function vivo<Dato>(ruta: string, alLlegar: (dato: Dato) => void, alAbrir: () => void) {
  let socket: WebSocket
  let otra = 0
  let fallos = 0
  const abrir = () => {
    socket = new WebSocket(ruta)
    socket.onopen = () => { fallos = 0; alAbrir() }
    socket.onmessage = (e) => {
      let dato: Dato
      try { dato = JSON.parse(e.data) } catch { return console.error(`${ruta} mandó algo que no es JSON. Usa publish_json. Llegó:`, e.data) }
      alLlegar(dato)
    }
    // Cada vez espera más, hasta medio minuto, y no todas las páginas a la vez.
    socket.onclose = () => { otra = window.setTimeout(abrir, Math.min(30_000, 1000 * 2 ** fallos++) * (0.5 + Math.random() / 2)) }
  }
  abrir()
  return () => {
    clearTimeout(otra)
    socket.onclose = null
    socket.close()
  }
}
