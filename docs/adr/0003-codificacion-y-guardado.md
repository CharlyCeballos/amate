# ADR 0003 — Codificación y guardado

Estado: **aceptada** (2026-12-22), con el plan de la tanda A del hito 1.
Fecha: 2026-12-22.

## Contexto

Abrir un archivo y guardarlo sin tocarlo tiene que dejar los mismos bytes, y ningún fallo a media
escritura puede costar el texto. Las dos cosas se deciden juntas: qué se entiende al leer y cómo se
escribe.

## Codificación

Solo con la biblioteca estándar: UTF-8, UTF-16 LE y BE (con y sin BOM), Windows-1252 e ISO-8859-1.

1. Si hay BOM, manda el BOM.
2. Si no, y los bytes son UTF-8 válido, es UTF-8.
3. Si no, es Windows-1252. Los cinco bytes que esa tabla no define se conservan como controles C1,
   así que cualquier secuencia de bytes se abre y se guarda igual.

Un BOM seguido de bytes inválidos también cae en Windows-1252: el texto se ve mal, pero no se pierde.

Al guardar **nunca se sustituye un carácter**. Si uno no cabe en la codificación, no se escribe nada
y Amate dice cuál es, en qué línea está, y ofrece UTF-8.

`encoding_rs` (0.8.44) y `chardetng` (1.0.0) quedan fuera por ahora. Hacen falta para Shift-JIS, GBK y
demás ([Q05]); hoy esos archivos se abren como Windows-1252: se ven mal, pero se guardan intactos.

Los fines de línea mezclados se conservan. Lo que se escribe o se pega toma el del documento, y solo
se convierte el archivo entero si el usuario lo pide.

## Guardado

Primero se escribe una copia completa junto al original y se sincroniza a disco (`fsync`). Después:

| Caso | Cómo se reemplaza |
| --- | --- |
| Unix, sin enlaces duros y con el mismo dueño y grupo | `rename` atómico, con los permisos del original |
| Windows, enlaces duros u otro dueño | Se sobrescribe en el lugar y al final se borra la copia |

Sobrescribir en el lugar conserva en Windows las ACL, los flujos alternos, la fecha de creación y los
enlaces duros. `ReplaceFileW` sería atómico, pero exige `unsafe`, que el workspace prohíbe. Si la
escritura se corta, la copia se queda y el error dice dónde está.

Además:

- Los enlaces simbólicos se siguen: el enlace sobrevive y cambia su destino.
- Los archivos de solo lectura se rechazan.
- Si la fecha o el tamaño en disco no son los que se leyeron, Amate pregunta antes de sobrescribir.
  También lo revisa al volver a la ventana.

## Consecuencias y límites

- En Windows hay un instante en que el archivo está a medias. Si se va la luz justo ahí, el texto
  completo queda en `.amate-<proceso>-<n>.tmp`, en la misma carpeta; hoy Amate no lo busca solo al
  volver a abrir.
- En Unix, el `rename` pierde los atributos extendidos y las etiquetas de SELinux.
- Entre la revisión del disco y la escritura hay una ventana mínima en que otro programa puede
  escribir.
- Un cambio que conserva fecha y tamaño no se detecta.
- El guardado corre en el hilo de la interfaz. Un disco de red lento la congela mientras escribe.
- Tope de 1 GB por archivo.

## Si sale mal

Si las copias huérfanas aparecen en la práctica, el siguiente paso es ofrecer recuperarlas al abrir.
Si hace falta atomicidad en Windows, `atomic-write-file` (0.3.1) es el primer candidato a comparar.

## Pruebas

`crates/core/tests/encoding.rs` y `crates/io/tests/files.rs`: BOM, UTF-16, Windows-1252, Shift-JIS,
binario, línea de 10 MB, solo lectura, enlaces, archivo bloqueado, ruta con emoji y de más de 260
caracteres.
