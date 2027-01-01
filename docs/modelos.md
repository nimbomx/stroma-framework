# Hablar con un modelo

> **Experimental.** Se probó con respuestas de mentira y con un modelo abierto en una máquina, Qwen3 de 4B. Con la llave de una empresa, todavía no. Puede cambiar o fallar.

Conectores listos para Anthropic, OpenAI, Gemini y OpenRouter. Léela para pedir un texto o un dato a un modelo. Enciende la característica `ai`.

## Elegir la empresa

```rust ejemplos/src/bin/tienda.rs
let uno = Model::new(Anthropic::new(anthropic.expose(), "claude-opus-5-6").effort("medium")).retry(2);
uno.or(Model::new(OpenAi::new(openai.expose(), "gpt-6.3-astra")))
```

Tus reglas reciben un `Model` y no saben de qué empresa es. `or` pone un respaldo: entra si el primero está saturado o caído, no si tu petición está mal ni si ya salió una parte del texto. `retry` repite antes de rendirse.

| Conector | Para |
| --- | --- |
| `Anthropic` | Claude |
| `OpenAi` | GPT y Codex, con una llave de la API |
| `Gemini` | Gemini |
| `OpenRouter` | Muchas empresas con una llave. Con `url`, cualquier servidor que hable Chat Completions, también uno en tu máquina |

Lee la llave del entorno y nunca la escribas en el código. `effort` dice cuánto piensa el modelo. Los nombres de los modelos cambian seguido: revisa el de tu empresa.

## Pedir un texto o un dato

`say` devuelve solo texto. `extract` devuelve un valor de tu tipo, y los comentarios `///` de sus campos llegan al modelo:

```rust ejemplos/src/bin/tienda.rs
#[data]
pub struct Recibo {
    /// En centavos.
    pub total: i64,
    pub tienda: String,
}
```

```rust ejemplos/src/bin/tienda.rs
m.extract("Lee el recibo. No inventes lo que no se vea.", Message::user("Este es el recibo.").image(Image::of(foto)?)).await
```

Si la respuesta no cabe en el tipo, la pide otra vez con el error. `Image::of` mira los bytes y acepta JPEG, PNG y WebP.

`stream` entrega cada pedazo mientras se escribe. Para un agente en una página, mira [en-vivo.md](en-vivo.md).

Para buscar textos por lo que significan, mira [embeddings.md](embeddings.md). Para probar con tu plan de ChatGPT en tu máquina, [suscripcion.md](suscripcion.md).

## Uno en tu máquina

Ollama, llama.cpp y otros hablan como OpenRouter. Dale su dirección y deja la llave vacía:

```rust ejemplos/src/bin/ia/conectores.rs
Model::new(OpenRouter::new("", m).url(&url))
```

El ejemplo `ia` lo usa así, sin pagar. Pon el nombre que tenga tu modelo:

```sh
MODELO_URL=http://localhost:11434/v1 MODELO=qwen3 cargo run -p ejemplos --bin ia -- evals --real
```

## Probar sin red

`Model::script` responde lo que escribas, en orden:

```rust ejemplos/src/bin/tienda.rs
let m = Model::script([Answer::say("Cuesta 120.")]);
```

## Lo que falta

Los conectores siguen la documentación de cada empresa y se probaron contra servidores que las imitan. El de OpenRouter habló además con un modelo abierto en llama.cpp. Ninguno se ha probado con la llave de una empresa.

**Más a fondo:** guardar conversaciones, respaldo, costo, textos ajenos, en [a-fondo/ia.md](a-fondo/ia.md).
