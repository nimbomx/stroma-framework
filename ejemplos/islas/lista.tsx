import { Component, type ComponentType, type Key } from 'preact'
import { useRef } from 'preact/hooks'

type Datos = Record<string, unknown>
type Todas<D, P> = { datos: D[]; clave?: (dato: D) => Key; cada?: (dato: D) => Partial<P> } & Partial<Omit<P, 'dato'>>

const same = (a: Datos, b: Datos) => {
  const keys = Object.keys(a)
  return keys.length === Object.keys(b).length && keys.every((k) => Object.is(a[k], b[k]))
}

/**
 * Una lista que solo vuelve a dibujar las filas que cambiaron. Úsala en toda lista que cambie en pantalla.
 *
 *   type Fila = { dato: Producto; elegido: boolean; elegir: (id: number) => void }
 *   const Filas = lista(({ dato, elegido, elegir }: Fila) => (
 *     <li class={elegido ? 'elegido' : ''}><button type="button" onClick={() => elegir(dato.id)}>{dato.nombre}</button></li>
 *   ))
 *   <Filas datos={productos} cada={(p) => ({ elegido: p.id === actual })} elegir={setActual} />
 *
 * Llama a `lista` fuera de tus componentes, una sola vez.
 *
 * - `datos`: lo que se muestra. Cambia un dato con uno nuevo, `{ ...p, precio }`: si lo modificas por dentro, su fila no se entera.
 * - `clave`: lo que distingue a cada dato. Es su `id` si no dices otra cosa. Nunca su lugar en la lista.
 * - `cada`: lo que solo le toca a esa fila, con textos, números o sí y no. Así, elegir una no dibuja las demás.
 * - Lo demás llega igual a todas. Una función sirve para responder a la persona, no para decidir qué se dibuja.
 */
export function lista<P extends { dato: any }>(Fila: ComponentType<P>) {
  type D = P['dato']
  class Una extends Component<Datos> {
    override shouldComponentUpdate(next: Datos) {
      return !same(this.props, next)
    }
    override render(props: Datos) {
      return <Fila {...(props as unknown as P)} />
    }
  }
  return function Lista({ datos, clave = (d: D) => d.id, cada, ...rest }: Todas<D, P>) {
    const all: Datos = { ...rest }
    // A function that is written inside a component is new in each drawing. The rows get one that never changes and calls the latest...
    const latest = useRef(all)
    const fixed = useRef<Datos>({})
    latest.current = rest
    for (const k in all) {
      if (typeof all[k] === 'function') all[k] = fixed.current[k] ??= (...a: unknown[]) => (latest.current[k] as (...a: unknown[]) => unknown)(...a)
    }
    return <>{datos.map((d) => <Una key={clave(d)} dato={d} {...all} {...cada?.(d)} />)}</>
  }
}
