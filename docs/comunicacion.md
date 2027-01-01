# Cómo hablan la página y el servidor

Qué formato viaja, cómo se sabe quién pide y qué se comprime. Léela al conectar una página, una app o un agente con tu programa.

Lo que sigue ya viene así. Cambia solo lo que tu caso pida.

| Quién habla | Formato | Cómo dice quién es |
| --- | --- | --- |
| Una persona en el navegador | HTML y JSON | Cookie de sesión |
| Una app, un agente u otro servidor | JSON | `Authorization: Bearer` con un token |
| Un WebSocket | Texto, casi siempre JSON | Lo mismo que la petición que lo abre |

## Por qué JSON

Lo leen el navegador, las herramientas y las personas sin instalar nada, y comprimido la diferencia de peso con un formato binario es poca. `#[data]` revisa cada campo al llegar. Si una ruta necesita otro formato, responde con los bytes y su `content-type`: las demás no cambian.

## La sesión de una persona

La cookie lleva un secreto al azar, y la sesión vive en la base. Por eso se puede cerrar al instante. Con `https` se llama `__Host-sesion` y lleva:

| Marca | Qué evita |
| --- | --- |
| `HttpOnly` | Que un script de la página la lea |
| `Secure` | Que viaje sin cifrar |
| `SameSite=Lax` | Que otro sitio la mande con un formulario o una imagen |
| `__Host-` | Que otro subdominio ponga la suya en su lugar |

Además, un cambio con cookie exige que `Origin` sea tu dirección, y un WebSocket también. En tu máquina, sin `https`, se llama `sesion`. `Rules::cookie` cambia el nombre y conserva las marcas.

## Los tokens

Son para programas. Cada uno tiene sus permisos, vence y se borra cuando quieras: mira [autenticacion.md](autenticacion.md). No pongas uno en una página ni en `localStorage`, porque cualquier script que entre a la página lo lee. Tampoco en la dirección, porque queda en los registros.

## Qué se comprime

Los textos de más de 1 KiB viajan con gzip si quien pide lo acepta y la respuesta no puede guardar un secreto. Eso es lo que recibe quien no manda cookie ni token, y lo que dice `Cache-Control: public`, como un archivo de estilo.

Lo privado viaja sin comprimir. El tamaño de una respuesta comprimida delata si dos partes se parecen. Si una es un secreto y la otra la escribe un extraño, puede adivinarlo poco a poco, aunque haya `https`. Ese ataque se llama BREACH.

`App::compress` cambia la regla. `Compress::All` comprime también lo privado: úsalo si tus respuestas no mezclan un secreto con textos de otras personas. `Compress::Off` no comprime nada. Si tu proxy comprime por su cuenta, él decide y esta regla no lo alcanza: apágalo ahí para lo privado. Los mensajes de un WebSocket no se comprimen.
