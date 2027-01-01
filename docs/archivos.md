# Archivos y buckets

Guarda archivos en una carpeta, en Cloudflare R2 o en Amazon S3, con el mismo código. Léela al recibir, guardar o enseñar archivos.

## Activar un lugar

```sh
stroma add r2            # o carpeta, s3. Sin nombre, pregunta
cargo run -- files check # escribe, lee y borra un archivo de prueba
```

`add` escribe `archivos.rs` en `src/`, enciende la característica de esa empresa en Cargo.toml, monta `files check` y deja las variables en `.env.example`. Solo entra la que elegiste. Para cambiar de empresa corre `add` otra vez: quita la anterior, pero no mueve los archivos.

| Lugar | Variables | De dónde salen |
| --- | --- | --- |
| `carpeta` | `ARCHIVOS_CARPETA` | Una ruta de este servidor |
| `r2` | `R2_CUENTA`, `R2_BUCKET`, `R2_LLAVE`, `R2_SECRETO` | Cloudflare, R2, un token de API con lectura y escritura de objetos en ese bucket |
| `s3` | `S3_REGION`, `S3_BUCKET`, `S3_LLAVE`, `S3_SECRETO` | AWS, un usuario de IAM con `GetObject`, `PutObject`, `DeleteObject` y `ListBucket` |

En tu máquina, `ARCHIVOS_CARPETA=./archivos` gana sobre el bucket y no necesitas llaves. `S3_ENDPOINT` apunta a otro servidor compatible, como MinIO. Las llaves van en el entorno, nunca en el código.

## Guardar

La clave es una ruta sin acentos ni espacios, y su terminación dice el tipo:

```rust ejemplos/src/bin/album.rs
let nombre = format!("{}.png", auth::secret());
self.archivos.put(&format!("fotos/{nombre}"), datos).await?;
```

Un módulo recibe `Files` en su constructor, como recibe `Db`. Para un archivo del disco usa `put_file` y `get_file`, que no lo cargan en memoria. Guarda la clave en tu tabla y saca de ahí tus listas. `list` lee todas las claves de una carpeta, y es para mantenimiento, como borrar lo que ninguna fila usa.

`forever()` dice que una clave nunca cambia de contenido, y los navegadores guardan el archivo un año.

## Enseñar

```rust ejemplos/src/bin/album.rs
async fn ver(&self, nombre: String, #[extract] h: HeaderMap) -> Response {
    self.archivos.serve(&format!("fotos/{nombre}"), &h).await
}
```

Desde una carpeta manda el archivo, por partes si se lo piden, como hace Safari con un video. Desde un bucket redirige a una dirección que vence en una hora. Comprueba antes que la persona pueda verlo: quien tenga esa dirección lo abre.

## Subir directo al bucket

Un video no tiene que pasar por tu servidor. Da una dirección y el navegador sube con `PUT`:

```rust ejemplos/src/bin/album.rs
subir_a: self.archivos.upload_link(&format!("fotos/{nombre}"), 300)?
```

- La subida lleva el `Content-Type` de `kind_of` para esa clave, o el bucket la rechaza.
- El bucket necesita una regla CORS que acepte `PUT` desde tu sitio. Se pone en su panel.
- La dirección no limita el tamaño ni revisa el contenido. Mira `size` y revisa el archivo antes de usarlo.
- Con una carpeta devuelve `None`: recibe el archivo en una ruta tuya.

## Si falla

`FilesError::Refused` lo repara una persona, y dice qué: la llave, el secreto, el bucket o la región. `FilesError::Down` puede funcionar más tarde. En un trabajo de la cola, `?` convierte los dos en un reintento.

- Una llave de S3 sin `ListBucket` responde 403 cuando un archivo no existe.

## Probar

`Files::memory()` guarda en memoria. Para probar contra un servidor compatible con S3, `stroma/tests/archivos.rs` dice qué variables poner.
