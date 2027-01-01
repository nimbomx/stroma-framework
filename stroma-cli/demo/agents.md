# tienda_demo

La tienda de demostración de Stroma, el framework para APIs, sitios y agentes. Usa casi todas sus piezas, para copiar de ellas.

Antes de editar, corre `stroma guide` y lee la guía de tu tarea con `stroma guide NOMBRE`.

Antes de tocar una página, un texto o un estilo, lee `reglas/proyecto.md` y las reglas que toquen. Manda el primero, que es de este proyecto.

| Reglas | Para |
| --- | --- |
| `reglas/base/interfaz.md` | El aspecto, los textos y cómo se comporta una página |
| `reglas/base/accesibilidad.md` | Que la use cualquier persona: etiquetas, teclado, títulos y nombres |
| `reglas/base/nativo.md` | Ventanas, menús, formularios y animaciones con HTML y CSS antes que JavaScript |
| `reglas/base/encontrar.md` | Que la encuentren buscadores y agentes: títulos, direcciones, `robots.txt` y mapa |

```sh
stroma test                      # después de cada cambio
stroma check                     # al terminar
stroma --help                    # los comandos del proyecto
stroma module facturas factura   # un módulo nuevo: tabla, reglas y rutas
```

| Archivo | Qué enseña | Guía |
| --- | --- | --- |
| `src/lib.rs` | Montar los módulos, sus puertas y sus permisos | `arquitectura` |
| `src/tienda.rs` | Datos, transacciones, un trabajo en segundo plano y herramientas para agentes | `datos`, `colas`, `herramientas` |
| `src/sala.rs` | Un chat por WebSocket | `websockets` |
| `src/cuenta.rs` | Una página privada que cambia en vivo | `pantallas` |
| `src/medir.rs` | Las rutas para medir, y la página de llamadas simultáneas | |
| `src/paginas.rs` | Lo que comparten las páginas | `apariencia` |
| `src/ajustes.rs` y `src/main.rs` | Los ajustes y los comandos | `comando` |

Para quitar una pieza, borra su archivo y su línea en `app`, `tablas` y `paginas.rs`. El compilador dice qué falta. Una base que ya tiene tablas conserva las de la pieza que quitaste.

Los nombres del dominio y los textos van en español. No subas `.env`.

Antes de correr una migración, lee `stroma db migrate --plan`. `stroma optimize` es solo para cuando la persona pide optimizar: no lo corras ni lo sugieras por tu cuenta.
