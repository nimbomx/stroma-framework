# Versiones

Stroma usa `0.MENOR.PARCHE` mientras no llegue a 1.0:

- Sube **PARCHE** cuando algo se arregla y tu código sigue igual.
- Sube **MENOR** cuando hay algo nuevo o cambia la forma de usarlo. Lo que tengas que cambiar se dice aquí, en «Al actualizar».

La versión 1.0 llegará cuando haya proyectos en producción y la forma de usarlo ya no cambie seguido. Todas las piezas comparten número. Tu proyecto queda atado a la versión con que lo creaste y no cambia hasta que tú lo digas: [cómo subirlo](docs/versiones.md).

Por ahora salen betas, como `0.1.0-beta.9`. Entre una y otra puede cambiar cualquier cosa. La primera versión sin ese nombre será `0.1.0`.

## 0.1.0-beta.9

- El ejemplo `ia` [enseña la parte de IA sin una llave](docs/agentes.md): un agente que pide permiso, evals con un caso que falla a propósito, las cuatro empresas y un servidor MCP. También acepta [un modelo en tu máquina](docs/modelos.md).
- El registro ya no escribe tres líneas de la biblioteca de MCP por cada petición. `RUST_LOG` las trae de vuelta.
- El informe de una eval dice cuando el agente no usó ninguna herramienta.
- Stroma usa una biblioteca menos: la que escribía bytes en hexadecimal.
- `comparacion/` trae [la misma tienda en Laravel (Rust) y en Nest](comparacion/README.md), los datos de cada vuelta y cómo repetirlas.
- El agente y las evals se probaron con un modelo abierto en una máquina. Con la llave de una empresa, todavía no.

### Al actualizar

- No hay que cambiar nada.

## 0.1.0-beta.8

La primera beta pública.

- Las guías dicen [qué no se ha probado](docs/decisiones.md).
- Las piezas de IA quedan marcadas como experimentales.
- `stroma add respaldos` agrega [respaldos cifrados](docs/respaldos.md): cifra lo que dice `pg_dump`, comprueba que abra, lo guarda en una carpeta o en tu bucket y borra los viejos. Una copia a medias no se guarda. Para compilar usa una biblioteca sin mantenimiento: [el aviso](docs/respaldos.md) dice por qué no es un riesgo conocido.
- La [instalación con Docker](docs/instalar.md) los usa si pones `LLAVE_RESPALDOS`, y `restaurar.sh probar` abre la última copia sin tocar tus datos.
- `Files::list` da [las claves de una carpeta](docs/archivos.md), también en un bucket.
- `env_one_of` acepta `""` para un ajuste que también puede faltar.

### Al actualizar

- No hay que cambiar nada. Si ya corriste `stroma add docker` y quieres respaldos cifrados, vuelve a escribir `instalacion/` como dice [su guía](docs/instalar.md).
