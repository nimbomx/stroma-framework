---
name: stroma
description: Construir, cambiar o probar APIs, sitios y agentes con Stroma, el framework en Rust. Úsalo cuando la tarea toca su repositorio, un `impl` con `#[api]` o un proyecto que depende de `stroma` en su Cargo.toml.
---

# Stroma

Todas las rutas de aquí empiezan en la raíz del repositorio. En un proyecto aparte, `stroma guide NOMBRE` escribe la misma guía y `stroma guide ejemplo-NOMBRE` el ejemplo.

## Ruta

1. Encuentra tu tarea en la tabla y lee solo esa guía.
2. Copia el ejemplo más cercano. Todos compilan y tienen pruebas.
3. Después de cada cambio, `cargo test -p` con el paquete que tocaste.
4. Al terminar: `cargo test --all-features && cargo clippy --all-targets --all-features`. Reporta el resultado tal como salió.

¿No está tu tarea, o la guía no lo dice? `stroma docs paginar una lista` escribe solo la sección que contesta, también de las guías de `docs/a-fondo/`. Sin el comando, busca con `grep -rn "^## " docs`.

| Tarea | Lee | Copia de |
| --- | --- | --- |
| Empezar | `docs/inicio.md` | `stroma-cli/plantilla/src/main.rs` |
| Empezar un proyecto, o agregarle comandos y ajustes | `docs/comando.md` | `stroma-cli/plantilla/src/main.rs` |
| Subir un proyecto a otra versión de Stroma | `docs/versiones.md` | `CHANGELOG.md` |
| Dar a una persona un panel para encender, vigilar y publicar | `docs/panel.md` | `stroma-cli/src/panel/` |
| Compilar para Linux sin Docker, publicarlo por SSH o desde GitHub Actions | `docs/linux.md` | `stroma-cli/ci/linux.yml` |
| Instalarlo en un servidor con Docker, actualizarlo, regresar o restaurar una copia | `docs/instalar.md` | `stroma-cli/docker/` |
| Respaldar la base cifrada, y restaurarla | `docs/respaldos.md` | `ejemplos/tests/fondo/respaldos.rs` |
| Ver todas las piezas juntas, o medir en tu servidor | `docs/demo.md` | `stroma-cli/demo/src/lib.rs` |
| Decidir dónde va algo | `docs/arquitectura.md` | |
| Crear una API o un módulo | `docs/modulos.md` | `ejemplos/src/bin/tareas.rs` |
| Conectar una página, una app o un agente: formato, cookie, token y compresión | `docs/comunicacion.md` | `stroma/src/compress.rs` |
| Leer datos, validar, responder o dibujar HTML | `docs/peticiones.md` | `ejemplos/src/bin/mensajes.rs` |
| Hacer un formulario que no pierde lo escrito, con casillas | `docs/a-fondo/peticiones.md` | `ejemplos/tests/fondo/formularios.rs` |
| Llamar a otra empresa, recibir sus avisos firmados, cobrar o pedir permiso por OAuth | `docs/a-fondo/servicios.md` | `ejemplos/tests/fondo/servicios.rs` |
| Publicar OpenAPI o dar tu API a un agente | `docs/api.md` | `ejemplos/src/bin/tareas.rs` |
| Crear tablas, consultar o usar una transacción | `docs/datos.md` | `ejemplos/src/bin/mensajes.rs` |
| Explicar una migración y sus riesgos antes de correrla | `docs/datos.md` | `ejemplos/src/bin/ia/cambios.rs` |
| Juntar migraciones. Solo si la persona lo pide, o pide optimizar | `docs/a-fondo/optimizar.md` | `ejemplos/src/bin/ia/cambios.rs` |
| Trabajos en segundo plano o por horario | `docs/colas.md` | `ejemplos/src/bin/mensajes.rs` |
| Guardar archivos en una carpeta, en Cloudflare R2 o en Amazon S3 | `docs/archivos.md` | `ejemplos/src/bin/album.rs` |
| Mandar correos | `docs/correo.md` | `ejemplos/src/bin/acceso.rs` |
| Servir imágenes en el tamaño de cada pantalla | `docs/imagenes.md` | `ejemplos/src/bin/fotos.rs` |
| Preparar video para la web, o instalar FFmpeg | `docs/video.md` | `ejemplos/src/bin/fotos.rs` |
| Medir qué tan rápido abre una página | `docs/velocidad.md` | |
| Registro, sesiones, tokens o permisos | `docs/autenticacion.md` | `ejemplos/src/bin/sala.rs` |
| Crear la primera cuenta de una instalación | `docs/primer-acceso.md` | `stroma-cli/plantilla/src/lib.rs` |
| Guardar cifrada la clave de un servicio de cada cliente | `docs/secretos.md` | `ejemplos/tests/fondo/secretos.rs` |
| Traer cuentas de otro sistema con sus contraseñas | `docs/a-fondo/cuentas.md` | `ejemplos/tests/fondo/cuentas.rs` |
| Poner pantallas de entrar y registro | `docs/pantallas.md` | `ejemplos/src/bin/acceso.rs` |
| Dibujar o cambiar una página, sus textos o su estilo | `docs/interfaz.md` | `stroma-cli/demo/src/paginas.rs` |
| Que una página la use cualquier persona, y elegir sus etiquetas | `docs/accesibilidad.md` | `stroma-cli/plantilla/src/paginas.rs` |
| Una ventana, un menú, un aviso o una animación sin JavaScript | `docs/nativo.md` | `stroma/tests/paginas.rs` |
| Una parte de la página que cambia sola: Preact, Solid o JavaScript propio | `docs/islas.md` | `ejemplos/src/bin/mostrador.rs` |
| Título, meta tags, `robots.txt`, mapa del sitio y agentes que leen | `docs/encontrar.md` | `stroma-cli/plantilla/src/paginas.rs` |
| Cambiar los colores | `docs/apariencia.md` | `ejemplos/src/bin/acceso.rs` |
| Reaccionar a lo que pasa o avisar a otros procesos | `docs/eventos.md` | `ejemplos/src/bin/sala.rs` |
| Guardar resultados o limitar a una cuenta | `docs/cache.md` | `ejemplos/src/bin/sala.rs` |
| Mensajes en vivo con WebSockets | `docs/websockets.md` | `ejemplos/src/bin/sala.rs` |
| Arrancar, apagar, limitar por dirección, medir la salud o publicar en internet | `docs/programa.md` | `ejemplos/src/bin/mensajes.rs` |
| Abrir tu API como MCP: libre, con token o con login | `docs/herramientas.md` | `stroma-cli/demo/src/lib.rs` |
| Pedir algo a Claude, GPT, Gemini u OpenRouter | `docs/modelos.md` | `ejemplos/src/bin/tienda.rs` |
| Buscar textos por su significado, o un agente que conteste con ellos | `docs/embeddings.md` | `ejemplos/src/bin/ayuda.rs` |
| Probar con tu plan de ChatGPT, solo en tu máquina | `docs/suscripcion.md` | `ejemplos/src/bin/ensayo.rs` |
| Un agente, sus permisos y sus guardrails | `docs/agentes.md` | `stroma-cli/agente/src/ayudante.rs` |
| Un chat que escribe en vivo, un equipo o varios agentes a la vez | `docs/en-vivo.md` | `ejemplos/src/bin/tienda.rs` |
| Medir si un agente acierta | `docs/evals.md` | `stroma-cli/agente/src/ayudante.rs` |
| Ver funcionar agentes, evals, conectores y MCP sin una llave | `docs/agentes.md` | `ejemplos/src/bin/ia/main.rs` |
| Escribir pruebas | `docs/pruebas.md` | `ejemplos/tests/fondo/prestamos.rs` |
| Entender un error | `docs/errores.md` | |
| Cambiar la página 404 o la de los demás errores | `docs/a-fondo/errores.md` | `stroma-cli/src/404.html` |
| Cambiar lo que promete una pieza | `docs/diseno.md`, o `docs/diseno-ia.md` | |
| Cambiar la forma de una pieza | `docs/decisiones.md` | |

Para una firma exacta: `cargo doc -p stroma --all-features --no-deps`.

## Escribe esto

| Escribe | No |
| --- | --- |
| reglas en un `struct` sin HTTP | reglas dentro de una ruta |
| el guard en el montaje | una revisión en cada ruta |
| `sql!("... WHERE id = {id}")` | SQL armado con `format!` |
| `tx` dentro de `Db::tx` | la `Db` de afuera |
| `#[derive(Fail)]` y `?` | `.unwrap()` fuera de las pruebas |
| `Site::sheet` y `Page` para cada página | el `head` a mano |
| `page::confirm` antes de borrar | `confirm()` en JavaScript |
| `///` en cada ruta, herramienta y campo | una lista de funciones en una guía |

## Pregunta antes de

- Publicar o retirar contenido por MCP.
- Borrar una base, o correr una migración cuyo plan dice que borra datos.
- Juntar migraciones con `stroma optimize`: nunca por tu cuenta.
- Cambiar una migración que ya corrió: agrega otra.
