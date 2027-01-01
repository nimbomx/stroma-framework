# Instalar en un servidor con Docker

`stroma add docker` escribe en tu proyecto lo que hace falta para instalarlo, actualizarlo y guardar copias. Léela cuando tu programa ya funciona y quieres ponerlo en un servidor con Docker. Para llevar solo el programa, sin Docker, lee [linux.md](linux.md).

```sh
stroma add docker
instalacion/construir.sh                                   # deja la imagen lista, sin llaves de GitHub
cd instalacion && ./preparar.sh && docker compose up -d    # http://localhost:8080
```

Los pasos del servidor están en el LEEME de esa carpeta, `instalacion/`. Todo lo que escribe es tuyo: cámbialo. `stroma upgrade` no lo toca.

## Qué instala

| Contenedor | Qué hace |
| --- | --- |
| `entrada` | Caddy. Pone el https y es lo único que se ve desde internet. Con Traefik, atiende detrás de él |
| `app` | Tu programa |
| `migrar` | Corre `db migrate` antes de `app`, y termina |
| `bd` | PostgreSQL, con sus datos en un volumen |

Es una copia del programa en una máquina. Al actualizar hay unos segundos sin servicio.

## Dos usuarios en la base

Las migraciones entran como dueño de la base. Tu programa entra con otro usuario, que solo lee y escribe filas: no crea, cambia ni borra tablas. Una falla en tu código no puede pasar de ahí, y las [reglas por fila](a-fondo/cuentas.md) también valen para él.

- Lo que cree o cambie tablas va en una [migración](datos.md), y no en el programa.
- Una tabla nueva llega con sus permisos. Un esquema aparte de `public` no: dáselos en la misma migración.
- Lo que pida ser dueño, como traer cuentas con su número, corre así: `docker compose run --rm migrar`, seguido del comando de tu proyecto.

## Actualizar y regresar

`instalacion/enviar.sh usuario@servidor` construye el último commit y lo manda por SSH. Allá, `poner.sh` hace una copia de la base, cambia la versión y espera a que `/up` conteste. Si no contesta, pone otra vez la anterior.

**Regresar cambia el programa, no los datos.** Una migración que ya corrió se queda, así que la versión anterior tiene que entenderse con ella: agrega primero, y quita en una versión posterior. Si la migración dañó datos, `restaurar.sh` regresa a la copia de antes.

## Lo que te toca

- Las copias se quedan en el servidor y sin cifrar, hasta que uses [respaldos cifrados](respaldos.md). Llévalas a otra máquina o a un bucket, y corre `restaurar.sh probar` cada mes.
- Lo que guardes en una carpeta no va en esas copias. Con [R2 o S3](archivos.md) no está en el servidor.
- Las actualizaciones de seguridad del servidor y de las imágenes de PostgreSQL y Caddy: `docker compose pull bd entrada && docker compose up -d`.

## Si activas otra pieza después

`stroma add docker` solo escribe lo que tu proyecto usa en ese momento, y no pisa lo que ya existe. Si luego activas [islas](islas.md), [video](video.md) o una carpeta de archivos, lo más simple es mover `Dockerfile`, `.dockerignore` e `instalacion/` a otro lado, correrlo otra vez y pasar tus cambios. Tus `.env` y las copias de `instalacion/` no se escriben de nuevo: guárdalos.

Si tu programa no lee `PROXIES`, el comando te dice qué agregar. Sin eso vería a todas las personas con la misma dirección, y [el límite por dirección](programa.md) las contaría como una.

**Más a fondo:** sin Docker, varias máquinas, vigilar y guardar secretos, en [a-fondo/operacion.md](a-fondo/operacion.md).
