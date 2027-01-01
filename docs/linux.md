# Compilar para Linux y publicar, sin Docker

Tu programa es un archivo. `stroma build` lo compila para un servidor Linux desde una Mac o desde Linux, y `stroma publish` lo pone ahí por SSH. Léela para llevarlo a un servidor, o para que GitHub lo haga con cada cambio.

> **Publicar no se ha probado en un servidor real.** Hazlo primero en uno que no importe.

```sh
stroma build                                                         # target/tienda-linux-x64.tar.gz
stroma publish root@203.0.113.7 --origin https://tienda.example --database
```

## Compilar

| Comando | Hace |
| --- | --- |
| `stroma build` | Para Intel y AMD |
| `stroma build --target linux-arm64` | Para ARM |
| `stroma build --glibc 2.17` | Para un Linux más viejo. Sin esto, 2.28: Debian 10, Ubuntu 20.04 y los que siguen |

El archivo lleva tu programa, las [islas](islas.md) ya construidas y la carpeta `migraciones`, si las usas. En una máquina con el mismo procesador y esa glibc o una más nueva no hace falta nada más. La excepción es [video](video.md), que pide FFmpeg en el servidor.

Lo compila zig, con `cargo-zigbuild`. Si tu computadora no los tiene, `stroma` pregunta y los baja a `~/.cache/stroma`: unos 400 MB. Hacen falta `rustup` y `python3`. Con `--yes` no pregunta. Cada archivo se compara con su huella antes de usarlo.

## Publicar

`stroma publish` corre las pruebas, compila para el procesador y la glibc de ese servidor, sube el archivo, crea las tablas y cambia de versión. Si la nueva no contesta en `/up`, vuelve la anterior. Al cambiar hay un corte de un instante.

La primera vez di el servidor y la dirección. Después basta `stroma publish`.

| Opción | Hace |
| --- | --- |
| `--database` | Crea una base en el PostgreSQL del servidor. Su clave no sale de ahí |
| `--vars produccion.env` | Manda esas variables. Quedan cifradas en el servidor |
| `--package ARCHIVO` | Publica lo que ya hizo `stroma build`, sin compilar ni probar |
| `--status` | Dice si está encendido, qué variables tiene y qué versiones hay |
| `--back` | Vuelve a la versión anterior, o a la que digas. Las tablas no regresan |

Es lo mismo que hace el [panel](panel.md) con botones, y comparten el servidor guardado. Ahí dice qué necesita el servidor y qué protege a tus variables. El https lo pone [un proxy delante](a-fondo/operacion.md). Con uno, agrega `PROXIES=1` a tus variables.

## Con cada cambio, en GitHub

```sh
stroma add ci
```

Escribe `.github/workflows/linux.yml`. Con cada cambio corre las pruebas con PostgreSQL y deja el archivo para Linux, sin ningún contenedor. Si le das un servidor, también publica lo que llega a `main`. Sus primeras líneas dicen qué variables y qué llave poner.

- La llave del servidor solo la ve el trabajo que publica, que no compila tu proyecto ni corre sus pruebas.
- Publica la primera vez desde tu computadora: ahí se crea la base y se mandan las variables.
- Haz una llave solo para esto con `ssh-keygen -t ed25519`. Quien la tenga manda en ese servidor.
- Para aprobar cada publicación, pide revisión en el ambiente `produccion` de tu repositorio.

## Esto o Docker

| | Sin Docker | [Con Docker](instalar.md) |
| --- | --- | --- |
| Para compilar necesitas | zig | Docker |
| El servidor necesita | systemd | Docker |
| PostgreSQL y https | Los del servidor | Vienen incluidos |
| Copia de la base antes de actualizar | La haces tú, con [respaldos](respaldos.md) | La hace sola |
