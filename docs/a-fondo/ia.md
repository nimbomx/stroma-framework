# Agentes y modelos, a fondo

Guardar conversaciones, cambiar de empresa, gastar menos y probar. Cada sección se lee sola. Lo básico está en [modelos.md](../modelos.md) y [agentes.md](../agentes.md).

## Elegir entre una pregunta y un agente
<!-- busca: agent vs prompt when to use llm extract say workflow cuándo usar agente -->

| Necesitas | Usa |
| --- | --- |
| Un texto | `Model::say` |
| Un dato de un tipo tuyo | `Model::extract` |
| Pasos que ya conoces | Tu código, con una pregunta en cada paso |
| Que el modelo decida qué herramienta usar y cuándo terminar | `Agent::run` |

Empieza por arriba. Cada fila de abajo cuesta más, tarda más y es más difícil de probar.

## Guardar una conversación
<!-- busca: chat history memory persist conversation resume session database historial memoria continuar -->

`Run` es JSON. Guárdalo al terminar y continúalo con `reply`, hoy o en un mes:

```rust ejemplos/tests/fondo/ayuda.rs
let previa: Option<Guardada> = sql!("SELECT estado FROM charlas WHERE persona = {persona}").opt(db).await?;
let r = match &previa {
    Some(g) => agente.reply(&g.estado, texto).await?,
    None => agente.run(texto).await?,
};
```

- Busca la conversación por la persona de la sesión, no solo por un id que llegue de la página.
- Un `Run` guardado dice qué herramientas están pendientes. No lo aceptes del navegador.
- Para enseñarla en una página, guarda aparte lo que se dijo: una conversación larga se resume sola y `messages` cambia.
- Son datos de personas. Decide cuánto tiempo los guardas y bórralos.

Si guardaste una charla como texto, ármala otra vez con `Message::user` y `Message::assistant`.

## Contestar sin tener esperando a la petición
<!-- busca: background job slow model timeout stream async cola esperar respuesta lenta -->

Un agente puede tardar minutos, y una petición se corta a los 30 segundos. Deja la pregunta en un [trabajo](colas.md), contesta 202 y manda el texto por WebSocket: [en-vivo.md](../en-vivo.md) tiene el camino completo.

Pon `unique` con el id de la conversación. Sin eso, dos mensajes seguidos corren a la vez y el segundo pisa al primero.

Si el trabajo se repite, el agente empieza de nuevo y sus herramientas corren otra vez. Hazlas de modo que repetirlas no dañe.

## Tener otra empresa de respaldo
<!-- busca: fallback provider outage 503 rate limit openai anthropic gemini redundancy respaldo caída -->

`or` agrega un segundo modelo. Entra si el primero está saturado o caído, y no si la petición está mal o la llave no sirve:

```rust ejemplos/tests/fondo/ayuda.rs
assert_eq!(Model::new(Caido(Reason::Down)).or(respaldo()).say("Hola").await.unwrap(), "Aquí estoy.");
```

Dos modelos no contestan igual. Corre tus [evals](../evals.md) con los dos antes de confiar en el segundo.

## Conectar una empresa que no está
<!-- busca: custom provider local model ollama vllm own server implement propio servidor modelo local -->

Si habla Chat Completions, basta `OpenRouter::new(llave, modelo).url(...)`. Si no, escribe un `Provider`: una función que recibe la petición y devuelve la respuesta o un `Fault`.

```rust ejemplos/tests/fondo/ayuda.rs
impl Provider for Caido {
    async fn answer(&self, _: &Request, _: &mut Ear<'_>) -> Result<Answer, Fault> {
```

## Corregir una respuesta antes de que salga
<!-- busca: guardrail output filter moderation policy block validate answer filtro regla respuesta -->

```rust ejemplos/tests/fondo/ayuda.rs
async fn output(&self, text: &str, _: &[Done]) -> Verdict {
    if text.contains('$') { Verdict::Guide("No des precios. Di que están en la página del libro.".into()) } else { Verdict::Pass }
}
fn reviews(&self) -> bool {
    true
}
```

- `Guide` hace que el modelo lo intente otra vez con tu nota. `Block` termina.
- Con `reviews` en `true`, nadie ve la respuesta mientras se escribe.
- Es una ayuda, no un permiso. Si una herramienta no debe usarse, no se la des.

## Que un texto ajeno no dé órdenes
<!-- busca: prompt injection security untrusted input jailbreak email document inyección seguridad -->

Un correo, una página o un archivo pueden traer instrucciones escritas para tu agente. No hay una frase que lo evite. Limita lo que puede pasar:

- Da a cada agente solo las herramientas de su tarea.
- Lo que no se puede deshacer pide permiso, con `AskFirst`.
- La herramienta revisa para quién trabaja con lo que pusiste en `acting_for`. No confíes en un id que escriba el modelo.
- No juntes en un agente leer textos ajenos, ver datos privados y mandar algo afuera.
- Lo que escribe el modelo es texto de un extraño: dibújalo con maud, que lo escapa.

`stroma::evals::attacks` prueba algunos intentos conocidos.

## Gastar menos
<!-- busca: cost tokens budget limit pricing usage cheaper max_tokens costo presupuesto ahorrar -->

`max_steps` y `max_tokens` ponen un tope a cada tarea:

```rust ejemplos/tests/fondo/ayuda.rs
Agent::new(modelo, "Ayudas con la biblioteca. Si no sabes algo, dilo.").guard(SinPrecios).max_steps(6).max_tokens(40_000)
```

- `usage`, en el `Run`, dice lo gastado, y `models` lo separa por el modelo que contestó, para ponerle precio. OpenRouter dice lo que cobró: está en `Usage::cost`, y `Usage::dollars` lo da en dólares. Las demás empresas no lo dicen, y queda en `None`. Súmalo por persona y corta con `Cache::limit` o con tu tabla.
- Usa un modelo pequeño para clasificar o extraer, y el grande donde tus evals digan que hace falta.
- Una herramienta que devuelve una tabla entera se paga en cada paso que sigue. Devuelve pocas filas y un modo de pedir más.

## Escribir una buena herramienta
<!-- busca: tool design description function calling mcp arguments errors herramienta descripción -->

- El comentario `///` dice qué hace y cuándo usarla. El modelo no ve tu código.
- Pocas y con nombres distintos. Dos parecidas lo confunden.
- El error dice qué hacer después, como «No hay una tarea con ese id. Usa `lista` para ver las que hay».
- Pide lo que el modelo ya sabe. Si necesita un id, dale antes una herramienta que lo encuentre.

## Probar sin pagar
<!-- busca: test agent mock model script offline deterministic prueba guion -->

`Model::script` contesta lo que escribas, en orden. Sirve para probar todo lo que rodea al modelo:

```rust ejemplos/tests/fondo/ayuda.rs
let modelo = Model::script([Answer::say("Hola, Ana."), Answer::say("Cuesta $100."), Answer::say("El precio está en su página.")]);
```

Para un paso con herramienta usa `Answer::call`. Un guion no dice si el modelo de verdad contesta bien. Eso lo dicen las [evals](../evals.md).

## Cuando el modelo falla
<!-- busca: error handling fault busy key refused reason retry llm error manejar fallo -->

`Fault` trae `reason` y `detail`. En un trabajo, intenta más tarde solo lo que se arregla solo:

```rust ejemplos/tests/fondo/ayuda.rs
if f.is_temporary() { Failed::retry(f) } else { Failed::discard(f) }
```

Si una de tus herramientas contesta un `Problem` de 500 en adelante, como cuando la base no respondió, la tarea termina con `Reason::Tool`. El modelo no lo ve, porque no puede arreglarlo e inventaría una salida. Un 404 o un 422 sí le llega, y busca otro camino. Si un servicio caído no debe detenerlo, contesta `Reply::error` con lo que puede hacer.

Al repetir la tarea, las herramientas que ya corrieron pueden correr otra vez. Las que guardan algo necesitan una llave que no se repita.

Un agente que no terminó no es un fallo. Mira `end`: `Waiting` espera un permiso, `Steps` y `Tokens` llegaron a su tope, `Blocked` lo paró un guardrail y `Refused` fue el modelo. `detail` es para tu registro. No se lo enseñes a la persona.
