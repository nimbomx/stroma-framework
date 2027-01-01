# El panel para personas

Enciende, vigila y publica un proyecto sin leer código. Léela para abrirlo, para publicar con él o para saber qué protege a tus variables.

Es una prueba de concepto. Corre en tu computadora y el programa que publicas no lleva nada de él.

## Abrirlo

Dentro de la carpeta de un proyecto:

```sh
stroma panel
```

Abre el navegador en una dirección con una llave que cambia cada vez. Solo atiende a tu máquina. `Ctrl-C` lo cierra y apaga lo que encendió.

## En esta computadora

**Encender** hace todo en un paso: crea la base si falta, compila, crea las tablas y levanta el servidor.

- Si tu `.env` no tiene una base, crea una de PostgreSQL dentro del proyecto, en `.stroma/`, que git no ve. PostgreSQL tiene que estar instalado.
- Si tu `.env` ya apunta a otra base, usa esa y no la apaga.
- Muestra cuántas peticiones llegan, cuánto tardan, cuáles fallan y los últimos cambios guardados en git.
- Cuando algo falla, **Copiar para tu agente** lleva el error completo.

El número de peticiones y sus tiempos salen del registro del programa. Lee las líneas en JSON que escribe el programa al atender.

## Publicar

En **En internet** escribe la dirección del servidor, como `root@203.0.113.7`, y la del sitio. El panel entra con las llaves SSH que ya usas. No pide contraseñas.

**Publicar** corre las pruebas, compila en tu computadora, sube el programa con sus islas, manda las variables, crea las tablas y cambia de versión. Si la nueva no contesta en `/up`, regresa la anterior. Guarda las cinco últimas, y **Volver a esta** cambia a otra. Las tablas no regresan: una migración que borra algo no se deshace.

El servidor necesita Linux con systemd 247 o más nuevo, `curl`, y entrar como root o con `sudo` sin contraseña. Para que el panel cree la base, también PostgreSQL. En tu computadora hace falta zig, que [compila para el servidor](linux.md). El panel pregunta antes de bajarlo: son unos 400 MB. `stroma publish` hace lo mismo desde la terminal.

No configura HTTPS: pon un proxy delante, como explica [programa.md](programa.md). Desde macOS se ha probado encender y compilar para x86_64 y arm64, no publicar en un servidor.

## Las variables

Las escribes en el panel y viajan por SSH. No se guardan en tu computadora, y después solo ves sus nombres. `ESCUCHA` y `ORIGEN` salen de los datos del servidor. Para [crear la primera cuenta](primer-acceso.md) en el servidor, agrega `TOKEN_INICIO` y quítala después. La clave de la base se crea en el servidor y no sale de ahí.

| Al reiniciarse el servidor | Dónde quedan |
| --- | --- |
| El sitio vuelve solo | Cifradas en el disco, con la llave de ese servidor |
| El sitio espera a que mandes las variables | Solo en memoria. Hasta que las mandes, está apagado |

**Protege de** quien encuentra un archivo, copia la carpeta del proyecto, lee un respaldo de ella o entra al servidor con otro usuario.

**No protege de** quien entra como root. Puede leer la memoria del programa y descifrar lo que hay en el disco. Con la primera opción tampoco protege una copia del disco completo, porque ahí va también la llave, salvo que el servidor tenga TPM. Ningún programa puede usar una clave y esconderla de quien manda en su máquina: si alguien entró como root, cambia las claves.

## Lo que el panel pide a tu proyecto

Un proyecto de `stroma new` ya lo cumple: los comandos `serve` y `db migrate`, la ruta `/up`, y su dirección en `BASE_URL`. Si quitas uno, el panel deja de servir para él.

```rust stroma-cli/plantilla/src/ajustes.rs
base: env("BASE_URL")?,
escucha: env_or("ESCUCHA", "127.0.0.1:8080".into())?,
```
