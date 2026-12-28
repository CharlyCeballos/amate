# ADR 0002 — Estructura del documento

Estado: **aceptada** (2026-12-22): `ropey` 1.6. El mantenedor la aprobó sobre `crop` y `jumprope`.
Fecha: 2026-12-22.

## Contexto

El texto en memoria tiene que insertar y borrar en cualquier punto de un archivo grande sin copiarlo
entero ([Q25]), saber dónde empieza cada línea, y no perder nada al deshacer. Además, el núcleo
necesita desde el primer día varias selecciones y varias vistas del mismo documento, porque
añadirlas después obliga a rehacerlo.

## Candidatos (datos del 2026-12-22)

| | ropey | crop | jumprope |
| --- | --- | --- | --- |
| Último release | 1.6.1, 2023-10-18 (2.0.0-beta.1, 2025-08-02) | 0.4.3, 2025-04-25 | 1.1.2, 2023-05-15 |
| Descargas recientes | 7 249 249 | 242 690 | 32 398 |
| Dependencias transitivas | 3 | 3 | 9-10 |
| Licencia | MIT | MIT | ISC o Apache-2.0 |
| `cargo deny` | ok | ok | ok |
| Índice de líneas | Sí; se elige qué caracteres cortan línea | Sí, solo LF y CRLF | No |
| Posiciones | Caracteres; convierte a bytes y UTF-16 | Bytes | Caracteres |

## Decisión

`ropey` 1.6 con `default-features = false` y las features `cr_lines` y `simd`: cortan línea CR, LF y
CRLF, y nada más, igual que en Notepad++. Con las features por omisión también cortarían U+2028, VT
y otros, y los números de línea no coincidirían con los de otras herramientas.

`jumprope` no tiene índice de líneas. `crop` no reconoce CR suelto, que [Q05] pide.

Encima del rope, `amate-core` define:

- **Posiciones en caracteres**, que es como indexa `ropey` 1.6. El cursor, además, solo se detiene en
  límites de grafema (`unicode-segmentation`).
- **Deshacer lineal** por transacciones. Una ráfaga de tecleo es un paso; el estado guardado es un
  punto del historial, así que deshacer hasta él quita la marca de modificado.
- **Selecciones por vista**, siempre ordenadas y fusionadas. La interfaz usa una; el núcleo ya admite
  varias.

## Consecuencias

- Una edición aleatoria de semilla fija se compara contra un `String`, y después se deshace y se
  rehace entera (`crates/core/tests/editing.rs`).
- El historial no tiene tope de memoria. Lo necesitará el modo degradado para archivos grandes
  ([Q11]).
- `ropey` 2 indexa por bytes. Migrar tocará `document.rs` y `movement.rs`, no la interfaz.

## Si sale mal

El rope solo se usa dentro de `amate-core`, salvo `Document::line`, que devuelve un `RopeSlice`.
Cambiarlo por `crop` es reescribir ese crate con las mismas pruebas.

## Fuentes

API de crates.io (`/api/v1/crates/<nombre>`) y `cargo deny check` sobre un proyecto vacío con cada
crate, para los cuatro destinos de `deny.toml`. Consultados el 2026-12-22.
