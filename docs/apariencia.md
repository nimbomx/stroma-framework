# Apariencia

Cómo se ven el inicio de sesión, el permiso de un agente y el panel. Léela para poner los colores de tu proyecto o para dibujar una página con los mismos controles.

Esta guía dice con qué se dibuja. Qué conviene dibujar está en [interfaz](interfaz.md).

Si no cambias nada, llevan los colores y las medidas de la interfaz de Blood. No usan JavaScript y siguen el modo claro u oscuro del sistema.

## Pon tus colores

```rust ejemplos/src/bin/acceso.rs
Theme { light: Palette { accent: 0x1d4ed8, ..Palette::LIGHT }, dark: Palette { accent: 0x3b82f6, ..Palette::DARK }, ..Theme::default() }
```

Dáselo a `Screens::theme`, a `Login::theme` y a `Setup::theme`.

- La letra del botón principal se elige sola, blanca o casi negra, según cuál se lea mejor sobre `accent`.
- Para un solo aspecto, pon la misma paleta en `light` y en `dark`.
- `font` cambia la letra. `extra` es CSS que va al final. Para una letra tuya, sirve el archivo desde una ruta y pon su `@font-face` en `extra`. En tus páginas, la política de seguridad necesita `font-src 'self'`.

## Una página tuya

Sirve `Theme::css` desde una ruta y enlázala. Los botones, campos y casillas ya salen con estilo. Estas clases dan el resto:

| Clase | Dónde | Qué hace |
| --- | --- | --- |
| `card` | contenedor | tarjeta; con `alone`, centrada y sola en la página |
| `field` | `label` | un `span` con el nombre y su campo |
| `primary`, `ghost` | botón | la acción principal, y una discreta |
| `button` | enlace | se ve como botón |
| `actions` | contenedor | una fila de botones |
| `links` | párrafo | enlaces al pie de una tarjeta |
| `callout` | párrafo | un aviso de error |
| `callout done` | caja | un aviso de que algo salió bien |
| `check` | `label` | una casilla con su texto |
| `switches`, `switch` | contenedor y `label` | una lista de interruptores |

Para CSS propio usa sus variables, como `var(--accent)` o `var(--space-md)`. Copia de `stroma-cli/demo/src/paginas.rs`.
