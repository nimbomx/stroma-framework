# Optimizar las migraciones

Un proyecto funciona igual sin nada de esto. Úsalo solo si la persona lo pide, o si pide optimizar.

## Saber si conviene optimizar
<!-- busca: optimize review muchas migraciones lento instalar desde cero squash schema dump consolidar juntar unir fusionar -->

```sh
stroma optimize
```

Revisa el proyecto y dice qué convendría, qué se ganaría y con qué comando. No cambia nada. Los demás comandos tampoco escriben si no agregas `--force`: enseñan el plan.

## Pasar las migraciones a archivos
<!-- busca: migrations folder files sql carpeta archivo include_str migraciones como archivos numeradas -->

Para juntarlas tienen que estar en una carpeta, una por archivo: `migraciones/agenda/0001-personas.sql`. `stroma optimize files --force` escribe las que tienes en el código, sin cambiar una letra, y te dice qué línea poner en su lugar:

```rust ejemplos/src/bin/ia/cambios.rs
[stroma::migrations!("agenda", "migraciones/agenda")]
```

- El número da el orden. Si una base necesita su propio SQL, son dos archivos: `0002-indice.postgres.sql` y `0002-indice.sqlite.sql`.
- Un `build.rs` con `println!("cargo:rerun-if-changed=migraciones")` hace que Cargo vea los archivos nuevos.
- Una base que ya las corrió no nota el cambio.

## Que una base nueva corra una sola migración
<!-- busca: genesis squash schema:dump baseline initial migration instalación desde cero una sola compactar -->

```sh
stroma optimize genesis --until 0020 --force
```

Escribe `genesis.postgres.sql`, o el de SQLite, con las tablas como quedan después de la 0020 y las filas que tus migraciones ponen. Las originales pasan a `freezer/`.

`stroma db migrate` elige solo:

| La base | Corre |
| --- | --- |
| Es nueva | genesis, y las que siguen |
| Ya corrió las 20 | Solo las que siguen |
| Va a medias | Las originales que le faltan, desde `freezer/` |
| No coincide con los archivos | Nada: se detiene y dice cuál |

- Antes de escribir crea bases de prueba, corre los dos caminos y compara tablas, filas, índices, funciones, permisos y dueños. Con PostgreSQL usa `pg_dump` y un usuario que pueda crear bases.
- Si una migración guarda algo distinto en cada instalación, como una llave al azar, te pide darlo con un `DEFAULT`. Así no sale la misma en todas.
- Para llegar más lejos, corre el comando otra vez con otro número.
- `freezer/` va en git y junto al programa. La imagen de `stroma add docker` ya lleva la carpeta `migraciones`.

## Agrupar las migraciones de una función
<!-- busca: group sprint feature agrupar tramo varias migraciones consecutivas una sola transacción -->

```sh
stroma optimize group avisos 0021..0027 --force
```

Deja un archivo, `0021-0027-avisos.sql`, con el SQL de todas. Tienen que ser seguidas. Una base que no corrió ninguna las corre en una transacción, y una que va a medias termina con las que le faltan. Un grupo puede quedar después dentro de genesis.

## Deshacer un grupo o genesis
<!-- busca: ungroup revert rollback undo deshacer revertir freezer regresar originales -->

```sh
stroma optimize ungroup avisos --force
stroma optimize ungroup genesis --force
```

Las originales vuelven del `freezer/`. Ninguna base cambia, ni sus datos: cada una tiene anotadas las originales. Un grupo que está dentro de genesis vuelve al deshacer genesis.

Esto deshace la agrupación, no lo que hicieron las migraciones. Para eso escribe otra migración.
