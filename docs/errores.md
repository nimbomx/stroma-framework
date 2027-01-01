# Errores comunes

Busca aquí lo que dijo el compilador o lo que viste al correr.

## Al compilar

| Qué dice | Qué pasó | Arreglo |
| --- | --- | --- |
| `Routes<Who = Identity>` no es `Who = ()` en `mount` | El módulo pide un guard | `.guard(cuentas.door())` |
| Falta un comentario `///` | Un método que es herramienta no se describe | Escribe para qué sirve |
| `sql!` recibe un solo texto | Un valor entre llaves lleva comillas | Guárdalo antes en una variable |
| Un argumento no implementa `Deserialize` | En `GET` se busca en la consulta, y en las demás en el cuerpo | `#[query]`, `#[form]` o `#[extract]` |
| `?` no puede convertir el error | A tu `Fallo` le falta ese caso | Agrega una variante con `#[fail(from)]` |
| `mcp`, `mail`, `ai` o `redis` no existe | Esa pieza está apagada | Enciende su característica en `Cargo.toml` |

## Al correr

| Qué ves | Causa | Arreglo |
| --- | --- | --- |
| El arranque falla después de cambiar una migración | Ya corrió con otro texto | Déjala como estaba y agrega otra |
| `403` al enviar un formulario | `ORIGEN` no es la dirección que abriste | Ponle la dirección exacta, con puerto. Si tu sitio tiene varias, [decláralas](a-fondo/cuentas.md) |
| `401` en `/mcp` | El agente no ha iniciado sesión o perdió el acceso | Conéctalo de nuevo desde el cliente |
| Un formulario que lleva a otro sitio no hace nada | El navegador detuvo el desvío por `form-action` | [`http::leave`](a-fondo/servicios.md) |
| `503` y «Intenta de nuevo» | La base no respondió | El registro dice qué consulta falló |
| `413` | La petición pasa del límite | `Module::max_body` |
| `429` a todas las personas a la vez | `PROXIES` es menor que los proxies que hay | [Límite por dirección](programa.md) |
| Un trabajo no corre | Nadie lo atiende, o ya falló | `queue status`, y revisa que `main` tenga el `Worker` |

**Más a fondo:** fallos propios, `Send`, valores que se mueven, diferencias entre PostgreSQL y SQLite, en [a-fondo/errores.md](a-fondo/errores.md).
