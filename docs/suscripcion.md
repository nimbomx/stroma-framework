# Tu plan de ChatGPT, para desarrollar

> **Experimental.** Se probó contra una imitación de OpenAI, no con una cuenta.

Prueba tu programa con tu ChatGPT Plus o Pro en lugar de pagar una llave. Funciona solo en tu máquina. Léela antes de encender la característica `chatgpt`.

## Conectar

Una persona lo hace en su terminal. Se abre el navegador, dices que sí y regresas:

```sh
stroma chatgpt ensayo
```

El comando dice qué modelos tiene tu cuenta. El permiso dura 12 horas. Después repite el comando: ya no abre el navegador. `stroma chatgpt ensayo --leave` cierra la conexión y borra el acceso.

Cada programa tiene su propia conexión y su nombre, que OpenAI te enseña. No uses la de un programa en otro.

## Usarlo

Haz un programa aparte para tus ensayos, con su propia característica. `full` no enciende `chatgpt`, así que el programa que publicas ni siquiera lo compila:

```rust ejemplos/src/bin/ensayo.rs
let modelo = Model::new(Plan::new("ensayo", &modelo));
```

```toml ejemplos/Cargo.toml
[features]
# Para tus ensayos con tu plan de ChatGPT. Lo que publicas no la enciende.
chatgpt = ["stroma/chatgpt"]
```

Tus reglas, agentes y evals no cambian: siguen recibiendo un `Model`. El plan no acepta un límite de tokens, así que `max_tokens` no se envía.

## Lo que el código impide

Antes de cada petición, y no solo al empezar, `stroma::chatgpt` se niega si:

| Pasa esto | Por qué |
| --- | --- |
| El programa escucha en una dirección que no es de tu máquina | Otros usarían tu plan |
| Corre en un contenedor, en integración continua, en un hosting conocido o por SSH | No es tu máquina |
| Pasaron 12 horas desde que diste permiso | Un programa olvidado se detiene solo |
| Otras cuentas de la máquina pueden leer el archivo del acceso | El acceso es solo tuyo |

Conectar exige una terminal con una persona: un script o un agente no puede. Un agente sí puede correr tu programa mientras dure tu permiso. El acceso se guarda en `~/.config/stroma/chatgpt`, nunca en el proyecto ni en una variable. Solo viaja a OpenAI.

El código no ve un túnel ni un proxy que tú pongas delante de `127.0.0.1`. No publiques así un programa que usa tu plan.

## Qué permite cada empresa

Revisado el 31 de diciembre de 2026. Puede cambiar.

- OpenAI permite usar el plan en [programas abiertos o que corren en tu máquina](https://developers.openai.com/siwc/token-sharing-open-source). Sus [términos](https://openai.com/policies/sign-in-with-chatgpt-terms/) prohíben usar el plan de una persona para otra, revenderlo y cobrar por ese uso.
- Anthropic [no permite](https://code.claude.com/docs/en/legal-and-compliance) que un producto de otros ofrezca entrar con Claude, ni que pase peticiones por un plan Pro o Max de sus usuarios. Por eso Stroma no lo trae. Usa una llave con `Anthropic`.

## Lo que falta

Se probó contra una imitación de OpenAI, no con una cuenta real. En macOS falta probar cómo mira los puertos abiertos. OpenAI todavía lo llama vista previa. No funciona en Windows.
