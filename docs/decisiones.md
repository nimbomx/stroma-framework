# Decisiones de esta versión

Cómo está hecho Stroma en Rust, por qué así, y qué le falta. Léela antes de cambiar la forma de una pieza. Lo que cada pieza promete está en [diseno.md](diseno.md).

Todas estas decisiones se pueden revisar.

## Las decisiones

| Decisión | Por qué |
| --- | --- |
| Constructores, sin contenedor de inyección | Un `struct` que recibe lo que usa basta: si falta algo, no compila |
| El guard es parte del tipo del módulo | Montar un módulo privado sin puerta no compila |
| Un método es ruta, documento y herramienta | Una sola macro, `#[api]`, y una sola descripción |
| Una tarea por petición | Tokio espera sin ocupar un hilo |
| Un trabajo largo renueva su préstamo solo | Nadie tiene que calcular su tiempo máximo |
| Repetir los trabajos fallidos no confunde a dos trabajadores | Quien tomó el trabajo se reconoce por `turn`, que nunca vuelve atrás |
| Las lecturas cortas comparten conexión, con tokio-postgres | Varias preguntas salen en un paquete y sus respuestas vuelven en otro. Ver un producto cuesta la mitad. Una lectura que se vuelve lenta puede retrasar una vez a las que iban detrás |
| `BEGIN` viaja con la primera consulta de la transacción | Es un viaje menos con las filas ya bloqueadas |
| Los vectores se comparan en el programa | Funciona igual en las dos bases y sin extensiones. No es para millones de textos |
| El plan de ChatGPT tiene su característica, fuera de `full` | Lo que publicas no lo lleva dentro |
| JSON para todo, cookie para personas y token para programas | Es lo que todos leen, y la sesión se cierra al instante. Un token en la página lo puede leer cualquier script. Por qué, en [comunicacion.md](comunicacion.md) |
| Lo privado viaja sin comprimir | Pesa más, pero su tamaño no ayuda a adivinar un secreto |
| Características de Cargo para `redis`, `mail`, `mcp`, `ai`, `images`, `video`, `islands`, `chatgpt`, `s3` y `r2` | Quien no las usa no compila sus bibliotecas |
| Un solo cliente propio para S3 y R2, sin el SDK de Amazon | Las dos empresas hablan el mismo protocolo. Son la firma y cinco peticiones; el SDK trae decenas de bibliotecas |
| Los tamaños de una imagen se hacen al subirla, en WebP y sin FFmpeg | Nadie puede gastar tu procesador pidiendo tamaños. AVIF pesa un 30 % menos, pero tarda de cuatro a quince veces más |
| FFmpeg y Lighthouse no vienen con Stroma | Se usan los de la máquina, y se instalan solo si una persona dice que sí |
| Islas: el servidor dibuja y solo una parte lleva JavaScript | Quien no usa islas no manda JavaScript ni instala Node. Stroma solo conoce `mount(el, datos)`, así que la biblioteca se puede cambiar |
| Preact por defecto para las islas, y Solid como opción | Igual de rápido con un tercio del peso, se escribe como React y acepta sus bibliotecas |
| El MCP no guarda sesiones | Cualquier proceso contesta cualquier petición |


## Bibliotecas

Se eligieron las más usadas de cada área. La criptografía viene de RustCrypto (Argon2, SHA-2, comparación en tiempo constante) y TLS de rustls con AWS-LC. No hay código `unsafe` propio: el compilador lo rechaza en todo el proyecto.

axum y Tokio para HTTP, tokio-postgres y deadpool para PostgreSQL, sqlx para SQLite, jsonwebtoken para la identidad de ChatGPT, lettre para el correo, rmcp (la biblioteca oficial) para MCP, maud para HTML, image, fast_image_resize y libwebp para los tamaños de las imágenes, croner y jiff para los horarios y las fechas, uuid para los identificadores, clap para los comandos, y console para leer las flechas en las preguntas de `stroma`.


## Lo que falta

- **El comando ya compilado.** Instalarlo compila casi dos minutos en una Mac. Hecho pesa 16 MB, y 6 comprimido. Conviene publicarlo para Mac y Linux. Tu proyecto se compila de todos modos.
- El plan de ChatGPT se probó contra una imitación de OpenAI, no con una cuenta.
- Una isla se dibuja solo en el navegador. Lo que se ve antes se escribe aparte, en maud.
- Las islas no se han probado en Safari, solo en su motor.
- R2 no se ha probado con una cuenta. S3 respondió a una llave falsa. Los dos usan el código que se prueba contra MinIO y Versity Gateway.
- `stroma::files` no lista los archivos de un bucket.
- Las piezas de IA son experimentales: ningún conector se ha probado con la llave de una empresa. El agente y las evals, sí con un modelo abierto en una máquina.
- Los avisos firmados de Stripe y Meta, y el permiso de Google, no se han probado con cuentas reales.
- Un video HDR sale con colores apagados: se convierte sin ajustar sus tonos.
- SQLite se compila siempre, aunque uses solo PostgreSQL.
- Una auditoría con un modelo de IA encontró fallas y se arreglaron. Ninguna persona especialista de fuera ha revisado la seguridad.
- `stroma publish` no se ha probado en un servidor real.
- No se ha probado en Windows. Ahí solo sabemos que compila.
