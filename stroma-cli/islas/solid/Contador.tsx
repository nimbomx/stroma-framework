import { createSignal } from 'solid-js'

// Lee los datos como `props.desde`. Si los separas en `{ desde }`, dejan de actualizarse.
export default function Contador(props: { desde: number }) {
  const [n, setN] = createSignal(props.desde)
  return <button type="button" onClick={() => setN((n) => n + 1)}>Van {n()}</button>
}
