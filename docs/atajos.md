# Atajos de teclado

Los de Notepad++ para las acciones que Amate ya tiene ([Q12], [Q23]). La tabla que ejecuta el programa
es `crates/amate/src/shortcuts.rs`; si cambia una, cambia la otra.

En macOS, Cmd ocupa el lugar de Ctrl, salvo donde el sistema reserva la combinación o tiene otra
costumbre para moverse por el texto.

## Archivos y pestañas

| Acción | Windows y Linux | macOS |
| --- | --- | --- |
| Nuevo | Ctrl+N | Cmd+N |
| Abrir | Ctrl+O | Cmd+O |
| Guardar | Ctrl+S | Cmd+S |
| Guardar como | Ctrl+Alt+S | Cmd+Option+S |
| Guardar todo | Ctrl+Mayús+S | Cmd+Mayús+S |
| Cerrar pestaña | Ctrl+W o clic central | Cmd+W o clic central |
| Pestaña siguiente | Ctrl+Tab o Ctrl+AvPág | Ctrl+Tab o Cmd+AvPág |
| Pestaña anterior | Ctrl+Mayús+Tab o Ctrl+RePág | Ctrl+Mayús+Tab o Cmd+RePág |
| Salir | Alt+F4 (del sistema) | Cmd+Q |
| Ir a los menús | F10 | F10 |

## Edición

| Acción | Windows y Linux | macOS |
| --- | --- | --- |
| Deshacer | Ctrl+Z o Alt+Retroceso | Cmd+Z |
| Rehacer | Ctrl+Y o Ctrl+Mayús+Z | Cmd+Y o Cmd+Mayús+Z |
| Cortar | Ctrl+X o Mayús+Supr | Cmd+X |
| Copiar | Ctrl+C o Ctrl+Insert | Cmd+C |
| Pegar | Ctrl+V o Mayús+Insert | Cmd+V |
| Seleccionar todo | Ctrl+A | Cmd+A |
| Borrar palabra | Ctrl+Retroceso y Ctrl+Supr | Option+Retroceso y Option+Supr |

Cortar y copiar sin nada seleccionado toman la línea entera.

## Moverse por el texto

Con Mayús, además, selecciona.

| Acción | Windows y Linux | macOS |
| --- | --- | --- |
| Palabra | Ctrl+← y Ctrl+→ | Option+← y Option+→ |
| Inicio y fin de línea | Inicio y Fin | Cmd+← y Cmd+→, o Inicio y Fin |
| Inicio y fin del documento | Ctrl+Inicio y Ctrl+Fin | Cmd+↑ y Cmd+↓ |
| Página | RePág y AvPág | RePág y AvPág |

Inicio va primero al primer carácter que no es un espacio, y si ya está ahí, a la columna 1.

## Línea de comandos

| Forma | Qué hace |
| --- | --- |
| `amate archivo` | Abre el archivo; si no existe, lo crea al guardar |
| `amate archivo:12` o `amate archivo:12:5` | Lo abre en la línea 12, o en la línea 12, columna 5 |
| `amate -n12 archivo` | Igual que en Notepad++: línea 12 |

Si existe un archivo que se llama literalmente `archivo:12`, gana el archivo.

## De dónde salen

Consultados el 2026-12-22, en versiones fijas:

- Código de Notepad++: [`Parameters.cpp`](https://github.com/notepad-plus-plus/notepad-plus-plus/blob/b8038606a5f26f70d7e9c3e64e7b32f59ef658ff/PowerEditor/src/Parameters.cpp),
  con los atajos por omisión de los menús y de Scintilla.
- Manual de Notepad++, capítulos
  [User Interface](https://github.com/notepad-plus-plus/npp-usermanual/blob/274034fe0e057a495b5d44925970e1d6cf30df1b/content/docs/user-interface.md),
  [Editing](https://github.com/notepad-plus-plus/npp-usermanual/blob/274034fe0e057a495b5d44925970e1d6cf30df1b/content/docs/editing.md),
  [Files](https://github.com/notepad-plus-plus/npp-usermanual/blob/274034fe0e057a495b5d44925970e1d6cf30df1b/content/docs/files.md)
  y [Command Prompt](https://github.com/notepad-plus-plus/npp-usermanual/blob/274034fe0e057a495b5d44925970e1d6cf30df1b/content/docs/command-prompt.md).

El manual pone Ctrl+Y en la fila del comando que va al final del documento. El código confirma que es
rehacer, y eso hace Amate.

F10, las teclas de macOS y `archivo:línea` son de Amate; Notepad++ no los define así.

Notepad++ es una marca de su titular. Amate no está afiliado a Notepad++ ni a sus autores.
