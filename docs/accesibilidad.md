# Accesibilidad y HTML semántico

Reglas para que una página la use cualquier persona, también con teclado, con lupa o con lector de pantalla. Léela antes de dibujar o cambiar una pantalla.

Un agente que navega lee el mismo árbol que un lector de pantalla, y un buscador lee las mismas etiquetas. Lo que haces aquí sirve para los tres.

La base es [WCAG 2.2](https://www.w3.org/TR/WCAG22/), nivel AA. WCAG 3 sigue en borrador: no lo uses para decidir.

## Reglas

Estas no son de gusto. `reglas/proyecto.md` puede cambiarlas, pero solo por algo mejor.

| | Haz |
| --- | --- |
| A1 | Contraste de 4.5 a 1 en el texto, y de 3 a 1 en letra grande, bordes de campos y foco |
| A2 | Todo funciona con teclado, en el orden en que se lee. El foco se ve, y una barra fija no lo tapa. Nunca un `tabindex` mayor que cero |
| A3 | Cada campo tiene su `label`, y cada botón y enlace un nombre que se entiende solo. Un `placeholder` no es una etiqueta |
| A4 | En teléfonos, campos con letra de 16 px o más y controles de 44 px. En ningún lado menos de 24 px |
| A5 | El color nunca es la única señal |
| A6 | Respeta `prefers-reduced-motion` y los modos claro y oscuro. La página se puede ampliar, y a 320 px de ancho no se mueve de lado |
| A7 | Enlaces para ir a otro lado, botones para hacer algo, y HTML antes que `aria`. Un `role` promete un teclado que tú tendrías que escribir |
| A8 | `lang` en `html`, y también en un trozo que está en otro idioma |
| A9 | Un `h1` por página, y los demás títulos sin saltar niveles. El nivel dice de qué forma parte; el tamaño lo pone el CSS |
| A10 | `header`, `nav`, un solo `main` y `footer`. Antes del menú, un enlace que salta al contenido. Si hay varios `nav`, cada uno con su `aria-label` |
| A11 | Cada `img` tiene `alt`: di lo que aporta. Si solo adorna, `alt=""`. Cada video tiene subtítulos |
| A12 | Un `id` no se repite, y lo que se nombra con `for`, `aria-labelledby` o `commandfor` existe |
| A13 | Un error dice en texto qué pasó, junto a su campo, con `aria-invalid`. Lo que aparece solo va en `role="status"`, y lo urgente en `role="alert"` |
| A14 | Entrar no exige memorizar ni resolver un acertijo: deja pegar la contraseña y pon `autocomplete`. No pidas dos veces el mismo dato. Si algo se arrastra, que también se pueda con un clic |

## La etiqueta correcta

| Para | Usa | No |
| --- | --- | --- |
| Algo que se entiende solo: una nota, un producto | `article` | `div` |
| Una parte con su título | `section` y su `h2` | `div` con letra grande |
| Una lista, también de tarjetas | `ul` u `ol` | varios `div` |
| Nombres con su valor | `dl` | una tabla de dos columnas |
| Datos con filas y columnas | `table`, con `caption` y `th scope` | una cuadrícula de `div` |
| Una fecha | `time datetime="2026-12-31"` | `span` |
| Una imagen con su pie | `figure` y `figcaption` | `div` |
| Varias opciones de una pregunta | `fieldset` y `legend` | un título suelto |
| El buscador | `search` | `div` con `role="search"` |

Los controles que ya trae el navegador están en `nativo`.

## Lo que Stroma ya hace

`Site::sheet` escribe `lang`, el enlace para saltar al contenido y la cabeza de la página. Tú pones el `main`, con el `id` que espera:

```rust stroma-cli/plantilla/src/paginas.rs
let pagina = self.sitio.sheet(p, html! { main id="contenido" class="card alone" { h1 { (p.title) } (cuerpo) } });
```

Las pantallas de acceso, el permiso de un agente, el panel y el demo cumplen estas reglas.

## Comprueba

`review` lee el HTML de una página y dice qué le falta, con el nombre de la regla. El proyecto nuevo trae la prueba: agrega ahí cada página.

```rust stroma-cli/plantilla/tests/plantilla.rs
for ruta in ["/"] {
    let r = web.get(ruta).send().await;
    assert_eq!((r.status, review(&r.text())), (200, vec![]), "{ruta}");
}
```

Revisa A2, A3, A6 a A12 y parte de `nativo` y `encontrar`, solo en lo que se ve en el HTML. No ve colores, tamaños ni si un texto tiene sentido. Por eso, además:

1. Recorre la página solo con el teclado: Tab, Enter, Espacio y Escape.
2. Pásale [axe](https://github.com/dequelabs/axe-core) o Lighthouse en claro y en oscuro.
3. Mírala a 320 px de ancho y ampliada a 200 %.
4. Lee solo los títulos y los enlaces: ¿se entiende de qué trata?

Que no haya errores no prueba que sea accesible. Dilo así cuando reportes.
