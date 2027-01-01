import { useEffect, useState } from 'preact/hooks'
import { cambiar, carrito } from './carrito'
import type { Catalogo, Producto } from './datos'
import { lista } from './lista'
import { vivo } from './vivo'

type Fila = { dato: Producto; van: number; agregar: (p: Producto) => void }

const Filas = lista(({ dato, van, agregar }: Fila) => (
  <li>
    <span>{dato.nombre}, ${dato.precio}</span>
    <span class="muted">Quedan {dato.quedan}</span>
    <button type="button" disabled={van >= dato.quedan} onClick={() => agregar(dato)}>Agregar {dato.nombre}</button>
  </li>
))

/** Empieza con lo mismo que dibujó el servidor, y sigue en vivo. */
export default function Productos(inicial: Catalogo) {
  const [productos, setProductos] = useState(inicial.productos)
  useEffect(() => vivo<Producto>(
    '/api/productos/vivo',
    (nuevo) => setProductos((antes) => antes.map((p) => (p.id === nuevo.id ? nuevo : p))),
    async () => {
      const r = await fetch('/api/productos')
      if (r.ok) setProductos(((await r.json()) as Catalogo).productos)
    },
  ), [])
  const van = (id: number) => carrito.value.find((p) => p.id === id)?.cuantos ?? 0
  return <ul class="productos"><Filas datos={productos} cada={(p) => ({ van: van(p.id) })} agregar={(p) => cambiar(p, 1)} /></ul>
}
