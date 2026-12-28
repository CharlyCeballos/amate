# ADR 0006 — Una sola ventana, y siempre donde se cerró

Estado: **aceptada** (2026-12-22). El mantenedor pidió las dos cosas y aprobó el plan.
Fecha: 2026-12-22.

## Contexto

Con varias ventanas, solo la primera conserva lo que no se guardó ([0005](0005-sesion.md)). Y al
abrir, el sistema elegía el lugar. Cierra parte del hueco «Modelo de proceso» de
[PROMPT.md](../PROMPT.md).

## Comportamiento

| Situación | Qué pasa |
| --- | --- |
| Abrir Amate con Amate ya abierto | La ventana que hay pasa al frente, aunque esté minimizada |
| `amate archivo.txt:12` con Amate abierto | Se abre como pestaña en esa ventana, en esa línea |
| Varios lanzamientos a la vez | Queda una ventana, con todos los archivos |
| Se lanza mientras la otra se cierra, o la otra muere | El que espera abre su propia ventana, con la sesión y su archivo |
| Cerrar y volver a abrir | Misma posición y tamaño, al píxel; maximizada, si lo estaba |
| Cerrar minimizada | Vuelve visible, en el lugar de antes |
| La posición quedó fuera de los monitores | La elige el sistema; el tamaño se conserva |

Notepad++ también usa una sola ventana por omisión.

## Una ventana

El dueño es quien tiene el candado `lock` de la carpeta de la sesión (`File::try_lock`). Lo conserva
mientras viva el proceso, y el sistema lo suelta si muere.

Los demás procesos dejan una nota, `request-<pid>.open`, con su carpeta actual y sus argumentos, y
esperan sin ventana a que pase una de dos cosas:

- **La nota desaparece:** la ventana la atendió. El proceso termina.
- **El candado se libera:** el proceso retira su nota y abre él la ventana.

Así, un archivo que alguien pidió abrir no se pierde, se cierre quien se cierre. La ventana borra la
nota solo cuando va a atenderla; si ya se está cerrando, la deja para el que espera.

La ventana se entera porque un hilo mira la carpeta 5 veces por segundo.

| | Archivo en la carpeta | `interprocess` | `uds_windows` | Puerto local |
| --- | --- | --- | --- | --- |
| Crate nuevo | No | Sí | Sí (ya está en `Cargo.lock`, para Linux) | No |
| Permisos | Los de la carpeta | Propios | Los de la carpeta | Cualquier proceso del equipo puede conectarse |
| Carpeta en FAT o exFAT (portátil en USB) | Sí | Sí | No | Sí |
| Costo en reposo | Cerca de 0.1 % de un núcleo | 0 | 0 | 0 |

**Decisión:** el archivo. Cuando `std::os::windows::net` se estabilice, los sockets locales quitan ese
costo sin sumar un crate.

## El lugar

`session.toml` guarda `window_position`, `window_size` y `window_maximized`. La unidad es la del
sistema: píxeles en Windows y Linux, puntos en macOS, donde un píxel no significa lo mismo en cada
monitor. Se aplica con la ventana todavía oculta.

- **Una ventana maximizada recuerda el lugar al que vuelve.** Windows la mueve antes de decir que está
  maximizada, y macOS la anima. Por eso solo cuenta como lugar anterior uno que haya durado 200 ms.
- **Una posición se descarta** si no asoma lo suficiente de la barra de título para arrastrarla. Si
  asoma en parte, se respeta: así la dejó el usuario.

eframe ofrece esto con su feature `persistence`. No se usa: suma `ron` y `serde`, y escribe un segundo
archivo de estado que podría contradecir a la sesión.

## Límites

- **Wayland** no deja que un programa sepa ni elija su posición: vuelven el tamaño y el maximizado.
  Tampoco deja pasar al frente por cuenta propia; el escritorio, a lo más, resalta la ventana.
- Es una ventana por usuario del sistema, y las compilaciones de desarrollo comparten carpeta con la
  instalada. Para separarlas, basta otro `LOCALAPPDATA` o `XDG_STATE_HOME`.
- Si no se puede crear la carpeta de la sesión, no hay dónde coordinarse: Amate abre y avisa.
- Con un diálogo de Abrir o Guardar en pantalla, el archivo pedido espera a que se cierre.
- Una ruta que no es Unicode válido (posible en Linux) no se puede pasar a la ventana abierta.
- El doble clic desde Finder no llega como argumento. Falta el evento de macOS.
- No hay `--new-instance`.

## Mediciones

Windows 11, binario de release, en un escritorio oculto:

| | Sin sesión, sin vigilar | Con sesión |
| --- | --- | --- |
| Hasta ver la ventana (mediana de 8) | 175 ms | 173 ms |
| CPU en reposo, millones de ciclos por segundo | 13.3 | 17.2 |
| Memoria privada | 89 MB | 89 MB |

Un segundo lanzamiento entrega su archivo y termina en unos 300 ms.

## Pruebas

- `crates/io/tests/instance.rs`: ocho procesos reales a la vez, dueño que se va, proceso que muere
  esperando, nota a medias y nota que no se puede escribir.
- `crates/amate/src/tests.rs` y `crates/amate/src/window.rs`: la tabla de comportamiento.
- A mano, en Windows con un monitor: el rectángulo exacto tras cerrar y abrir; maximizada, minimizada y
  fuera de la pantalla; diez lanzamientos a la vez; lanzar durante el cierre.
- **Sin probar:** dos monitores, y la ventana real en macOS y Linux.

## Fuentes

Manual de Notepad++, consultado el 2026-12-22:
[Preferences > Multi-Instance](https://github.com/notepad-plus-plus/npp-usermanual/blob/274034fe0e057a495b5d44925970e1d6cf30df1b/content/docs/preferences.md).
Notepad++ es una marca de su titular. Amate no está afiliado a Notepad++ ni a sus autores.
