# ADR 0004 — Diálogos del sistema y textos de la interfaz

Estado: **aceptada** (2026-12-22): `rfd` 0.18 y un cargador propio de `.ftl`. El mantenedor aprobó
las dos.
Fecha: 2026-12-22.

## Diálogos de Abrir y Guardar

| | rfd | native-dialog | tinyfiledialogs |
| --- | --- | --- | --- |
| Último release | 0.18.0, 2026-11-07 | 0.9.7, 2026-05-30 | 3.9.1, 2022-03-27 |
| Descargas recientes | 28 261 856 | 249 494 | sin medir |
| Dependencias (Win/Linux/macOS) | 5 / 7 / 13 | 12 / 20 / 19 | sin medir |
| Licencia | MIT | MIT | — |
| `cargo deny` | ok | ok | **falla**: compila C ([Q19]) y su licencia |

**Decisión:** `rfd` sin features por omisión y solo con `xdg-portal`. En Linux usa el portal del
escritorio, sin GTK; carga `libdbus` al ejecutar y, si no hay portal, prueba `zenity`. Con las
features por omisión serían 29 dependencias en Linux.

**Límite:** en un Linux sin portal ni `zenity`, Abrir y Guardar como no muestran nada. Quedan la línea
de comandos y arrastrar archivos.

## Textos

| | fluent-bundle | rust-i18n | gettext-rs | Cargador propio |
| --- | --- | --- | --- | --- |
| Último release | 0.16.0, 2025-05-22 | 4.2.4, 2026-09-29 | 0.9.0, 2026-11-29 | — |
| Descargas recientes | 11 388 079 | 3 330 901 | sin medir | — |
| Dependencias | 20 | 71 | sin medir | 0 |
| Licencia | Apache-2.0 o MIT | MIT | MIT | la de Amate |
| `cargo deny` | ok | ok | **falla**: compila C ([Q19]) | — |

**Decisión:** un cargador propio (`crates/amate/src/i18n.rs`) que lee la parte simple de Fluent:
`clave = texto`, con argumentos `{ $nombre }`. No tiene plurales ni selectores. Los archivos ya son
`.ftl`, así que el día que un texto los necesite se cambia el cargador por `fluent-bundle` sin
reescribir las traducciones.

El idioma sale del sistema (`sys-locale`, que ya venía con egui): español si lo es, inglés si no. Una
prueba comprueba que `en.ftl` y `es.ftl` tengan las mismas claves y los mismos argumentos.

## Si sale mal

Los diálogos están detrás del trait `FilePicker` y los textos detrás de `Texts`: cambiar cualquiera de
los dos toca un solo archivo.

## Fuentes

API de crates.io y `cargo deny check` sobre un proyecto vacío con cada crate. Consultados el
2026-12-22.
