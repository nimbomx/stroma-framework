# Instalar __NOMBRE__

Para un servidor Linux con Docker. Lleva el programa, su PostgreSQL y Caddy, que pone el https. Nada más queda a la vista de internet.

## En esta computadora

```sh
instalacion/construir.sh                                   # PLATAFORMA=linux/arm64 delante si tu Mac es Apple Silicon
cd instalacion && ./preparar.sh && docker compose up -d    # http://localhost:8080
```

La primera cuenta se crea en `/setup`, con el `TOKEN_INICIO` de `programa.env`.

## En un servidor, la primera vez

Apunta tu dominio al servidor. En tu computadora, que puede leer el repositorio de Stroma:

```sh
instalacion/enviar.sh usuario@servidor
```

En el servidor, con el nombre de la versión que dijo el paso anterior:

```sh
cd /opt/__NOMBRE__
./preparar.sh tienda.example     # agrega `traefik` si ya hay uno en los puertos 80 y 443
versiones/a1b2c3d/poner.sh
```

Antes de `poner.sh`, completa `programa.env` con lo que pida tu `.env.example`. Después crea tu cuenta en `/setup` y quita `TOKEN_INICIO`.

Con Traefik se usan los nombres que deja Dokploy: las entradas `web` y `websecure`, el certificado `letsencrypt`, `redirect-to-https@file` y la red `dokploy-network`. Si la tuya se llama de otra forma, pon `RED_TRAEFIK` en `.env`.

## Las siguientes veces

`instalacion/enviar.sh usuario@servidor` construye el último commit, copia la base, lo pone y espera a que conteste. Si no contesta, vuelve solo a la versión anterior.

Para regresar a mano: `versiones/OTRA/poner.sh`. Se guardan cinco. Si cambiaste `programa.env`, corre `docker compose up -d`.

## Copias

`./respaldar.sh` hace una, y su primer comentario dice cómo hacerla cada noche. Si se quedan en el servidor se pierden con él: llévalas a otra máquina, o a un bucket.

Para que vayan cifradas, corre `stroma add respaldos` en tu proyecto y pon esa versión. Luego, en el servidor, haz una llave y escríbela en `.env`, en `LLAVE_RESPALDOS`:

```sh
docker compose run --rm --no-deps app backups key
```

Guárdala también fuera del servidor. **Sin ella no se abre ningún respaldo.** Si tu proyecto guarda en un bucket, pon también `RESPALDOS_BUCKET`.

`./restaurar.sh` dice cuáles hay, y con una regresa a ella. Los datos de ese momento quedan en otra base, por si acaso. `./restaurar.sh probar` abre la última en otra base y la borra: córrelo cada mes, porque una copia que nadie abrió no cuenta.

Los archivos que guardes en una carpeta están en el volumen `archivos`, y no van en estas copias.

## Comandos

```sh
docker compose exec app __NOMBRE__ users link ana@tienda.example     # una liga para quien olvidó su contraseña
docker compose logs -f app
docker compose down                                       # apaga. Con -v también BORRA los datos
```
