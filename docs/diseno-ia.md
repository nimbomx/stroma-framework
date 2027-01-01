# Diseño de la IA

Lo que prometen las herramientas, el MCP, los agentes y las evals. Léela antes de cambiar una de esas garantías. Las del resto de Stroma están en [diseno.md](diseno.md).

## Herramientas

Código: `stroma/src/tools.rs`.

- Una herramienta es una operación de un servicio. Su descripción es el comentario, su esquema sale de los tipos y sus fallos son textos que el modelo puede seguir. Sin comentario no compila.
- El MCP y los agentes ven la misma lista. No hay una definición para cada uno.
- Un argumento que no existe es un error que se explica, no se ignora.

## MCP

Código: `stroma/src/mcp.rs`.

- Son rutas que se suman a la aplicación. Quién entra lo decide otra pieza, la puerta.
- Cada herramienta con permiso se comprueba al llamarla, aunque no haya aparecido en la lista.
- No guarda nada entre dos peticiones, así que cualquier proceso contesta cualquiera.
- Sin dirección pública solo contesta a `localhost`, para que otra página no lo use a través del navegador.

## Inicio de sesión de un agente

Código: `stroma/src/oauth.rs`.

- OAuth 2.1 con PKCE `S256` y registro abierto. Solo quedan los 500 clientes más nuevos sin aprobar, por un día.
- El nombre del agente no prueba nada: la página de aprobar muestra a dónde va el acceso.
- La dirección de regreso debe ser la registrada. En la propia máquina solo puede cambiar el puerto.
- Cada aprobación cuelga de un token de la cuenta. Borrarlo, cambiar o restablecer la contraseña o apagar la cuenta desconecta al agente en su siguiente petición.
- El código vale 5 minutos y una vez, el acceso una hora y la renovación 30 días y una vez. Usar dos veces un código o una renovación desconecta al agente.
- Un agente que no pide permisos entra si la persona lo aprueba, y al usar una herramienta que necesita uno recibe cuál pedir.
- Solo una sesión del navegador aprueba. Un token no da acceso a otros.

## Modelos

Código: `stroma/src/ai/mod.rs`.

- Un trait con dos operaciones: preguntar, y preguntar oyendo la respuesta mientras se escribe. Las dos devuelven lo mismo. Cada empresa es una pieza, y se compilan solo las que nombras.
- Lo que la empresa necesita recibir de vuelta sin cambios viaja junto al mensaje y solo se le devuelve a ella.
- El respaldo entra si el primero está saturado o caído, no si la petición está mal.
- Una respuesta que se corta es un fallo, aunque ya se haya oído una parte. El respaldo entra solo si nadie oyó nada.
- Una herramienta con argumentos a medias no corre.
- La llave nunca aparece en un fallo.

## Agentes

Código: `stroma/src/ai/agent.rs`, `stroma/src/ai/guard.rs`, `stroma/src/ai/team.rs`.

- Los límites de pasos y de tokens se revisan antes de cada pregunta y siempre existen.
- Un guardrail deja pasar, corrige, pide permiso o termina. El modelo no puede saltarlo.
- Un permiso pendiente es un dato que se guarda. Al seguir, solo corre lo que la persona aprobó.
- Si la persona escribe otra cosa sin contestar, lo pendiente cuenta como no autorizado.
- Si un guardrail revisa la respuesta, nadie la oye antes.
- El resumen reemplaza toda la conversación, porque una empresa rechaza su propio razonamiento si cambia lo anterior. Si el resumen falla, no se toca nada.
- En un equipo, solo se puede pasar el trabajo a quien existe, y un número máximo de veces.
- Un especialista usa las herramientas que están debajo de él, así que no puede llamarse a sí mismo.

## Evals

Código: `stroma/src/evals.rs`.

- Cada caso corre varias veces, y se exige un porcentaje. Un fallo del modelo cuenta como caso fallido.
- Las comprobaciones exactas van primero. El juez es otra pieza y puede ser otro modelo.
- Una lista vacía de casos no aprueba.
