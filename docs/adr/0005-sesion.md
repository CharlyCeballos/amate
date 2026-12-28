# ADR 0005 — Sesión y texto sin guardar

Estado: **aceptada** (2026-12-22). El mantenedor pidió conservar los documentos sin guardarlos, como
Notepad++, y aprobó el plan.
Fecha: 2026-12-22.

## Contexto

Cerrar Amate, o que se cierre solo, no debe costar texto aunque nadie lo haya guardado. [Q03] lo pide
en `diario` (hito 2); se adelanta al hito 1. Cierra el hueco «Recuperación y sesión» de
[PROMPT.md](../PROMPT.md).

## Comportamiento

| Situación | Qué pasa |
| --- | --- |
| Salir con cambios | Cierra sin preguntar. Al abrir vuelven las pestañas, su texto y el cursor |
| Fallo, corte de luz o cierre del sistema | Se pierden, como mucho, los últimos 7 segundos |
| Cerrar una pestaña con cambios | Pregunta |
| Guardar, o elegir «No guardar» | La copia se borra |
| Otro programa cambió el archivo mientras tanto | Vuelve el texto propio y pregunta con cuál quedarse |
| Un archivo sin cambios ya no existe | No vuelve |
| No se puede escribir la copia | Avisa una vez, sigue intentando, y al salir pregunta |
| Abrir Amate otra vez | No hay segunda ventana: ver [0006](0006-una-ventana.md) |

El intervalo de 7 segundos, no preguntar al salir y preguntar al cerrar una pestaña son el
comportamiento documentado de Notepad++.

El historial de deshacer no se conserva.

## Dónde y cómo

| Sistema | Carpeta |
| --- | --- |
| Windows | `%LOCALAPPDATA%\Amate\session` |
| macOS | `~/Library/Application Support/Amate/session` |
| Linux | `$XDG_STATE_HOME/amate/session` o `~/.local/state/amate/session` |

- `session.toml` guarda la lista de pestañas, el lugar de la ventana y `schema_version = 1`.
- `<id>.txt` guarda el texto de cada documento sin guardar, en UTF-8 y sin adornos: se puede rescatar
  a mano con cualquier editor.
- `lock` y `request-<pid>.open` son de la ventana única ([0006](0006-una-ventana.md)).

**Orden de escritura:** los textos que cambiaron, luego el índice, y al final se borra lo que ya no se
usa. Cada archivo se escribe aparte, se sincroniza a disco y toma su nombre con `rename`. Un corte a
la mitad deja un texto de más, nunca uno de menos.

**Al leer no se descarta nada:**

- Un texto que el índice no menciona vuelve como documento sin título.
- Un índice dañado se entiende hasta donde se pueda; los textos vuelven igual.
- Un texto que no se puede leer se queda donde está, y Amate dice cuál es.
- Una sesión escrita por una versión más nueva no se toca.

El respaldo corre en otro hilo sobre una copia barata del rope, solo si algo cambió. El último, al
salir, sí se espera.

El índice es un subconjunto de TOML que escribe y lee Amate, sin crate. Cuando las preferencias
traigan uno, leerá los mismos archivos.

## Un detalle de eframe

Con la ventana minimizada, eframe llama a `App::logic` pero no a `App::ui`. La decisión de cerrar o
preguntar, y el respaldo, viven en `App::logic`: en `App::ui`, cerrar Amate minimizado perdía los
cambios sin preguntar.

## Consecuencias y límites

- **El texto sin guardar queda en claro en el perfil del usuario**, también el que nunca se quiso
  guardar, hasta que se guarda o se descarta. En Unix la carpeta es 0700 y los archivos 0600; en
  Windows heredan los permisos del perfil. No se cifra.
- No hay interruptor para apagarlo. Llega con las preferencias.
- Cada respaldo reescribe entero el documento que cambió. En archivos de cientos de MB es mucha
  escritura cada 7 segundos; el modo degradado de [Q11] tendrá que decidirlo.
- Al arrancar, los textos sin guardar se leen antes de mostrar la ventana.
- Una ruta que no es Unicode válido (posible en Linux) no se recuerda: su texto sin guardar vuelve
  como documento sin título.
- La posición del cursor se guarda junto con el siguiente cambio o al salir, no por sí sola.

## Mediciones

Windows 11, binario de release, mediana de 8 arranques en un escritorio oculto:

| Sesión | Hasta ver la ventana | Memoria privada | CPU en reposo (3 s) |
| --- | --- | --- | --- |
| Ninguna | 184 ms | 90 MB | 0 ms |
| 5 documentos pequeños sin guardar | 202 ms | 90 MB | 0 ms |
| 10 documentos de 1 MB sin guardar | 235 ms | 105 MB | 0 ms |

Sirven para comparar entre sí. En el escritorio normal, sin sesión, el arranque medido antes fue de
274 a 317 ms.

## Si sale mal

El formato vive en `crates/io/src/session.rs` y el momento de respaldar en
`crates/amate/src/session.rs`. Cambiar cualquiera de los dos no toca al otro.

## Pruebas

`crates/io/tests/session.rs` y `crates/amate/src/tests.rs`: cada fila de la tabla de comportamiento,
el índice cortado en cada byte, y cerrar con la ventana minimizada, con sesión y sin ella.

## Fuentes

Manual de Notepad++, consultado el 2026-12-22:
[Preferences > Backup](https://github.com/notepad-plus-plus/npp-usermanual/blob/274034fe0e057a495b5d44925970e1d6cf30df1b/content/docs/preferences.md)
y
[Files](https://github.com/notepad-plus-plus/npp-usermanual/blob/274034fe0e057a495b5d44925970e1d6cf30df1b/content/docs/files.md).
Notepad++ es una marca de su titular. Amate no está afiliado a Notepad++ ni a sus autores.
