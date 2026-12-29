# UI protocol

Espanso doesn't draw its search bar, forms, text views, troubleshooting, welcome
and wizard windows in its own processes. It starts a separate **UI process** for
each window, and talks to it through arguments, stdin and stdout. This page
describes that protocol, so that other UIs can implement it.

| Build                      | Command that espanso runs                           |
| -------------------------- | --------------------------------------------------- |
| With the `modulo` feature  | `espanso modulo <subcommand> ...`                   |
| Without it                 | `espanso-ui <subcommand> ...`, from the same folder as the espanso executable (`espanso-ui.exe` on Windows) |

The arguments and the data are the same in both cases. The code is in
`espanso/src/gui/modulo/`.

The wizard is the exception: modulo doesn't use this protocol for it, and runs it
inside `espanso launcher`.

## Rules for every window

- There is one process per window. Espanso starts it when it needs the window.
- The input is UTF-8 on stdin. Read it until the end of the stream, except in
  `wizard`, which reads it line by line.
- For `search` and `form`, write **one JSON object** to stdout, in UTF-8 and
  **without a byte order mark**. Don't write anything else there, such as logs.
- For `search` and `form`, espanso waits for the process **to exit**, not for the
  window to close, and there is no timeout. If the UI hands the request to another process that is
  already running, the process started by espanso must stay alive until it has
  written the answer.
- Exit as soon as the window closes. Espanso inserts the text right after that, so
  the previous application must have the focus again.
- If something fails, write the reason to stderr, write nothing to stdout, and
  exit with a non-zero code. Espanso logs everything it receives on stderr as an
  error, and treats an empty stdout as a failure. A user that cancels is not a
  failure: each window has its own answer for that.

## Versioning

The JSON requests have a `protocol_version` field, an integer. The current version
is **1**. Requests without the field come from older versions of espanso, and have
the same format as version 1 without the optional fields.

- Adding an optional field does **not** change the version. UIs must ignore the
  fields they don't know, and must work when an optional field is missing.
- Any other change (removing a field, or changing its name, type or meaning)
  increases the version.
- A UI that receives a version higher than the one it supports should fail, as
  described above.

The answers have no version. In particular, every key in the answer of a form is
the name of a field.

## `search`

```console
espanso-ui search -j -i -
```

Shows a list of items, and lets the user filter it and choose one. It's used for
the search bar, to choose between several matches with the same trigger, and for
the `choice` extension.

```json
{
  "protocol_version": 1,
  "title": "espanso",
  "hint": "Search matches by content or trigger (or type > to see commands)",
  "items": [
    {
      "id": "12",
      "label": "Work signature",
      "trigger": ":sig",
      "search_terms": ["signature", ":sig"],
      "is_builtin": false,
      "kind": "text",
      "is_regex": false,
      "preview": "Best regards,\n{{my_name}}",
      "source": "C:\\Users\\user\\AppData\\Roaming\\espanso\\match\\base.yml"
    }
  ]
}
```

| Field              | Type             | Description                                          |
| ------------------ | ---------------- | ---------------------------------------------------- |
| `protocol_version` | integer          | See [Versioning](#versioning)                        |
| `title`            | string           | Title of the window                                  |
| `hint`             | string or `null` | Help text to show in the window                      |
| `items`            | array            | The items to choose from, in no particular order     |

Each item has:

| Field          | Type             | Description                                              |
| -------------- | ---------------- | -------------------------------------------------------- |
| `id`           | string           | Identifies the item in the answer. It's only valid for this request |
| `label`        | string           | Text of the item, with 100 characters at most for matches. It can have line breaks |
| `trigger`      | string or `null` | The first trigger of the match, or its regular expression |
| `search_terms` | array of strings | More text that should find this item. It can be empty    |
| `is_builtin`   | boolean          | `true` for espanso's own commands. Show them only when the query starts with `>`, and hide the other items in that case |

Matches of the user also have these **optional** fields. Built-in commands and the
`choice` extension don't send them. Modulo ignores them.

| Field      | Type    | Description                                                    |
| ---------- | ------- | -------------------------------------------------------------- |
| `kind`     | string  | What the match inserts: `text`, `markdown`, `html`, `image` or `form`. A match that asks for a form is always `form` |
| `is_regex` | boolean | `true` if `trigger` is a regular expression                    |
| `preview`  | string  | The replacement text, with 1000 characters at most. Variables are **not** evaluated, and the fields of a `form` look like `{{form1.name}}`. Images don't have it |
| `source`   | string  | Path of the file that defines the match                        |

The answer has the `id` of the chosen item, or `null` if the user cancels:

```json
{ "selected": "12" }
```

The UI only chooses. Espanso expands the match afterwards, and if that match has a
form, it starts a new process with `form`.

## `form`

```console
espanso-ui form -j -i -
```

```json
{
  "protocol_version": 1,
  "title": "espanso",
  "layout": "Hi [[name]],\nthis is about [[topic]]",
  "fields": {
    "topic": {
      "type": "choice",
      "default": "Billing",
      "values": ["Billing", "Support"]
    }
  },
  "max_form_width": 700,
  "max_form_height": 500
}
```

| Field              | Type    | Description                                                |
| ------------------ | ------- | ---------------------------------------------------------- |
| `protocol_version` | integer | See [Versioning](#versioning)                              |
| `title`            | string  | Title of the window                                        |
| `layout`           | string  | The text of the form. `[[name]]` is the place of a field. The old syntax, `{{name}}`, is also valid |
| `fields`           | object  | Options of the fields, by name. A field that is in `layout` but not here is a `text` field with no default |
| `max_form_width`   | integer | Maximum width of the window, in pixels                     |
| `max_form_height`  | integer | Maximum height of the window, in pixels                    |

Modulo shows each line of the layout as a row, and skips the empty ones.

The options depend on the `type` of the field. `default` is a string or `null` in
all of them.

| `type`   | Control                             | Other options                              |
| -------- | ----------------------------------- | ------------------------------------------ |
| `text`   | Text box                            | `multiline` (boolean)                      |
| `choice` | Drop-down list, with one selection  | `values` (array of strings)                |
| `list`   | List that allows several selections | `values` (array of strings), `separator` (string) |

The answer has the value of **every** field in the layout, always as a string:

```json
{ "name": "Ada", "topic": "Billing" }
```

- The value of a `list` is the selected values joined with `separator`.
- A field with no value is an empty string.
- If the user cancels, the answer is an empty object, `{}`.

## `textview`

```console
espanso-ui textview --title "Espanso Logs" -i <path>
espanso-ui textview --title "Some title" -i -
```

Shows read-only text. With `-i -` the text comes from stdin, and otherwise from
the file in `<path>`. The text is plain, not JSON, so it has no
`protocol_version`.

There is no answer, and espanso doesn't wait for the process: don't write to stdout
or stderr, because nobody reads them.

## `troubleshoot`

```console
espanso-ui troubleshoot -j -i -
```

Shows the problems that espanso found in the configuration files. Espanso has
already loaded them, so the UI must not read them again.

```json
{
  "protocol_version": 1,
  "is_fatal_error": false,
  "error_sets": [
    {
      "file": "C:\\Users\\user\\AppData\\Roaming\\espanso\\match\\base.yml",
      "errors": [
        { "level": "error", "message": "unable to parse match\n\nCaused by: ..." }
      ]
    }
  ]
}
```

| Field              | Type    | Description                                                |
| ------------------ | ------- | ---------------------------------------------------------- |
| `protocol_version` | integer | See [Versioning](#versioning)                              |
| `is_fatal_error`   | boolean | `true` if espanso can't work until the problem is fixed    |
| `error_sets`       | array   | The problems, grouped by file                              |

In each group, `file` is the path of the file, or `null` if the problem isn't in a
specific one. It might not exist, when the problem is that it's missing. Each
error has a `level`, `error` or `warning`, and a `message` that can have several
lines.

This window is different from the others, because espanso keeps working while it's
open:

- Espanso **kills the process** when the configuration changes, and starts a new
  one if there are still problems. Don't leave anything to do at exit.
- If `is_fatal_error` is `true` when espanso starts, closing the window also stops
  espanso.
- If `is_fatal_error` is `false`, offer a "don't show again" option. Each time the
  user changes it, write one line to stdout, and flush it:

  ```json
  { "dont_show_again": true }
  ```

  Espanso saves it immediately. If the user doesn't change it, write nothing.

## `welcome`

```console
espanso-ui welcome -j -i -
```

Shows that espanso is working, and how to try it. Espanso opens it the first time
it starts, and when the user starts espanso while it's already running.

```json
{ "protocol_version": 1, "is_already_running": false }
```

| Field                | Type    | Description                                              |
| -------------------- | ------- | -------------------------------------------------------- |
| `protocol_version`   | integer | See [Versioning](#versioning)                            |
| `is_already_running` | boolean | `true` if the user tried to start espanso, but it was already running |

There is no answer. Espanso doesn't wait for the window to be closed, except when
`is_already_running` is `true`. Exit when the window is closed.

## `wizard`

```console
espanso-ui wizard -j -i -
```

Guides the user through the first run. `espanso launcher` opens it before starting
espanso, if any of its pages is needed, and waits for it to exit.

This window is a conversation. Every message is **one line** of JSON, and stdin
stays open. Flush stdout after each line. Espanso starts with the request:

```json
{ "protocol_version": 1, "version": "2.4.1", "pages": ["welcome", "auto_start", "add_to_path"], "detected_session": null }
```

| Field              | Type             | Description                                       |
| ------------------ | ---------------- | ------------------------------------------------- |
| `protocol_version` | integer          | See [Versioning](#versioning)                     |
| `version`          | string           | Version of espanso                                |
| `pages`            | array of strings | The pages to show, in order. Skip the ones you don't know |
| `detected_session` | string or `null` | `x11` or `wayland`, for the `wrong_edition` page  |

| Page            | Description                                                        |
| --------------- | ------------------------------------------------------------------ |
| `welcome`       | Introduces espanso                                                 |
| `move_bundle`   | macOS: asks the user to move Espanso.app to `/Applications`. The user can only quit |
| `wrong_edition` | Linux: this espanso isn't for the session in `detected_session`. The user can only quit |
| `auto_start`    | Asks if espanso should start with the system                       |
| `add_to_path`   | Asks if the `espanso` command should be added to the `PATH`        |
| `accessibility` | macOS: asks for the accessibility permission. Check it periodically, and continue when it's granted |

The UI never does the changes itself. It sends an action, and waits for the reply
before sending another one:

```json
{ "action": "set_auto_start", "enabled": true }
```

| Action                 | Description                                                 |
| ---------------------- | ----------------------------------------------------------- |
| `set_auto_start`       | Saves the choice in `enabled`, a boolean. If it's `true`, espanso will start with the system |
| `add_to_path`          | Adds `espanso` to the `PATH`. Don't send it if the user says no |
| `prompt_accessibility` | Opens the system dialog that asks for the permission        |
| `check_accessibility`  | `ok` is `true` if the permission is granted                 |
| `complete`             | The user finished the last page. It has **no reply**: exit after sending it |

The reply has `ok`, and an `error` message if `ok` is `false`. If an action fails,
let the user retry it or continue without it:

```json
{ "ok": false, "error": "service registration returned non-zero exit code" }
```

When the wizard exits:

- After `complete`, espanso starts, and doesn't show the `welcome` page again.
- Without `complete` and with exit code 0, the user closed the wizard, so espanso
  doesn't start.
- Without `complete` and with another exit code, the wizard failed. Espanso starts
  anyway, and opens the wizard again the next time.

Espanso doesn't log the stderr of the wizard.

## `tray`

```console
espanso-ui tray -j -i -
```

Shows the menu of the tray icon, after a click on it. The icon itself belongs to
espanso. Modulo doesn't have this window: builds with it show a native menu.

```json
{ "protocol_version": 1, "version": "2.4.1", "enabled": true }
```

| Field               | Type             | Description                                       |
| ------------------- | ---------------- | -------------------------------------------------- |
| `protocol_version`  | integer          | See [Versioning](#versioning)                     |
| `version`           | string           | Version of espanso                                |
| `enabled`           | boolean          | `false` if the user disabled espanso              |
| `secure_input_app`  | string or absent | **Optional**, macOS only. Name of the application currently holding `SecureInput`, if any. UIs on other platforms, and older UIs, can ignore it |

When the user chooses something, write one line to stdout, and flush it. There is no
reply, and there can be several actions:

```json
{ "action": "disable" }
```

| Action                 | Description                                                   |
| ---------------------- | ------------------------------------------------------------- |
| `enable`, `disable`    | Turns the expansions on or off                                |
| `open_search`          | Opens the search bar. Close the window first, so that the previous application has the focus again |
| `open_config_folder`   | Opens the folder of the configuration                         |
| `show_logs`            | Opens the log, in a `textview`                                |
| `restart`              | Restarts the worker, which loads the configuration again      |
| `exit`                 | Stops espanso                                                 |
| `explain_secure_input` | **Optional**, macOS only. Opens the Secure Input troubleshooting page. Only sent when `secure_input_app` is present |
| `fix_secure_input`     | **Optional**, macOS only. Runs `espanso workaround secure-input`. Only sent when `secure_input_app` is present |

- Exit with code 0 when the window loses the focus. If the user clicks the icon while
  the window is open, espanso kills the process.
- With another exit code, and if there were no actions, espanso shows the native menu
  instead. This also happens if the UI doesn't know `tray`.

## Status (`espanso status --json`)

```console
espanso status --json
espanso service status --json
```

(`-j` is also accepted.) Returns the current daemon, worker, toggle, and
configuration state as JSON on stdout, so external UIs can query espanso without
parsing human-readable output.

```json
{
  "protocol_version": 1,
  "daemon_running": true,
  "worker_running": true,
  "enabled": true,
  "version": "2.4.1",
  "is_fatal_error": false,
  "config_errors": []
}
```

| Field              | Type             | Description                                                |
| ------------------ | ---------------- | ---------------------------------------------------------- |
| `protocol_version` | integer          | See [Versioning](#versioning)                              |
| `daemon_running`   | boolean          | `true` if the daemon process holds its lock                |
| `worker_running`   | boolean          | `true` if the worker process holds its lock                |
| `enabled`          | boolean or `null`| User toggle state from the worker, or `null` when no worker is reachable |
| `secure_input`     | boolean (optional)| macOS only, present when the worker answered the status query: `true` if macOS Secure Input is active |
| `version`          | string           | Version of espanso                                         |
| `is_fatal_error`   | boolean          | `true` if the configuration on disk failed to load         |
| `config_errors`    | array            | Same per-file error shape as `error_sets` in [`troubleshoot`](#troubleshoot) |

- Exits with `0` when both `daemon_running` and `worker_running` are `true`,
  even if `config_errors` is non-empty.
- Exits with `4` (`SERVICE_NOT_RUNNING`) when either the daemon or the worker is
  not running, while still writing the JSON object to stdout.
- `is_fatal_error` and `config_errors` are evaluated by reading the
  configuration on disk, so they cover startup/reload fatal errors and work even
  when espanso is stopped. Note that on-disk config may differ from what a
  running worker loaded (for example, when `auto_restart: false`).

## Match files (`espanso match list -f <file> --json`)

```console
espanso match list -f base.yml --json
espanso match list -f /path/to/espanso/match/base.yml --json
```

(`-j` is also accepted.) Reads a match file under `match/` (or a read-only
package match file) and outputs its revision token and indexed entries as JSON.
Without `-f`, `espanso match list --json` keeps returning the flat active array.

```json
{
  "protocol_version": 1,
  "file": "/Users/user/Library/Application Support/espanso/match/base.yml",
  "rev": "sha256:9f2c...",
  "readonly": false,
  "matches": [
    {
      "index": 0,
      "trigger": ":espanso",
      "replace": "Hi there!",
      "raw_yaml": "trigger: \":espanso\"\nreplace: \"Hi there!\""
    }
  ]
}
```

| Field              | Type    | Description                                                |
| ------------------ | ------- | ---------------------------------------------------------- |
| `protocol_version` | integer | See [Versioning](#versioning)                              |
| `file`             | string  | Absolute apparent path of the resolved match file (symlinks preserved) |
| `rev`              | string  | Algorithm-prefixed hash (`sha256:<hex>`) of the raw file bytes |
| `readonly`         | boolean | `true` for package match files (read-only)                 |
| `matches`          | array   | Entries in `matches:` with 0-based `index`, `raw_yaml`, and parsed YAML match fields (`label`, `trigger`, `triggers`, `regex`, `replace`, `markdown`, `html`, `form`, `form_fields`, `image_path`, `vars`, `word`, `left_word`, `right_word`, `propagate_case`, `uppercase_style`, `force_clipboard`, `force_mode`, `paragraph`, `search_terms`), omitting unset fields and empty variable `params`/`depends_on` |

`-f` cannot be combined with `--class`, `--title`, or `--exec`.

### Removing a match by index (`espanso match remove`)

```console
espanso match remove -f base.yml --index 0 --rev sha256:9f2c...
espanso match remove -f /path/to/espanso/match/base.yml --index 0 --rev sha256:9f2c...
```

Removes the entire entry at the 0-based `--index` returned by
`espanso match list -f <file> --json`, preserving surrounding comments and
formatting.

- `--rev` is **required** with `--index` (and optional with `--trigger`), and
  must match the opaque `rev` token from `espanso match list -f <file> --json`.
- `--index` cannot be combined with `--trigger` or `--all`.
- Read-only package files (`readonly: true`, under `packages/`) are rejected.

Exit codes for `espanso match remove`:

| Exit code | Constant             | Meaning                                                        |
| --------- | -------------------- | -------------------------------------------------------------- |
| `0`       | `MATCH_SUCCESS`      | Match removed                                                  |
| `2`       | `MATCH_REV_CONFLICT` | File changed on disk (`--rev` mismatch); file is untouched — reload with `espanso match list -f <file> --json` and locate the entry again (indices may have shifted) |
| `1`       | `MATCH_FAILURE`      | Invalid arguments, malformed `--rev`, out-of-range `--index`, read-only package file, anchored match entry, parse error, or I/O error |

## Changing the protocol

1. Change the structs in `espanso/src/gui/modulo/` (or `espanso/src/cli/service/status.rs`
   for `status --json`, `espanso/src/cli/match_cli/list.rs` for `match list -f --json`,
   or `espanso/src/cli/match_cli/edit.rs` / `espanso/src/exit_code.rs` for match edits),
   and their tests.
2. Update this page in the same PR.
3. If the change isn't just a new optional field, increase `PROTOCOL_VERSION` in
   `espanso/src/gui/modulo/mod.rs` (or `STATUS_PROTOCOL_VERSION` in
   `espanso/src/cli/service/status.rs`, or `MATCH_LIST_FILE_PROTOCOL_VERSION` in
   `espanso/src/cli/match_cli/list.rs`), and tell the maintainers of the UIs, like
   [espanso-win](https://github.com/espanso/espanso-win).
