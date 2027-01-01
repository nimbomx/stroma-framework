# HTML y CSS nativos

Reglas para usar lo que el navegador ya sabe hacer antes de escribir JavaScript o agregar una biblioteca. Léela antes de hacer una ventana, un menú, un aviso, un formulario o una animación.

Lo nativo pesa menos y ya trae teclado, foco y nombre para lectores de pantalla.

## Cuándo usar algo nuevo

[Baseline](https://web.dev/baseline) dice en qué navegadores funciona cada cosa:

| Estado | Qué significa | Qué haces |
| --- | --- | --- |
| Amplia | En todos desde hace 30 meses o más | Úsala |
| Nueva | En la versión actual de todos | Úsala si la página sirve sin ella, o con otra salida para los demás |
| Limitada | Falta en alguno | Solo como mejora que nadie extraña, dentro de `@supports` |

No preguntes qué navegador es. Pregunta si sabe hacerlo: `@supports` en CSS, y en HTML una etiqueta que los demás ignoran.

## Reglas

| | Evita | Haz |
| --- | --- | --- |
| N1 | Una ventana hecha con `div` y z-index | `dialog`, con su nombre en `aria-labelledby` |
| N2 | `alert()`, `confirm()` y `prompt()` | `page::confirm` para preguntar, y un texto con `role="status"` para avisar |
| N3 | JavaScript para abrir y cerrar | `details`, `popover`, o un botón con `command` |
| N4 | Un calendario, una lista o un selector de color propios | `input` con su `type`, `select` y `datalist` |
| N5 | Validar solo con JavaScript | `required`, `type`, `min`, `maxlength` y `pattern`, con `:user-invalid` para el color. El servidor revisa siempre |
| N6 | JavaScript que mide o cambia clases por estado | `:has()`, `@container`, `position: sticky` y `aspect-ratio` |
| N7 | Una biblioteca para animar | `transition` con `@starting-style`, y View Transitions entre páginas |
| N8 | Dos hojas para claro y oscuro; Sass para anidar o para colores | `light-dark()`, reglas anidadas, `color-mix()` y variables |
| N9 | Cargar todas las imágenes, o que la página salte | `width` y `height` siempre. `loading="lazy"` en las que quedan abajo, nunca en la primera |
| N10 | Un formulario o un enlace que no sirve sin JavaScript | Primero funciona en el servidor, y luego se mejora |

## Preguntar antes de borrar

`page::confirm` escribe el botón y su ventana, sin JavaScript:

```rust stroma/tests/paginas.rs
let out = page::confirm("borrar-1", "Eliminar", "¿Eliminar «<b>»?", "No se puede deshacer.", "/borrar", &[("id", "1")]).into_string();
```

En un navegador actual es una ventana modal, con `command="show-modal"`. En uno anterior se abre como `popover`: se ve igual y no bloquea el resto. En los dos cierra con Escape, con «Cancelar» o al tocar afuera, y el foco vuelve al botón. `page::dialog` hace lo mismo con cualquier contenido.

Úsalo para lo que no se puede deshacer. Si se puede deshacer, hazlo y ofrece deshacerlo.

## Qué hay

El nombre de la primera columna es el de [web-features](https://github.com/web-platform-dx/web-features), de donde sale el estado.

| Nombre | Para | Estado |
| --- | --- | --- |
| `dialog` | Ventanas | Amplia |
| `invoker-commands` | Botones que abren y cierran un `dialog` sin JavaScript | Nueva |
| `dialog-closedby` | Cerrar al tocar afuera | Nueva |
| `popover` | Menús y paneles sobre la página | Nueva |
| `popover-hint` | Ayudas pequeñas | Nueva |
| `anchor-positioning` | Poner un panel junto a su botón | Nueva |
| `details-name` | Acordeones donde solo uno queda abierto | Nueva |
| `customizable-select` | Un `select` con tu aspecto | Limitada |
| `field-sizing` | Un `textarea` que crece con el texto | Nueva |
| `user-pseudos` | `:user-invalid`, que espera a que la persona escriba | Amplia |
| `input-date-time` | Fechas y horas | Amplia |
| `datalist` | Sugerencias al escribir | Limitada |
| `search` | La zona del buscador | Amplia |
| `progress` | Un avance | Amplia |
| `inert` | Apagar una parte de la página | Amplia |
| `has` | Estilo según lo que hay dentro | Amplia |
| `container-queries` | Estilo según el espacio de la pieza | Amplia |
| `subgrid` | Alinear lo de adentro con la cuadrícula de afuera | Amplia |
| `nesting` | Reglas dentro de reglas | Amplia |
| `cascade-layers` | Decidir qué hoja gana, con `@layer` | Amplia |
| `scope` | Estilos que no salen de una pieza | Nueva |
| `light-dark` | Un color para claro y otro para oscuro | Amplia |
| `contrast-color` | Letra legible sobre un color cualquiera | Nueva |
| `text-wrap-balance` | Títulos con renglones parejos | Amplia |
| `text-wrap-pretty` | Párrafos sin una palabra sola al final | Limitada |
| `viewport-unit-variants` | `dvh`, el alto real en teléfonos | Amplia |
| `starting-style` | Animar algo que aparece | Nueva |
| `view-transitions` | Pasar de una vista a otra | Nueva |
| `cross-document-view-transitions` | Pasar de una página a otra sin JavaScript | Nueva |
| `scroll-driven-animations` | Animar con el desplazamiento | Nueva |
| `interpolate-size` | Animar hasta `height: auto` | Limitada |
| `loading-lazy` | Imágenes que esperan | Amplia |
| `content-visibility` | No dibujar lo que está lejos | Nueva |
| `speculation-rules` | Preparar la página siguiente | Limitada |

Revisada con web-features 3.51.0. Las novedades se buscan cada semana.
