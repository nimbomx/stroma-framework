# Interfaz

Reglas para que una página parezca hecha para su producto y no salida de un molde. Léela antes de dibujar o cambiar una pantalla, un texto o un estilo.

Cuando dos cosas se contradicen, gana la primera: lo que pide la persona, `reglas/proyecto.md`, las reglas de la base, tus costumbres. Si una petición choca con una regla, hazla y dilo en una línea.

## 1. Decide antes de dibujar

Prohibir un molde lleva al siguiente: quien deja el degradado morado cae en crema, serif y terracota. Por eso primero se decide. Si `reglas/proyecto.md` no dice estas cuatro cosas, propónlas, escríbelas ahí y avisa.

1. **Para quién y dónde.** Quién la usa, qué viene a hacer y con qué aparato.
2. **De dónde sale el aspecto.** El color y la letra vienen del tema: sus materiales, sus objetos, su oficio. Si sirven igual para otro producto, busca otra vez.
3. **Qué se ve primero.** Una sola cosa, hecha con contenido real: una foto, un mapa, el dato que vienen a buscar.
4. **Qué queda callado.** Todo lo demás.

## 2. Parte de lo que ya hay

La hoja de Stroma trae el aspecto de Blood: fondo liso, grises neutros, un acento, líneas de 1 px, sin sombras y letra del sistema. Sirve tal cual en paneles, formularios y cuentas.

- Usa sus clases y sus variables. No escribas un color, un espacio o una esquina a mano si hay variable.
- Espacios: 4, 8, 12, 16, 24 y 32 px, de `--space-xs` a `--space-2xl`. Esquinas: 4, 6, 8 y 12 px, de `--radius-sm` a `--radius-xl`.
- `--accent` es para la acción principal, lo elegido y el foco. `--danger`, `--ok` y `--warn` son para estados. `--ok` es verde: úsalo solo si una palabra, un icono o el texto normal no lo dicen igual de claro. «Pagado» no necesita color.
- Una página pública lleva su propio acento y su propia letra. Negro con un acento rojo es el aspecto de Blood; sin cambiarlo, también es un molde.

`stroma guide apariencia` dice cómo se cambian.

## 3. Reglas

Cada una tiene un nombre fijo para que `reglas/proyecto.md` pueda cambiarla.

### Decoración

| | Evita | Haz | Vale si |
| --- | --- | --- | --- |
| D1 | Degradados, brillos, vidrio y sombras de color | Un color liso | Una máscara avisa que hay más por ver |
| D2 | Crema con serif y terracota; negro con un solo acento chillón; falso periódico de líneas finas | El aspecto que decidiste en el paso 1 | Es la marca |
| D3 | Una franja de color a un lado de una caja | Espacio, un fondo suave o un borde completo | |
| D4 | Tarjetas dentro de tarjetas, o todo en tarjetas iguales | Espacio y un título. Tarjeta solo para lo que se toma como una pieza | Una tabla densa |
| D5 | Emojis o signos como ✓ y → en lugar de iconos | Un juego de iconos de línea, o solo la palabra | Lo escribió una persona |
| D6 | Un destello en lo que hace un modelo | El nombre de la acción | |
| D7 | Puntos que laten y sellos de «en vivo» o «verificado» sin un estado detrás | Muéstralos cuando el estado cambia de verdad | |
| D8 | Colores distintos solo por variar | Neutro. Cada color significa una cosa | El color es el dato |
| D9 | Cuadrícula, puntos o ruido de fondo | Fondo liso | Es un lienzo, un plano o una gráfica |
| D10 | Un dibujo que se hace pasar por foto o por el producto real; gráficas sin datos | La foto real. Si todavía no hay, un dibujo propio del tema, que se note que es dibujo y esté bien hecho. Si no sale bien, nada | |
| D11 | Monoespaciada para parecer técnico | Solo para código y para lo que se copia tal cual | |
| D12 | Verde o morado como color de la página, en todos sus tonos: menta, salvia, esmeralda, lima, lila, violeta, índigo | Otro color que salga del tema, o neutro | Es de la marca, o lo pide la persona. Si el tema te lleva ahí, busca otro de sus colores |

### Textos

| | Evita | Haz | Vale si |
| --- | --- | --- | --- |
| T1 | Una etiqueta pequeña o en mayúsculas encima del título | Bórrala | |
| T2 | 01, 02, 03 en cosas sin orden | Quita los números | Son pasos |
| T3 | Una palabra del título en otro color, cursiva o negrita | El título entero igual | |
| T4 | Lemas y promesas: potencia, eleva, sin esfuerzo, «no es X, es Y» | Di qué hace, con el dato que solo vale para este producto | |
| T5 | Cifras, clientes o testimonios inventados | Contenido real, o nada. Marca los ejemplos como ejemplos | |
| T6 | Una ayuda que repite la etiqueta; un párrafo que repite el título | Bórrala | Resuelve una duda frecuente |
| T7 | Enviar, Aceptar, Confirmar | Verbo y objeto: Mandar invitación. El mismo nombre en todo el camino | Cancelar y Cerrar |
| T8 | «¡Ups! Algo salió mal» | Qué pasó, dónde y cómo se arregla. Si no se sabe la causa, qué quedó a salvo | |
| T9 | Palabras del sistema: identificadores, códigos, «sincronización iniciada», notas para quien programa | Las palabras de quien lo usa | Es gente experta y son sus términos |
| T10 | «¡Buenos días, Ana!» | Un título que diga qué hay: 3 pedidos por empacar | |
| T11 | Rayas, puntos medios y flechas como adorno; Mayúscula En Cada Palabra | Puntuación común y mayúscula solo al empezar | Rangos y migas de pan |
| T12 | Fechas, dinero o unidades escritos de varias formas; mezclar tú y usted | Una forma para cada cosa | |

### Jerarquía

| | Evita | Haz | Vale si |
| --- | --- | --- | --- |
| J1 | Varios botones llenos compitiendo | Un `primary` por vista. Los demás, normales o `ghost` | |
| J2 | Título centrado, dos botones, fila de logos y tres tarjetas iguales | Abre con lo más propio del producto y dale a cada sección la forma de su contenido | |
| J3 | Una cifra enorme con etiqueta y datos alrededor, porque sí | Muéstrala si alguien viene por ella | Un tablero |
| J4 | Un estado en cada fila | Marca solo lo que se sale de lo normal | Se busca por estado |
| J5 | Un tamaño de letra para cada cosa | Tres o cuatro. Lo demás, con peso y color | |
| J6 | Filtros, métricas y datos que nadie pidió | Bórralos hasta que lo principal quede primero | |
| J7 | Acciones lejos de lo que cambian | En la fila o el bloque que cambian | Actúan sobre varios |

### Orden

| | Evita | Haz |
| --- | --- | --- |
| O1 | Bordes que casi coinciden, por 1 a 8 px | Un borde izquierdo y uno derecho por columna, medidos |
| O2 | El mismo espacio en todo | Poco dentro de un par, medio entre elementos, mucho entre grupos |
| O3 | Ancho, título o botones distintos en cada página | Lo mismo en todas |
| O4 | Cifras de una columna alineadas a la izquierda | A la derecha, con los mismos decimales y `tabular-nums` |
| O5 | La misma esquina en todo | La de adentro es la de afuera menos el espacio entre las dos |
| O6 | Datos en una línea separados por puntos o barras | Cada dato en su columna o su renglón |
| O7 | Todo centrado | Texto a la izquierda. Centra solo lo corto y solo |

### Comportamiento

| | Evita | Haz |
| --- | --- | --- |
| C1 | Secciones que aparecen al bajar; tarjetas que se levantan al pasar | Muéstralo de una vez. Mueve algo solo como respuesta a la persona |
| C2 | Que solo un enlace pequeño abra la fila | La fila completa, con señal al pasar el puntero |
| C3 | Un diálogo que abre otro; «¿Seguro?» para todo | El paso ahí mismo, y deshacer cuando se pueda |
| C4 | Avisos de éxito por algo que ya se vio | Avisa si no se ve, si se puede deshacer o si falló |
| C5 | Cosas que saltan al cargar | Reserva el tamaño de imágenes y mensajes seguros |
| C6 | «No hay nada» antes de terminar de cargar | Un solo lugar reservado, y luego el contenido |
| C7 | Filtros, búsqueda y pestañas que se pierden al recargar | En la dirección, sin datos privados |

### Calendarios y agendas

| | Evita | Haz |
| --- | --- | --- |
| G1 | El mes completo en el teléfono, con puntos que no dicen nada | La lista del día, y una tira para cambiar de día. El mes solo para elegir una fecha |
| G2 | Un color distinto para cada cita | Un color por lo que la persona separa: quién atiende o en qué estado va. Dilo también con palabras |
| G3 | Citas que se tapan cuando coinciden | Lado a lado, con el ancho repartido. Si no caben, cuántas más hay |
| G4 | Empezar a medianoche | Empezar en la hora de abrir, con el día de hoy y una línea en la hora actual |
| G5 | Crear o mover solo arrastrando | También con un botón y un formulario. Arrastrar es un atajo |
| G6 | Una hora sin zona cuando hay personas en varias | La hora del lugar donde ocurre, y dilo |

### Conversaciones

| | Evita | Haz |
| --- | --- | --- |
| H1 | Bajar solo mientras la persona lee lo anterior | Baja solo si ya estaba abajo. Si no, un botón con cuántos mensajes hay nuevos |
| H2 | Nombre, foto y hora en cada mensaje | Una vez por grupo del mismo autor, y la hora cuando pasó un rato |
| H3 | Distinguir quién habla solo por el color o el lado | También con el nombre |
| H4 | Un mensaje que falló y desaparece | Se queda en su lugar, con el motivo y un botón para mandarlo otra vez |
| H5 | Perder lo escrito al cambiar de conversación | Guárdalo como borrador |
| H6 | El campo tapado por el teclado del teléfono. `100dvh` no lo evita | `typing: true` en la `Page`, que achica la página con el teclado. En Safari todavía no sirve: ahí usa la altura de `visualViewport`. Pruébalo en un iPhone |

### Del escritorio al teléfono

| | Evita | Haz |
| --- | --- | --- |
| M1 | Apilar las columnas en el orden de la computadora | Decide qué viene a hacer alguien de pie y con una mano. Eso va primero |
| M2 | Lista y detalle a la vez, los dos apretados | Una pantalla para cada uno, con regreso |
| M3 | Cambiar el orden con `order` en CSS | El mismo orden en el HTML, porque el teclado y el lector de pantalla siguen ese |
| M4 | Una tabla que se mueve de lado para leer un solo registro | Cada fila como un bloque con sus dos o tres datos importantes. Si se comparan columnas, que se mueva la tabla dentro de su caja, no la página, y también con el teclado |
| M5 | La acción principal al final de una página larga | Fija abajo, si es la que se usa cada vez |
| M6 | Una fila que se desliza de lado y parece completa, porque el corte cae justo entre dos opciones | Que la última se vea a la mitad, a 360, 390 y 430 px. Si son cuatro o menos, que quepan todas |

### Para todas las personas

El contraste, el teclado y las etiquetas están en [accesibilidad](accesibilidad.md), con los nombres A1 a A14. No son de gusto.

## 4. Revisa lo que hiciste

1. Abre cada página a 390 y a 1280 px, en claro y en oscuro. Mírala también vacía, con un solo elemento, con textos muy largos y con un error.
2. Mide los bordes, los espacios y las esquinas con `getBoundingClientRect`. No los calcules a ojo.
3. Busca en el código `gradient`, `border-left`, `uppercase`, `letter-spacing`, `backdrop-filter`, `box-shadow`, `IntersectionObserver`, `✓`, `→` y ` · `. Cada resultado necesita una razón. Revisa también cada color que escribiste: si es verde o morado, la razón es la marca o la persona.
4. Haz una pasada que solo borra. ¿Alguien extrañaría esto? No borres información, funciones ni nombres accesibles.
5. Tapa el nombre del producto. Si la página serviría para otro, vuelve al paso 1.
6. Di qué cambiaste, qué dejaste a propósito y qué no pudiste revisar.

## De dónde salen

Escritas para Stroma. Parten de [unslop-ui](https://github.com/una/unslop-ui), de Una Kravets (MIT), basada en los videos de gokhan, y se contrastaron con [frontend-design](https://github.com/anthropics/skills/tree/main/skills/frontend-design) de Anthropic e [Impeccable](https://github.com/pbakaus/impeccable) (Apache 2.0), y con [Taste Skill](https://github.com/leonxlnx/taste-skill) y [Web Interface Guidelines](https://github.com/vercel-labs/web-interface-guidelines) de Vercel (MIT).
