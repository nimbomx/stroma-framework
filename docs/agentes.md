# Agentes y guardrails

> **Experimental.** Se probó con respuestas de mentira y con un modelo abierto en una máquina, Qwen3 de 4B. Con la llave de una empresa, todavía no. Puede cambiar o fallar.

Un agente usa tus herramientas hasta terminar una tarea, con límites y permisos. Léela para crear uno o para decidir qué puede hacer.

## Verlo sin una llave

```sh
cargo run -p ejemplos --bin ia -- agente      # usa herramientas, pide permiso y no se queda dando vueltas
cargo run -p ejemplos --bin ia -- evals       # mide a uno cuidadoso y a uno que falla a propósito
cargo run -p ejemplos --bin ia -- conectores  # la misma pregunta a cuatro empresas, y una se cae
cargo run -p ejemplos --bin ia -- mcp         # lo que ve otro agente según sus permisos
```

Corren en una copia del repositorio de Stroma. Contesta un modelo simulado, con reglas escritas a mano, y lo demás es Stroma. Con `--real` los tres primeros usan [el que tú digas](modelos.md), también uno gratis en tu máquina.

## Crear uno

`stroma agent ayudante` escribe uno en tu proyecto, con sus evals:

```rust stroma-cli/agente/src/ayudante.rs
Agent::new(modelo, "Ayudas a una persona con esta aplicación. Usa las herramientas antes de afirmar algo. Responde en español, en una o dos frases.")
    .tools(herramientas)
    .guard(AskFirst)
    .guard(NoLoops(2))
```

`run` le da una tarea y devuelve un `Run`: el texto, cómo terminó, cada herramienta usada, los pasos y los tokens. Usa las mismas herramientas que tu [MCP](herramientas.md).

- `max_steps` y `max_tokens` se revisan antes de cada paso. Al principio son 12 pasos.
- `acting_for(Cx::new().with(yo).allow(permisos))` dice para quién trabaja. Las herramientas que esa persona no puede usar no existen para el modelo.

## Pedir permiso

`AskFirst` detiene al agente antes de una herramienta destructiva. El `Run` termina en `End::Waiting` y dice qué espera en `pending`. Con la decisión, sigue donde estaba:

```rust stroma/tests/agentes.rs
let u = e.resume(&t2, &[Decision::yes(&t.run.pending[0].id)]).await.unwrap();
```

`Run` es JSON. Guárdalo en tu base y la persona puede decidir otro día. `reply` sigue la conversación. Un `Run` guardado decide qué se ejecuta, así que no lo aceptes de un navegador.

## Guardrails

| Guardrail | Hace |
| --- | --- |
| `AskFirst` | Pide permiso para lo destructivo |
| `NoLoops(veces)` | Corrige al agente que repite la misma llamada |
| `Rule::new(&modelo, "...")` | Un modelo revisa cada respuesta contra una regla. Cuesta una pregunta más |

Para uno tuyo, escribe `impl Guardrail` con `input`, `tool` u `output`. Contesta `Verdict::Pass`, `Guide(texto)` para que el modelo corrija, `Ask(texto)` para preguntar a la persona o `Block(texto)` para terminar. Si revisas la respuesta final, devuelve `true` en `reviews` y nadie la oye antes.

Un guardrail no sustituye los permisos. Lo que nunca debe pasar, no lo pongas en el `Toolbox`, o revísalo en tus reglas.

## Conversaciones largas

Al pasar de `summarize_at` tokens, 100,000 si no lo cambias, el agente escribe un resumen y sigue desde ahí. Desde ese momento `messages` empieza con el resumen. Si enseñas la conversación en una página, guarda aparte lo que se dijo. Lo que importa va en tu base.

## Varios agentes

`agente.as_tool("nombre", "para qué sirve")` convierte a otro agente en una herramienta. Un especialista así no puede pedir permiso a la persona. Para un equipo o para trabajar a la vez, mira [en-vivo.md](en-vivo.md).

Un guardrail lee el texto de la persona, no sus imágenes.

**Más a fondo:** guardar conversaciones, respaldo, costo, textos ajenos, en [a-fondo/ia.md](a-fondo/ia.md).
