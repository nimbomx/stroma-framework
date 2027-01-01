# Imágenes

Una foto sale en varios tamaños, y cada pantalla baja solo el que le toca. Léela al mostrar fotos que suben las personas. Actívala con `stroma add imagenes`, que enciende la característica `images`.

## Hacer los tamaños

```rust ejemplos/src/bin/fotos.rs
let foto = Images::new().make(std::fs::read(&original)?).await?;
```

Salen en WebP, con 320, 640, 960, 1280 y 1920 pixeles de ancho. Cámbialos con `Images::widths`, y la calidad con `Images::quality`.

- Nunca sale una más grande que la original, ni una que pese más.
- Una foto de lado sale derecha, y conserva sus colores. Los datos ocultos, como el lugar, no pasan a los tamaños. En el original siguen.
- Un GIF o una imagen animada no tiene tamaños: `versions` queda vacío. Muestra el original.
- Trabaja fuera de los hilos que atienden, dos imágenes a la vez. Una foto de 12 megapixeles tarda medio segundo y ocupa unos 50 MB de memoria mientras tanto.

Hazlos una vez, cuando llega la imagen, y guárdalos. No pongas los tamaños en una ruta pública que los haga al pedirlos: cualquiera gastaría tu procesador.

## Mostrarla

```rust ejemplos/src/bin/fotos.rs
Shown { src: "/fotos/original.jpg", alt: "Un gato", width: foto.width, height: foto.height, versions: &tamanos, sizes: "50vw", ..Shown::default() };
```

`Shown::html` escribe la etiqueta. `sizes` dice qué tan ancha se ve en tu diseño: si falta, el navegador supone toda la pantalla y baja de más. La imagen principal de arriba lleva `first: true`. Las demás esperan a que la persona se acerque.

Mide el resultado con [velocidad.md](velocidad.md).
