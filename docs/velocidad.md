# Velocidad

Mide qué tan rápido abre una página y qué la hace lenta. Léela antes de publicar, o cuando una página se siente pesada.

```sh
stroma speed http://localhost:8080/
```

Abre la página en Chrome como un teléfono con red lenta, con Lighthouse, de Google. Escribe cuatro notas de 0 a 100, lo que tarda en verse y qué mejorar.

| Opción | Hace |
| --- | --- |
| `--desktop` | Mide como una computadora |
| `--min 90` | Termina con error si alguna nota es menor. Sirve para una prueba automática |
| `--json` | El informe completo, para un agente o un programa |
| `--yes` | Baja Lighthouse sin preguntar, si falta |

Necesita Chrome y Node 22.19 o posterior en la máquina que mide, no en el servidor. Lighthouse se baja de npm a tu carpeta personal la primera vez, unos 95 MB. Tu proyecto no cambia y su programa no pesa más.

## Leer el resultado

| Medida | Bien |
| --- | --- |
| Aparece lo primero | hasta 1.8 s |
| Aparece lo principal | hasta 2.5 s |
| Tiempo sin responder | hasta 200 ms |
| Cuánto salta la página | hasta 0.1 |

- Mide el programa compilado con `--release`.
- La nota cambia unos puntos de una vez a otra. Compara varias antes de decidir.
- Es una simulación en tu máquina, no lo que viven tus visitantes.
- Si lo principal tarda, casi siempre es una foto: [imagenes.md](imagenes.md).
