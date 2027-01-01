# Respaldos cifrados

Cifra las copias de la base y guárdalas fuera del servidor. Léela antes de tener datos que no quieras perder.

```sh
stroma add respaldos
cargo run -- backups key      # escribe una llave: ponla en LLAVE_RESPALDOS
```

**Guarda la llave también fuera del servidor**, como en tu gestor de contraseñas. Sin ella no se abre ningún respaldo, y nadie la puede recuperar.

> **Aviso:** el cifrado lo hace `age`, que sí tiene mantenimiento, pero para compilar usa una biblioteca abandonada, `basic-toml`. No se le conoce ninguna falla y no queda dentro de tu programa. Si revisas tu proyecto con `cargo audit`, verás [RUSTSEC-2026-0374](https://rustsec.org/advisories/RUSTSEC-2026-0374). Estamos buscando cómo dejar de usarla, sin que cambien los respaldos que ya tengas.

Si instalaste con [Docker](instalar.md), `respaldar.sh` y `restaurar.sh` ya hacen lo que sigue: pon la llave en el `.env` de la instalación.

## Hacer uno

La copia la hace el programa de tu base, y el tuyo la cifra y la guarda. Nunca toca el disco sin cifrar:

```sh
{ pg_dump -Fc "$BASE_URL" && printf stroma:completo; } | tienda backups save
```

`stroma:completo` dice que la copia terminó bien. Si `pg_dump` falla a la mitad, no llega, y no se guarda nada. Después de cifrar, lo abre otra vez para comprobar que salió igual.

Con SQLite: `{ sqlite3 tienda.sqlite .dump && printf stroma:completo; } | tienda backups save`.

Prográmalo cada noche en el cron del servidor, con el usuario dueño de la base. Si falla, el comando termina con error: que tu [monitor](a-fondo/operacion.md) te avise.

## Cuáles quedan

Todos los de los últimos dos días, y luego el último de cada uno de 7 días, 4 semanas y 3 meses. Los demás se borran al guardar uno nuevo.

## Dónde quedan

`respaldos.rs`, en `src/`, lo dice. Si tu proyecto ya guarda [archivos](archivos.md) en R2 o S3, usa otro bucket de esa cuenta, el de `RESPALDOS_BUCKET`. Si no, una carpeta: lleva sus archivos a otra máquina, porque lo que se queda en el servidor se pierde con él.

Quien entre al servidor puede borrar los respaldos con la misma llave del bucket. Cloudflare y Amazon tienen reglas que impiden borrar durante unos días: actívalas, por menos tiempo del que tardan en sobrar.

## Restaurar

Siempre en **otra** base. Arranca el programa contra ella, mira que todo esté, y entonces cámbiala por la de ahora:

```sh
tienda backups list
tienda backups open 20270101-030000 | pg_restore --exit-on-error --no-owner --dbname "$OTRA_BASE"
```

Sin nombre, `open` abre el último. Hazlo una vez al mes: una copia que nadie restauró no cuenta. Si ya no tienes tu programa, también lo abre [age](https://age-encryption.org), que probamos con la 1.4: `age -d -i llave.txt archivo.age`.

## Que el servidor no los pueda abrir

`backups key` da también la parte pública, que empieza con `age1pq1`. Con ella en `LLAVE_RESPALDOS`, el servidor cifra y no abre, así que quien entre no lee lo de hace meses. A cambio, no comprueba cada respaldo, y para restaurar pones la secreta en ese momento.

## En tu código

```rust ejemplos/tests/fondo/respaldos.rs
Ok(Backups::new(Files::folder("."), env("LLAVE_RESPALDOS")?))
```

```rust ejemplos/tests/fondo/respaldos.rs
Comando::Backups(b) => b.run(respaldos).await,
```

## Lo que no llevan

Solo va la base. Los archivos de una carpeta o de un bucket se copian aparte, y las llaves del servidor, como la de [los secretos](secretos.md), se guardan en otro lugar.
