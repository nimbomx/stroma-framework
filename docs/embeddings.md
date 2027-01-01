# Buscar por significado

> **Experimental.** Nadie lo ha probado todavía con una llave real, solo con respuestas de mentira. Puede cambiar o fallar.

Encuentra textos por lo que quieren decir y dáselos a un agente para que conteste con ellos. Léela cuando buscar por palabras no alcanza. Enciende la característica `ai`.

## Guardar y buscar

`Embedder` convierte un texto en un vector, y `Library` guarda los vectores en tu base, sin otro servicio. Agrega `library::migrations()` a tus tablas:

```rust ejemplos/src/bin/ayuda.rs
let textos = Library::new(db, "ayuda", mide);
textos.put(&TEXTOS).await?;
```

`put` recibe pares de `(id, texto)`. Solo mide lo que cambió, porque medir cuesta. `search` devuelve los más parecidos, y `forget` los quita.

Cada estante, aquí `"ayuda"`, está aparte. Dale uno a cada cliente si unos no deben ver los textos de otros.

## Dárselo a un agente

```rust ejemplos/src/bin/ayuda.rs
/// Busca en los textos de la tienda. Úsala antes de contestar.
#[tool(read_only)]
async fn buscar(&self, pregunta: String) -> Result<Vec<String>, Problem> {
    Ok(self.textos.search(&pregunta, 2).await?.into_iter().map(|t| t.text).collect())
}
```

Lo que encuentra llega al modelo. Si otras personas escriben esos textos, pueden traer órdenes escondidas: cuida qué más puede hacer ese agente con [guardrails](agentes.md).

## Elegir quién mide

```rust ejemplos/src/bin/ayuda.rs
let mide = Embedder::openai(llave.expose(), "text-embedding-3-small").size(512);
```

También hay `Embedder::gemini` y `Embedder::openrouter`. Con `url`, este último habla con un servidor en tu máquina. Anthropic no ofrece embeddings.

- Los vectores de dos modelos, o de dos tamaños, no se comparan. Si cambias de modelo, llama `put` otra vez con todos los textos.
- `closeness` va de 0 a 1, y cada modelo reparte distinto. Prueba con tus textos antes de fijar un mínimo.
- Parte un documento largo en párrafos: un vector resume todo el texto que recibe.

En las pruebas usa `Embedder::fake()`, que no necesita red y encuentra textos con palabras en común.

## Hasta dónde llega

`search` lee todos los vectores del estante. Sirve para miles de textos por estante, no para millones: ahí usa una base con índice de vectores, como pgvector.

Los conectores se probaron contra servidores que imitan a cada empresa, no con una llave de verdad.
