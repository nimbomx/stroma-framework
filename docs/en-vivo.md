# Agentes en vivo y en equipo

> **Experimental.** Nadie lo ha probado todavía con una llave real, solo con respuestas de mentira. Puede cambiar o fallar.

Enseña lo que un agente escribe mientras lo escribe, y reparte un trabajo entre varios. Léela para un chat o para una tarea que no cabe en un solo agente. El código está en `ejemplos/src/bin/tienda.rs`.

## Ver lo que hace

`watch` recibe cada cosa que pasa. Aquí sale a una sala, y las páginas lo reciben por [WebSocket](websockets.md):

```rust ejemplos/src/bin/tienda.rs
let aviso = match e {
    Event::Turn => "borra:".into(),
    Event::Text(t) => format!("texto:{t}"),
    Event::Tool(t) => format!("usa:{t}"),
};
```

- `Turn`: el modelo empieza a escribir. Lo anterior era un paso, así que la página puede borrarlo.
- `Text`: el siguiente pedazo.
- `Tool`: quiere usar una herramienta.

`grouped(80, f)` junta los pedazos para no mandar un mensaje por palabra. Envía siempre el texto completo al final, porque el último pedazo puede no llegar:

```rust ejemplos/src/bin/tienda.rs
let r = vendedor(m).watch(mira).reply(antes, pregunta).await?;
```

Hazlo en un trabajo de la [cola](colas.md): así la respuesta sigue aunque la persona cierre la página.

Si tu función contesta `false`, se corta la conexión con la empresa y el `Run` termina en `End::Stopped`. La conversación sirve para seguir después. Si un guardrail revisa la respuesta, no sale ningún pedazo: solo el texto aprobado.

## Un equipo

Cada miembro contesta, o deja el trabajo a otro con una nota. Empieza el primero:

```rust ejemplos/src/bin/tienda.rs
Team::new().member("ventas", "Precios y pedidos nuevos.", vendedor(m)).member(
    "garantias",
    "Productos rotos y devoluciones.",
    Agent::new(m, "Resuelves quejas."),
)
```

`run`, `reply` y `resume` funcionan como en un agente y devuelven un `TeamRun`, que también es JSON. `max_passes` limita cuántas veces cambia de manos. Quien recibe ve la petición y la nota, no la conversación anterior.

## Varios a la vez

`together` corre trabajos con un máximo a la vez y devuelve los resultados en orden. Si uno falla, los demás siguen:

```rust ejemplos/src/bin/tienda.rs
let respuestas = together(4, quienes.iter().map(|a| a.run(contrato))).await;
```
