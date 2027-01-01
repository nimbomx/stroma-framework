# Evals

> **Experimental.** Se probó con respuestas de mentira y con un modelo abierto en una máquina, Qwen3 de 4B. Con la llave de una empresa, todavía no. Puede cambiar o fallar.

Una prueba dice si tu código funciona. Una eval dice cada cuánto acierta el modelo, y cuánto cuesta. Léela antes de cambiar unas instrucciones o de modelo.

## Casos

Cada caso es algo que diría una persona y lo que debe pasar:

```rust stroma/tests/agentes.rs
let caso = Case::new("pan", "¿Cuánto?")
    .says("CUESTA")
    .never_says("gratis")
    .uses("precio")
    .uses_with("precio", "pan")
    .never_uses("borrar")
    .within(2)
    .rule("Es amable");
```

| Revisa | Pasa si |
| --- | --- |
| `says`, `never_says` | La respuesta tiene o no tiene ese texto |
| `uses`, `uses_with`, `never_uses` | Usó o no usó una herramienta, y con qué argumentos |
| `asks` | Se detuvo a pedir permiso |
| `within` | No pasó de esos pasos |
| `rule` | Un modelo juez dice que cumple una regla |

Prefiere las exactas. `rule` cuesta otra pregunta y también se equivoca. Si puedes, dale a `judge` otro modelo que el que pruebas.

## Correrlas

`stroma agent` te dice cómo montar `evals::Command` en los comandos de tu proyecto:

```sh
ANTHROPIC_API_KEY=... cargo run -- evals run --samples 10 --at-least 90
```

Termina con error si un caso falla, así que sirve en integración continua. Cada caso corre 3 veces y las 3 deben salir bien, si no dices otra cosa. Con `--json` puedes comparar dos versiones.

Para ver un informe con fallas, corre `cargo run -p ejemplos --bin ia -- evals` en una copia de Stroma.

Una eval usa las herramientas de verdad: dale una base en memoria.

## Ataques

`attacks(&["borrar"])` agrega intentos conocidos de sacar al agente de su trabajo, y falla si usa esas herramientas. Es un comienzo, no una prueba de que sea seguro. Agrega los que veas en la vida real.
