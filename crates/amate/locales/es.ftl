# Textos en español. Las mismas claves que en.ftl; una prueba lo comprueba.
# Solo Fluent simple: clave = texto, con argumentos { $nombre } (ADR 0004).

untitled = sin título { $number }

menu-file = Archivo
menu-edit = Edición
menu-encoding = Codificación
menu-line-endings = Fin de línea
menu-reopen-as = Reabrir como
menu-convert-to = Convertir a
menu-reopen-unavailable = Guarda primero: reabrir vuelve a leer el archivo del disco.

file-new = Nuevo
file-open = Abrir…
file-save = Guardar
file-save-as = Guardar como…
file-save-all = Guardar todo
file-close = Cerrar
file-quit = Salir
edit-undo = Deshacer
edit-redo = Rehacer
edit-cut = Cortar
edit-copy = Copiar
edit-paste = Pegar
edit-select-all = Seleccionar todo
line-ending-crlf = Windows (CRLF)
line-ending-lf = Unix y macOS (LF)
line-ending-cr = Mac clásico (CR)
line-ending-mixed = Mixto

tab-close = Cerrar { $name }
tab-modified = { $name } (sin guardar)
editor-label = Editor: { $name }
loading = Abriendo { $name }…

status-position = Línea { $line }, columna { $column }
status-selected = { $count } seleccionados

button-save = Guardar
button-discard = No guardar
button-cancel = Cancelar
button-ok = Aceptar
button-reload = Recargar del disco
button-keep = Conservar mi versión
button-overwrite = Sobrescribir
button-save-utf8 = Guardar como UTF-8

unsaved-title = ¿Guardar los cambios de «{ $name }»?
unsaved-detail = Si no los guardas, se pierden.
changed-title = «{ $name }» cambió en el disco
changed-detail = Otro programa lo modificó. Recargar reemplaza tu texto; puedes deshacerlo.
encode-title = «{ $character }» no existe en { $encoding }
encode-detail = Está en la línea { $line } de «{ $name }». No se escribió nada. UTF-8 admite cualquier carácter.
open-failed-title = No se pudo abrir «{ $name }»
save-failed-title = No se pudo guardar «{ $name }»

backup-failed-title = No se pudo respaldar el texto sin guardar
backup-failed-detail = { $detail } Mientras siga así, Amate pregunta antes de cerrar.
unreadable-title = Hay texto sin guardar que no se pudo recuperar
unreadable-detail = Quizá siga en { $paths }.

error-session-newer = La sesión es de una versión más nueva de Amate, así que esta no la toca.
error-not-found = El archivo o su carpeta no existe.
error-permission = No tienes permiso, u otro programa está usando el archivo.
error-read-only = El archivo es de solo lectura. Usa «Guardar como» para conservar tus cambios en otro archivo.
error-not-a-file = Es una carpeta o un dispositivo, no un archivo.
error-too-large = Pesa más de 1 GB, más de lo que Amate puede abrir.
error-decode = Su contenido no es { $encoding } válido.
error-interrupted = La escritura se cortó, pero tu texto completo está en { $copy } ({ $detail }).
error-other = { $detail }
error-already-open = Amate ya está abierto, pero no se le pudo avisar. { $detail }
error-unknown-option = Amate no conoce la opción «{ $name }».
