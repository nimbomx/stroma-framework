// Los datos de tu API. Los escribe `stroma types`: no lo cambies a mano, cambia el `#[data]` en Rust.
/** Lo que reciben la ruta, la página y la isla: una sola forma para las tres. */
export type Catalogo = {
  productos: Producto[]
}
export type Producto = {
  id: number
  nombre: string
  precio: number
  quedan: number
}
export type NuevoPedido = {
  renglones: Renglon[]
}
export type Renglon = {
  producto: number
  cuantos: number
}
export type Pedido = {
  id: number
  total: number
}
export {}
