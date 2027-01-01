# AGENTS.md

Stroma es un framework en Rust para APIs, sitios y agentes, escrito para que lo usen agentes. Este repositorio se basta solo. Lee [skills/stroma/SKILL.md](skills/stroma/SKILL.md) antes de editar: dice qué guía abrir para cada tarea.

- El código manda. Si cambias algo que una guía explica, cambia la guía en el mismo commit. `cargo test -p ejemplos` compara los bloques, las rutas y los nombres.
- Una pieza nueva llega con su guía, su ejemplo, su fila en `docs/guias.tsv` y su tarea en el skill.
- Las guías cortas de `docs/` dicen lo que todos necesitan. Las de `docs/a-fondo/` contestan una pregunta por sección, y cada `## ` lleva debajo `<!-- busca: ... -->` con las palabras que alguien usaría, también en inglés. Sus ejemplos están en `ejemplos/tests/fondo/`.
- Los nombres de Stroma y los comentarios van en inglés. El dominio de los ejemplos y los textos, en español.
- No copies listas de funciones a una guía: escribe un comentario `///`.
- No subas bases `.sqlite`, `.env` ni contraseñas.
