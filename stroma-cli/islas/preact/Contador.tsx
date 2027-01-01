import { useState } from 'preact/hooks'

export default function Contador({ desde }: { desde: number }) {
  const [n, setN] = useState(desde)
  return <button type="button" onClick={() => setN(n + 1)}>Van {n}</button>
}
