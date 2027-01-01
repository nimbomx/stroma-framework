import { useState } from 'preact/hooks'
import { cambiar, carrito, type EnCarrito } from './carrito'
import type { NuevoPedido, Pedido } from './datos'
import { lista } from './lista'
import './carrito.css'

const Filas = lista(({ dato, quitar }: { dato: EnCarrito; quitar: (p: EnCarrito) => void }) => (
  <li>{dato.cuantos} × {dato.nombre} <button type="button" onClick={() => quitar(dato)}>Quitar {dato.nombre}</button></li>
))

export default function Carrito() {
  const [aviso, setAviso] = useState('')
  const total = carrito.value.reduce((t, p) => t + p.precio * p.cuantos, 0)
  const pedir = async () => {
    const pedido: NuevoPedido = { renglones: carrito.value.map((p) => ({ producto: p.id, cuantos: p.cuantos })) }
    const r = await fetch('/api/pedidos', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(pedido) })
    // El servidor dice por qué no se pudo, en palabras para la persona.
    if (!r.ok) return setAviso((await r.json()).detail)
    const { id }: Pedido = await r.json()
    carrito.value = []
    setAviso(`Pedido ${id} guardado`)
  }
  return (
    <div class="carrito">
      <ul><Filas datos={carrito.value} quitar={(p) => cambiar(p, -1)} /></ul>
      <p>Total: ${total}</p>
      <button type="button" class="primary" disabled={total === 0} onClick={pedir}>Hacer pedido</button>
      <p role="status">{aviso}</p>
    </div>
  )
}
