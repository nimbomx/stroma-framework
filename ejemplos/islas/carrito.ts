import { signal } from '@preact/signals'
import type { Producto } from './datos'

export type EnCarrito = Producto & { cuantos: number }

/** Lo que lleva la persona. Las islas que lo importan ven el mismo. */
export const carrito = signal<EnCarrito[]>([])

/** Suma o quita `n`. Cada cambio crea un dato nuevo, para que la lista sepa qué fila dibujar. */
export function cambiar(producto: Producto, n: number) {
  const hay = carrito.value.find((p) => p.id === producto.id)
  const todos = hay ? carrito.value.map((p) => (p === hay ? { ...p, cuantos: p.cuantos + n } : p)) : [...carrito.value, { ...producto, cuantos: n }]
  carrito.value = todos.filter((p) => p.cuantos > 0)
}
