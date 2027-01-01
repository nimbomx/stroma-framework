# Islas

Una isla es la parte de una página que lleva JavaScript, dentro de una página que dibuja el servidor. Léela cuando una pantalla tenga que cambiar sola o responder sin recargar. Actívala con `stroma add preact`, o con `stroma add solid`.

Una página sin islas no pide JavaScript. Antes de hacer una, revisa [nativo.md](nativo.md): ventanas, menús, avisos y formularios no la necesitan. Un carrito, un tablero en vivo o un editor sí.

## Qué necesito, qué uso
<!-- busca: qué componente usar, tabla, grid, lista, carrito, buscador, filtro, tiempo real, dashboard, component, table, list, live update, island, server side rendering, ssr, react, frontend -->

| Lo que necesitas | Qué usas |
| --- | --- |
| Mostrar algo: un artículo, una ficha, una tabla que se lee | Solo el servidor. Ninguna isla |
| Páginas, filtros u orden que pueden recargar | Solo el servidor, con un `<form method="get">` y [`limit`](a-fondo/datos.md) en la consulta |
| Guardar un formulario | Solo el servidor, con un `<form method="post">`. Mira [nativo.md](nativo.md) |
| Una ventana, un menú, algo que se abre y se cierra | HTML, sin isla: [nativo.md](nativo.md) |
| Una lista o tabla que cambia sin recargar | Una isla con `lista` |
| Datos en vivo, que cambian para todos | Una isla con `lista` y `vivo`, y un [WebSocket](websockets.md) |
| Dos partes de la página que comparten algo, como un carrito | Dos islas y un archivo con una `signal` |
| Un editor, un mapa, una gráfica que se toca | Una isla con una biblioteca de React o de JavaScript |
| Una pantalla entera de trabajo, como un tablero | Una isla grande. La página pone título, menú y los primeros datos |

El servidor siempre pone los primeros datos. La isla empieza con ellos y no los vuelve a pedir para abrir.

## Hacer una

`stroma add preact` crea `islas/`, y cada archivo que empieza con mayúscula es una isla. Los demás son para compartir.

```sh
cd islas
npm ci
npm run build    # npm run dev construye otra vez con cada cambio; recarga la página
```

Node 22.12 o posterior hace falta para construir, no para servir. Publica `islas/dist` junto al programa. Si la dejas en otro lugar, dilo en `ISLAS`.

El servidor pone la isla en la página:

```rust ejemplos/src/bin/mostrador.rs
(ISLAS.show("Carrito", &(), When::Load, html! { p { "Para pedir aquí hace falta JavaScript. También puedes llamar al 951 000 0000." } }))
```

| Parte | Qué es |
| --- | --- |
| `"Carrito"` | El archivo `islas/Carrito.tsx`, sin su terminación |
| Los datos | Lo que recibe el componente, con cualquier tipo que se escriba en JSON. La persona puede leerlos: no pongas secretos |
| `When::Load` | Al abrir. `Idle` espera a que el navegador termine, y `Visible`, a que la persona se acerque |
| Lo último | Lo que dibuja el servidor. Se queda si no hay JavaScript o el archivo no llega, y es lo que leen buscadores y agentes |

Dale a lo último el mismo alto que a la isla, o la página salta cuando abre. Lo que alguien vendría a buscar, como un precio o un texto, va en la página o ahí, no solo en la isla.

## De la base a la isla, y en vivo
<!-- busca: ejemplo completo, end to end, fullstack, backend y frontend, hidratar, hydration, websocket, tipos, typescript, types, fetch, props -->

El ejemplo es un mostrador: el servidor dibuja los productos, y cuando alguien compra, todos ven cuántos quedan. Una sola forma de datos recorre todo:

```rust ejemplos/src/bin/mostrador.rs
/// Lo que reciben la ruta, la página y la isla: una sola forma para las tres.
#[data]
pub struct Catalogo {
    pub productos: Vec<Producto>,
}
```

**1. La página** pide los datos una vez, los dibuja y se los da a la isla. Aquí `tabla` es HTML normal:

```rust ejemplos/src/bin/mostrador.rs
(ISLAS.show("Productos", &catalogo, When::Load, tabla(&catalogo)))
```

**2. Una ruta** da lo mismo, para cuando la isla necesite ponerse al día:

```rust ejemplos/src/bin/mostrador.rs
    #[get("/api/productos")]
    async fn productos(&self) -> Result<Catalogo, Fallo> {
        self.tienda.catalogo().await
    }
```

**3. Los tipos** pasan de Rust a la isla con `stroma types`, que escribe `islas/datos.d.ts` con los `#[data]` de tus rutas. Si quitas un campo en Rust, `npm run build` dice qué isla lo usaba. Córrelo cuando cambien, y sube el archivo. Lo que solo una página le da a su isla no está en ninguna ruta: agrégalo con `App::shares`, como `.shares::<Semana>()`. `stroma types --check` avisa en tus pruebas si se quedó atrás.

**4. La isla** empieza con lo que dibujó el servidor y sigue sola:

```tsx ejemplos/islas/Productos.tsx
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
```

`vivo` viene en `islas/vivo.ts`: escucha un [WebSocket](websockets.md) y se conecta otra vez si se cae. Espera JSON, así que publica con `publish_json`: con otro texto avisa en la consola y no cambia nada. Cada vez que abre pide la lista, porque pudo perderse un cambio.

**5. Al guardar**, la regla publica lo que cambió, después de que la base lo aceptó:

```rust ejemplos/src/bin/mostrador.rs
        for p in cambios {
            self.avisos.publish_json(SALA, &p).await?;
        }
```

La isla manda qué quiere y cuánto, nunca el precio. El servidor revisa todo otra vez, y `fetch` ya lleva la sesión. Tus páginas necesitan `script-src 'self'; connect-src 'self'` en su cabecera `content-security-policy`; `stroma add` lo pone.

Para verlo: `cd ejemplos/islas && npm ci && npm run build`, luego `cargo run -p ejemplos --bin mostrador -- serve`, y abre dos ventanas.

## Compartir datos entre dos islas
<!-- busca: estado global, store, signals, señales, carrito, shared state, context, redux -->

Un archivo que las dos importan, con una señal:

```tsx ejemplos/islas/carrito.ts
export const carrito = signal<EnCarrito[]>([])
```

`carrito.value` lee, y la isla se vuelve a dibujar cuando cambia. Para cambiarla, dale un valor nuevo. En Solid es `export const [carrito, setCarrito] = createSignal([])`. Vive mientras la página está abierta: lo que deba durar se guarda en el servidor.

## Listas
<!-- busca: lista lenta, tabla grande, muchas filas, muchos registros, key, memo, map, slow list, large table, re-render, virtualizar -->

Preact vuelve a dibujar todas las filas aunque cambie una. En una lista de 1,000, eso casi duplica el tiempo. Por eso `stroma add preact` deja `islas/lista.tsx`, ya afinada. **Úsala en toda lista que cambie en pantalla**, en lugar de `.map()`:

```tsx ejemplos/islas/Productos.tsx
type Fila = { dato: Producto; van: number; agregar: (p: Producto) => void }

const Filas = lista(({ dato, van, agregar }: Fila) => (
  <li>
    <span>{dato.nombre}, ${dato.precio}</span>
    <span class="muted">Quedan {dato.quedan}</span>
    <button type="button" disabled={van >= dato.quedan} onClick={() => agregar(dato)}>Agregar {dato.nombre}</button>
  </li>
))
```

Y dentro del componente:

```tsx ejemplos/islas/Productos.tsx
<ul class="productos"><Filas datos={productos} cada={(p) => ({ van: van(p.id) })} agregar={(p) => cambiar(p, 1)} /></ul>
```

Ya hace sola dos cosas: distingue cada fila por su `id`, y no la dibuja otra vez si recibe lo mismo, aunque escribas la función ahí mismo. Tres dependen de ti:

- **Un dato que cambia es uno nuevo:** `{ ...p, precio }`, no `p.precio = 5`. Los demás se quedan como están.
- **Lo que es de una sola fila va en `cada`**, con textos, números o sí y no. Si pasas el carrito entero a todas, agregar uno las dibuja todas.
- **Una función responde a la persona.** Si decide qué se ve, su resultado va en `cada`.

Con muchos miles de filas, afinar no basta: crear 1,000 ya tarda 0.3 s en un teléfono lento. Pagina en el servidor.

## Preact o Solid
<!-- busca: react, solidjs, vue, svelte, cuál framework, peso, bundle size, librería de interfaz -->

Usa Preact. Solid está para quien ya lo prefiere: no gana velocidad.

| | Preact 11 | Solid 2.0 |
| --- | --- | --- |
| Un formulario, en brotli | 5 KB | 13 KB |
| Una tabla de 1,000 filas, en brotli | 6 KB, con `lista` | 21 KB |
| Cambiar 10 filas de 1,000 | 23 ms con `lista`, 34 ms sin ella | 21 ms |
| Elegir una fila de 1,000 | 2 ms con `lista`, 10 ms sin ella | 2 ms |
| Bibliotecas | Las suyas y muchas de React, que se instalan y se importan igual | Las que ya pasaron a Solid 2 |

Medido en diciembre de 2026 en Chromium, con el procesador cuatro veces más lento. Entre corridas cambia unos 3 ms. En Solid, lee el `CHEATSHEET.md` que trae `solid-js` antes de escribir: no es React ni Solid 1.

Los dos pueden estar en un proyecto: corre el otro `stroma add`, y nombra sus islas `Tabla.solid.tsx` o `Tabla.preact.tsx`. Una página con islas de los dos baja las dos bibliotecas, así que pesa la suma, y una señal de uno no la ve el otro.

Otra biblioteca también entra: un archivo como `Mapa.js` que exporte por defecto `mount(el, datos)` y regrese cómo cerrarse.

## Probar
<!-- busca: probar una isla, test, playwright, navegador, safari -->

Sin construir, `Islands::show` deja lo del servidor, así que las pruebas de tus páginas no necesitan Node. Se probó en Chromium, Firefox y WebKit, el motor de Safari. En Safari mismo, no.
