# plantilla

Un proyecto de Stroma, el framework para APIs, sitios y agentes.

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

| Archivo | Qué tiene |
| --- | --- |
| `src/lib.rs` | El módulo raíz: monta los demás y sus guards |
| `src/paginas.rs` | Las páginas para personas, `robots.txt` y el mapa del sitio |
| `src/notas.rs` | Un módulo de ejemplo |
| `src/ajustes.rs` | Lo que cambia entre tu máquina y el servidor |
| `src/main.rs` | Los comandos, con los tuyos |

Los nombres del dominio y los textos van en español. No subas `.env`.

Antes de correr una migración, lee `stroma db migrate --plan`. `stroma optimize` es solo para cuando la persona pide optimizar: no lo corras ni lo sugieras por tu cuenta.
