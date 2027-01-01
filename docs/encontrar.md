# Que te encuentren: buscadores y agentes

Reglas para que un buscador, un chat o un agente encuentre una página, la entienda y la cite bien. Léela al crear una página pública o cambiar su dirección.

A lo de los chats le dicen GEO o AEO. [Google](https://developers.google.com/search/docs/fundamentals/ai-optimization-guide) dice que para sus respuestas con IA cuenta lo mismo que para buscar, así que casi todo es una sola lista.

## Reglas

| | Haz |
| --- | --- |
| E1 | Un `title` distinto en cada página, que diga qué hay en ella |
| E2 | Una descripción escrita para esa página, en una o dos frases. No la repitas en todas |
| E3 | Una sola dirección por página, completa, en `canonical`. Si cambia, redirige con 301 |
| E4 | Las versiones en otros idiomas se nombran entre sí con `hreflang`, y cada una también a sí misma |
| E5 | Open Graph, para que al compartir salgan título, texto e imagen |
| E6 | Datos de schema.org solo de lo que se ve en la página. Nunca opiniones o precios que no están |
| E7 | `robots.txt` pide no visitar lo privado. Para que algo no salga en un buscador usa `noindex`, y déjalo leer: si `robots.txt` lo cierra, nadie ve el `noindex` |
| E8 | `sitemap.xml` con lo que quieres que se encuentre. La fecha de cambio es la verdadera, o no va |
| E9 | El contenido sale en el HTML del servidor, con enlaces `a href`. Muchos robots no corren JavaScript |
| E10 | 404 para lo que no existe y 503 para una falla. Nunca un 200 que dice «no encontrado» |
| E11 | La respuesta primero, y luego el detalle. Datos propios con su cifra, su fecha y su fuente, y quién lo escribe |
| E12 | Rápida y quieta: poco JavaScript, imágenes con su tamaño |

## Qué tiene respaldo y qué es apuesta

Se vende mucho humo con esto. A diciembre de 2026:

| Técnica | Qué se sabe | Aquí |
| --- | --- | --- |
| HTML semántico y nombres accesibles | Los agentes que navegan leen el árbol de accesibilidad. Lo dicen [Google](https://web.dev/articles/ai-agent-site-ux) y Lighthouse | Sí, en `accesibilidad` |
| Dejar pasar a los robots de búsqueda | [OpenAI](https://developers.openai.com/api/docs/bots) y [Anthropic](https://support.claude.com/en/articles/8896518) lo piden para citarte | Sí, abiertos |
| Cifras, citas y fuentes en el texto | Ayudan cuando el modelo ya leyó tu página. No está probado que lo hagan llegar a ella | Sí, si son verdad |
| schema.org | Da resultados enriquecidos en Google. No hace falta para sus respuestas con IA | Sí, lo mínimo |
| Markdown de cada página | Algunos agentes lo piden, como Claude Code y Cursor. Google lo ignora | Apuesta barata |
| `llms.txt` | Google lo ignora. En 38,000 sitios que lo tienen, 97 % no recibió ni una visita en un mes, según [Ahrefs](https://ahrefs.com/blog/llmstxt-study/) | Apuesta barata, con `page::llms` |
| `Content-Usage` en `robots.txt` | Es un [borrador del IETF](https://datatracker.ietf.org/doc/draft-ietf-aipref-attach/) | Sí, pide que no entrenen |
| Meta tags «para IA» | Ningún buscador ni chat grande dice que los lea | No |
| Partir el texto en trozos, o reescribirlo para la IA | Google dice que no hace falta | No |
| Repetir palabras clave, comprar menciones, una página por cada pregunta | No ayuda, o te castiga | Nunca |

## Una página

`Site` guarda lo que comparten todas, y `Page` lo que se dice de una:

```rust stroma-cli/plantilla/src/paginas.rs
let p = Page { title: NOMBRE, description: "Di aquí, en una o dos frases, qué es y para quién.", path: "/", ..Page::default() };
```

De ahí salen E1 a E6. Otros campos de `Page`:

| Campo | Para |
| --- | --- |
| `hidden` | Cuentas, resultados de una búsqueda, borradores y errores |
| `article` | Algo con fecha y autor |
| `translations` | La misma página en otros idiomas |
| `image`, `image_alt` | Lo que sale al compartirla |
| `feed`, `markdown` | Su RSS, y su texto en Markdown |

En una lista con páginas, `path` lleva su número, como en `/blog?pagina=2`.

## Los robots

```rust stroma-cli/plantilla/src/paginas.rs
Robots::new(self.cuentas.rules().origin()).private("/cuenta").private("/notas").into_response()
```

`robots.txt` pide, no protege: lo privado va detrás de un guard. Todo lo demás queda abierto para buscar.

De fábrica también pide que no entrenen modelos con tu sitio. Sigues saliendo en Google, y los robots que buscan para ChatGPT y Claude sí entran, porque son otros. Google es la excepción: con [un solo permiso](https://developers.google.com/crawling/docs/google-extended) decide el entrenamiento y si la app de Gemini usa tu sitio para contestar, así que también le niegas lo segundo. No cambia tu lugar en su buscador ni en sus resúmenes con IA. Si quieres apoyar el entrenamiento, agrega `.allow_training()`.

## Para agentes

`page::wants_markdown` dice si quien pide prefiere Markdown, para darle el texto de la página en lugar del HTML. `page::llms` arma `/llms.txt`, con las páginas que vale la pena leer.

Para que un agente haga cosas y no solo lea, dale herramientas: `stroma guide herramientas`.

## Comprueba

1. `review` en tus pruebas encuentra lo que falta de E1, E2, E3 y E6.
2. Mira la página sin JavaScript. ¿Está todo el texto?
3. Ya publicada, pásala por [Rich Results Test](https://search.google.com/test/rich-results) y agrega el mapa en Search Console y en Bing Webmaster Tools.

Nadie puede prometer un lugar en un buscador ni una cita en un chat. No lo prometas tú.
