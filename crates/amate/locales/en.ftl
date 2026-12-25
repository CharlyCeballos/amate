# English texts. Same keys as es.ftl; a test checks it.
# Simple Fluent only: key = text, with { $name } arguments (ADR 0004).

untitled = untitled { $number }

menu-file = File
menu-edit = Edit
menu-encoding = Encoding
menu-line-endings = Line endings
menu-reopen-as = Reopen as
menu-convert-to = Convert to
menu-reopen-unavailable = Save the file first: reopening reads it again from disk.

file-new = New
file-open = Open…
file-save = Save
file-save-as = Save as…
file-save-all = Save all
file-close = Close
file-quit = Quit
edit-undo = Undo
edit-redo = Redo
edit-cut = Cut
edit-copy = Copy
edit-paste = Paste
edit-select-all = Select all
line-ending-crlf = Windows (CRLF)
line-ending-lf = Unix and macOS (LF)
line-ending-cr = Classic Mac (CR)
line-ending-mixed = Mixed

tab-close = Close { $name }
tab-modified = { $name } (unsaved)
editor-label = Editor: { $name }
loading = Opening { $name }…

status-position = Line { $line }, column { $column }
status-selected = { $count } selected

button-save = Save
button-discard = Don't save
button-cancel = Cancel
button-ok = OK
button-reload = Reload from disk
button-keep = Keep my version
button-overwrite = Overwrite
button-save-utf8 = Save as UTF-8

unsaved-title = Save changes to “{ $name }”?
unsaved-detail = If you don't save them, they are lost.
changed-title = “{ $name }” changed on disk
changed-detail = Another program modified it. Reloading replaces your text; you can undo it.
encode-title = “{ $character }” does not exist in { $encoding }
encode-detail = It is on line { $line } of “{ $name }”. Nothing was written. UTF-8 can store any character.
open-failed-title = Could not open “{ $name }”
save-failed-title = Could not save “{ $name }”

backup-failed-title = Could not back up your unsaved text
backup-failed-detail = { $detail } Until it works again, Amate asks before closing.
unreadable-title = Some unsaved text could not be recovered
unreadable-detail = It may still be in { $paths }.

error-session-newer = A newer version of Amate wrote the session, so this one leaves it alone.
error-not-found = The file or its folder does not exist.
error-permission = You do not have permission, or another program is using the file.
error-read-only = The file is read-only. Use “Save as” to keep your changes in another file.
error-not-a-file = It is a folder or a device, not a file.
error-too-large = It is larger than 1 GB, more than Amate can open.
error-decode = Its content is not valid { $encoding }.
error-interrupted = Writing was cut short, but your complete text is in { $copy } ({ $detail }).
error-other = { $detail }
error-already-open = Amate is already open, but it could not be told. { $detail }
error-unknown-option = Amate does not know the option “{ $name }”.
