# Architecture

A map of SkyDE for someone who has not seen the code. It says what runs where, what each module owns, how the
main flows work and which security rules hold everywhere. Wire formats are not repeated here: see
[PROTOCOL.md](PROTOCOL.md) (HTTP routes, WebSocket ops and events), [FORMATS.md](FORMATS.md) (deck, sidecar and theme
files) and [REMOTE.md](REMOTE.md) (first run on a remote host).

## The processes

```
  Tauri window (the app process, WebKit) or any browser on the printed URL
        |  page: frontend/ (ES modules)
        |  HTTP /api/*  +  WebSocket /ws          (loopback, main token)
        v
  host (native/, Rust, inside the app process; `skyde-host` is the same host, headless with --no-browser)
        |   \--> web listener (second loopback port, one origin per app)
        |    \--> share listener (HTTPS, LAN; phone remote /r, audience /v), only while a share runs
        |     \--> service halves (plugins/<id>/service, Rust crates linked into the app, JSON-RPC on an in-memory stream)
        |  Transport: local commands, or one SSH connection
        v
  kernel host (this Mac or an SSH host): tmux session -> ipykernel, shell window, metrics agent (remote/skyde_agent.py)
```

- **Browser page.** The whole UI: parsing and editing the deck text, rendering slides, presenting. It keeps no
  secrets besides the main token it was opened with, and never talks to the kernel directly.
- **Host.** One Rust process per run: inside the Tauri app process around its window, or headless as `skyde-host`. It
  serves the frontend files, owns the single kernel `Session` and speaks the Jupyter wire protocol to the kernel
  itself, reads and writes files, runs git, serves the agent endpoint (MCP) and the bus, and relays kernel output to
  every connected page as events. It starts no sidecar: the window, the host and the listeners share one process.
- **Service halves.** A plugin's server-side code is a Rust crate linked into the app (a `command` half may also be a
  subprocess, see PLUGINS.md), started on first use; the slides and graph plugins use linked halves. The host never names a plugin: it knows only the manifests and the JSON-RPC contract
  of [PLUGINS.md](PLUGINS.md).
- **Kernel host.** The machine that runs the code. The kernel lives in a tmux session there, so it survives host
  restarts and dropped connections: a reconnect finds the session by name. A tiny stdlib-only agent on the host
  reports CPU/RAM/GPU load and announces figures written to the outputs folder.
- **Share listener (optional).** Started only when the user shares: a separate HTTPS listener inside the host, on its own
  port and with its own tokens, so a phone or an audience on the LAN never reaches the main routes.

## Module map: native/crates (Rust)

The host is a Cargo workspace of seven crates. `core` owns what every part shares and names no other part and no
plugin; the others register their ops, routes and services on its `Registry` before the server starts, and `app`
wires them.

### `core`: the shared core

| Module        | Owns                                                                                                                                       |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `protocol/`   | The wire contract of [PROTOCOL.md](PROTOCOL.md) as Rust types: the ops a page sends (`ops.rs`) and the events it receives (`events.rs`)  |
| `server.rs`   | The HTTP and WebSocket server: loopback only, the per-run token, Host and Origin rules, CSP, static files                                  |
| `pages.rs`    | The connected pages and their bounded event queues                                                                                         |
| `router.rs`   | The `Registry` each part fills before start-up, and the op router that runs each page request as its own task                              |
| `host.rs`     | `Host`: the shared state every op and route sees, its start-up and shutdown; the options (`Config`)                                        |
| `state.rs`    | The session state every page sees: the snapshot sent in `hello`, patched by `state` events                                                 |
| `shared.rs`   | The facts more than one part reads, each owned by one part and reached through the host                                                    |
| `transport.rs`| The interface every connection to a machine implements: this Mac (`Local`) or an SSH host                                                  |
| `shell.rs`    | Quoting of values put into POSIX shell text                                                                                                |
| `error.rs`    | The one error type; its text is what a page reads in an `error` event                                                                      |

### `ssh`: connections

| Module                  | Owns                                                                                                          |
| ----------------------- | ------------------------------------------------------------------------------------------------------------- |
| `connector.rs`          | Opens the transport of a target: this Mac, or an SSH host                                                     |
| `ssh.rs`, `channel.rs`  | The SSH transport: one russh connection, every command on a channel of its own, tunnels                       |
| `auth.rs`, `prompts.rs` | Logins (agent keys, key files, keyboard-interactive, password) and the questions they ask the page            |
| `local.rs`, `pty.rs`    | The transport of this Mac: commands in a shell, and a program on a PTY                                        |
| `sshconfig.rs`          | The host aliases of the user's ssh config (`GET /api/hosts`)                                                  |
| `pythons.rs`            | `list_pythons`: the Pythons of a host, found by one script run on it                                          |
| `terminal.rs`           | The page's terminal: the tmux `shell` window attached over a PTY                                              |
| `lines.rs`              | A long-running command's output as a stream that ends the command when dropped                                |

### `kernel`: kernels and cell runs

| Module                | Owns                                                                                                                  |
| --------------------- | --------------------------------------------------------------------------------------------------------------------- |
| `session.rs`, `session/` | The one kernel `Session`: connection lifecycle, tmux kernel start and adoption, reconnect, per-language kernels    |
| `wire.rs`             | The Jupyter wire to one kernel: its five sockets, the requests the host sends and the raw replies                     |
| `runs.rs`             | The cells a kernel is running: which message belongs to which cell, when a run is finished                            |
| `launch.rs`           | Starting and finding kernels on the host: checks of the host, its folders, the kernel files                           |
| `agent.rs`            | The metrics agent (`remote/skyde_agent.py`): copied to the host at each connect, one JSON line per sample                |
| `media.rs`            | Figures and videos a kernel wrote to its outputs folder: pulled to this Mac's cache and served as `/media/...`        |
| `inspect.rs`          | What the Kernel view asks of the kernel: environment and live variables                                               |
| `runcheck.rs`         | `skyde-host run-check`: run every cell of a document headlessly and print a table                                        |

### `files`: files, workspaces and source control

| Module                                  | Owns                                                                                                          |
| --------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| `ops.rs`, `local.rs`, `remote.rs`       | The page's file ops on both roots: the open folder on this Mac, and the target host's folder (shell commands) |
| `watch.rs`                              | Watched files: the set a page asked to be told about, per root                                                |
| `routes.rs`                             | The file routes: media under the file root, uploads with progress, folder creation, one-time download links  |
| `workspace.rs`, `layout.rs`             | The workspace folder: manifest, lock, git versions; laying out a new one                                      |
| `routes_workspace.rs`, `make.rs`        | Workspace routes (create, open, another document, versions) and making a workspace from a plain document      |
| `bundle.rs`                             | The workspace bundle: export a `.skydebundle`, open one as a new workspace                                       |
| `mirror.rs`                             | The one-way mirror of a workspace on a remote kernel's host                                                   |
| `moved.rs`                              | The registry of decks that moved into a workspace                                                             |
| `git.rs`, `gitrun.rs`                   | Source control behind the Source control view (status, diff, discard, commit; no push, pull or branch change) |
| `pytools.rs`                            | The code editor's Python checks: lint and format with the tools on the file's host                            |
| `kernel_setup.rs`, `fact.rs`            | The setup code a kernel runs at every connect, and the `Workspace` fact the kernel part reads                 |
| `types.rs`                              | The size caps and the file-type allow-lists the routes share                                                  |

### `platform`: plugins, bus and the agent endpoint

| Module                   | Owns                                                                                                              |
| ------------------------ | ----------------------------------------------------------------------------------------------------------------- |
| `plugins.rs`, `manifest.rs` | The plugin registry: reads `plugins/<id>/manifest.json`, checks its shape, says which kind a document opens as |
| `routes.rs`              | `GET /api/plugins`, the trust grant, a plugin's page files and its generic service route                          |
| `service.rs`, `services.rs` | Service halves: one per plugin (a linked crate on an in-memory stream, or a child process on stdin / stdout), JSON-RPC, started on need, restarted, stopped with the host; the `service_call` op |
| `hostreq.rs`             | The requests a service sends to the host (`host/...`)                                                             |
| `page_requests.rs`       | Ask the editor page for something and wait for its answer (`POST /api/page-request/<id>`)                         |
| `bus.rs`, `buspage.rs`   | The bus: typed topics with a writer namespace, `{seq, t}`, reader modes, the binary page frame, each page's reader |
| `mcp.rs`                 | The agent endpoint (`POST /mcp`, JSON-RPC 2.0) and the tools an agent can call                                    |
| `trust.rs`, `tree.rs`    | The trust list (what the user confirmed may run code) and the one hash of a source tree it is keyed by            |

### `web`: web items, sharing, appearance

| Module                                | Owns                                                                                            |
| ------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `webop.rs`, `proxy.rs`, `forward.rs`  | `web_open`, and the second loopback listener serving host apps (`{web}` items) from their own origin through the connection's tunnel |
| `sharing.rs`                          | The `Sharing` fact: one share at a time, role tokens, the payloads the feeding plugin hands over   |
| `share_server.rs`, `tls_listener.rs`  | The share listener: HTTPS, the phone remote and the audience viewer, rate limits                |
| `cert.rs`, `tokens.rs`, `pages.rs`    | Its self-signed certificate, tokens with constant-time comparison, its fixed pages and stylesheet |
| `appearance.rs`                       | The Mac's glass, transparency and accent settings and the `appearance` event                    |

### `app`: the `skyde-host` binary

| Module                                                  | Owns                                                                                        |
| ------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| `main.rs`                                               | The command line (`skyde-host --help`), wiring the parts, the `run-check` sub-command          |
| `window.rs`, `menu.rs`, `titlebar.rs`                   | The Tauri window on the host's loopback URL, the menu bar, the title bar in the page's top row |
| `print.rs`, `paper.rs`, `saving.rs`                     | The native PDF export, the paper size the document's print style states, the save panel     |

`remote/skyde_agent.py` is embedded in the host and copied to the kernel host on connect (metrics and media
announcements). `tools/deck.mjs` edits a deck from a script with the same parser and edit functions as the page;
`tools/vendor/build.mjs` rebuilds `frontend/vendor/` and `plugins/slides/page/vendor/`.

## Module map: frontend/ (the host page, no build step)

Core and data

| Module         | Owns                                                                                                                                                                                                                                                                                             |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `main.js`      | Host boot and wiring: the host modules' hooks, the connection sheet, the socket                                                                                                                                                                                                                  |
| `state.js`     | The host's shared mutable state object `S`, the `$` lookup, `store` and constants                                                                                                                                                                                                                |
| `net.js`       | Token, authenticated `fetch`, the WebSocket with reconnect                                                                                                                                                                                                                                       |
| `dom.js`       | The `el` and `h` DOM builders                                                                                                                                                                                                                                                                    |
| `docstore.js`  | One shared document per file: codec, undo, queued saves with the read hash, conflict, autosave, watch; a document is released when its last user closes it                                                                                                                                       |
| `when.js`      | The condition language of manifests (`when`, `enable`, toggle `value`): a recursive-descent parser, never eval                                                                                                                                                                                   |
| `views.js`     | The one view-tab strip (`#ed-tabs`: the window's home view first, code files, plugin documents), the active view's keys and its quiet save, and the context keys (`view`, `selection.kind`, `doc.dirty`, ...) conditions read                                                                    |
| `docstore.js`  | The document store: one model per file path with undo, save with the read hash, change watching; merges the watched paths of every owner into one `watch_files` set                                                                                                                              |
| `plugins.js`   | The plugin host: loads manifests and page halves, draws manifest ribbon tabs (control kit) and pane slots, opens plugin documents as view tabs (a kind with `claim: "explicit"` only when its plugin opens it) and a plugin's `home` view, the host API object, the error boundary, `@scope` CSS |
| `busclient.js` | The page end of the bus: `bus_*` ops, the binary frame decoder, once-per-frame delivery                                                                                                                                                                                                          |
| `colour.js`    | Colour arithmetic: contrast, `#rrggbb` parsing and writing (also served to the share pages)                                                                                                                                                                                                      |

Rendering

| Module                     | Owns                                                                                                                                                                                                                                                                                                                                                                                                              |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `backstage.js`             | The File backstage: its page list, the way back to the File tab; each page is filled by the module that owns it                                                                                                                                                                                                                                                                                                   |
| `ribbon.js`                | The ribbon: Save, Undo and Redo in the quick-access strip (they act on the active view's document), the host's Code and View tabs and the tabs and groups a plugin's manifest declares (drawn by `plugins.js`, the slide tabs among them), each with a `data-when` shown while it holds, checked on every context change (a tab that follows the selection is shown while it is there), collapse to the tab names |
| `appearance.js`, `look.js` | The macro theme (Glass, Expressive), mode and accent written on `<html>`, the gear panel; the colour roles of both themes (the palette is `vendor/material-colors.js`)                                                                                                                                                                                                                                            |
| `trust.js`                 | The "this theme runs code" confirmation                                                                                                                                                                                                                                                                                                                                                                           |
| `icons.js`                 | Icon blocks and the icon picker                                                                                                                                                                                                                                                                                                                                                                                   |
| `gauges.js`                | SVG arc gauges for metrics                                                                                                                                                                                                                                                                                                                                                                                        |

Running code

| Module        | Owns                                                                                                                                                                                                              |
| ------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cell.js`     | One code cell: editor, output log, buttons                                                                                                                                                                        |
| `runtime.js`  | Host events (`onEvent`, then the plugin host's `host.events` listeners), connection state (`onState` listeners), running code on the kernel (`runCode`), plot theming from the host token set, toasts, the connection sheet |
| `stream.js`   | Capped stream text with carriage-return overwrite                                                                                                                                                                 |
| `control.js`  | `{control}` inputs; a change goes to the mounting code's `onControl` (the Deck's sets the kernel variable and runs the dependent cells)                                                                           |
| `plots.js`    | matplotlib theming snippet sent with `setup`                                                                                                                                                                      |
| `media.js`    | Remote figures and videos pulled by the host                                                                                                                                                                    |
| `web.js`      | `{web}` iframes on the web origin; the active view's document is saved before a frame opens                                                                                                                       |
| `terminal.js` | The live xterm and its dock, drawn with the host token set (`--font-code` its font)                                                                                                                               |
| `files.js`    | The Explorer view: file tree and text preview of the host's working folder                                                                                                                                        |

Editing

| Module       | Owns                                                                                                                                                                                                         |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `popover.js` | Floating panels placed near a point                                                                                                                                                                          |
| `sidebar.js` | The left icon bar, the side panel with the open view, its width grip; plugins add their panels (`addPanel`, a manifest `default` shows when none is remembered); announces the view that appears (`skyde-view`) |
| `kernelview.js` | The Kernel view of the left panel: the kernel's state with Interrupt, Restart, Restart and run all, Run all and Clear all outputs (the deck's own commands), its environment and working folder, live variables (`kernel_inspect`) and the bus topics (`bus_overview`, asked each second while the view shows) |
| `scmview.js` | The Source control view of the left panel: each repository's branch and changed files, a read-only side-by-side diff per file, Discard (asks first) and a commit of all changes with a message (`git_status`, `git_diff`) |
| `codelint.js`, `coderun.js` | The code editor's lint markers (a gutter dot and a line tint per finding) and its output strip under the editor; `codeedit.js` runs a Python file or its selection through the deck's kernel (Shift+Enter, Cmd/Ctrl+Shift+Enter) and formats on save when Settings asks |
| `keys.js`    | Command mode key handling                                                                                                                                                                                    |

Stylesheets: `chrome.css` (the token layer and the chrome; the page-level print root of `host.print`) and
`renderers.css` (the item renderers' own markup: cell, gauges, control, terminal, media, web, outputs).

## Module map: plugins/slides/page/ (the slides page half)

The host imports `index.js` and calls its `start(host)`; every other module reaches the host only through `host.js`,
which keeps that host API object. Its stylesheets (`deck.css`, `deck-modes.css`, KaTeX's) come with the manifest's
`styles`; `vendor/` holds KaTeX, Mermaid and markdown-it (built by `tools/vendor/build.mjs`).

Core and data

| Module         | Owns                                                                                                                                                                                                                                                                        |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `index.js`     | The slides page entry: provides the slides page half to the plugin host and, when started, wires the deck modules and the deck's hooks into search and the code editor; boots the presenter window                                                                          |
| `deckstate.js` | The deck's shared mutable state object `D`, its collections (cells, blocks, slides) and stage constants                                                                                                                                                                     |
| `deckrun.js`   | The deck's side of the kernel: running deck cells, its reaction to each connection state (`onState`) and the host events it owns (`host.events`: share, the phone remote, the cockpit's metrics, its cells' outputs), its plot ratio and env file (`setDocumentKernel`) |
| `deck.js`      | Pure deck parser and source-preserving serialiser (shared with node tools)                                                                                                                                                                                                  |
| `edit.js`      | Pure editing functions `(text, ...args) -> text`                                                                                                                                                                                                                            |
| `deckdoc.js`   | The deck as a document of `docstore.js`: its transport to the slides service, the slides and cells built from its text, the theme, the changed-on-disk bar                                                                                                                  |
| `draft.js`     | Unsaved-draft recovery from localStorage                                                                                                                                                                                                                                    |
| `include.js`   | `{include}` of other decks, read-only                                                                                                                                                                                                                                       |
| `decks.js`     | Versions tab, Save version, workspace create/open, bundle open, Make a workspace and the moved notice, kernel-folder choice                                                                                                                                                 |
| `agent.js`     | Answers `agent_request`: the deck tools of the MCP endpoint, run on the page's parser and edit path; `open_view`; a request with `plugin` is a plugin's page tool                                                                                                           |
| `deckview.js`  | The Deck as the slides plugin's home view: the stage in the host's box, the Deck's keys, its document's save, undo and redo, and the Present and file-name quick-access slots its manifest declares                                                                         |
| `export.js`    | PDF and single-file HTML export                                                                                                                                                                                                                                             |
| `a11y.js`      | Deck checks (accessibility, keys and attributes), pure                                                                                                                                                                                                                      |

Rendering

| Module                              | Owns                                                                                 |
| ----------------------------------- | ------------------------------------------------------------------------------------ |
| `slides.js`                         | Slide DOM: markdown, theme layouts, placed blocks, slots for live nodes, morph names |
| `theme.js`                          | Applying a theme's tokens to the stage                                               |
| `rich.js`                           | Maths (KaTeX) and Mermaid in rendered markdown                                       |
| `qr.js`, `qrstyle.js`, `qrpanel.js` | QR encoder and drawing helpers; style resolver and renderer; the style panel         |
| `morph.js`                          | Token-by-token code morph between two cells                                          |
| `tablegrid.js`                      | Grid editor for a Markdown table                                                     |
| `diagramstyle.js`                   | Mermaid options panel for a diagram                                                  |

Editing

| Module        | Owns                                                                                                                                              |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `editor.js`   | Edit mode: select, drag, resize, snap, inline text, the slide panel                                                                               |
| `arrange.js`  | Align, distribute, order, group, appear, cell-style entries                                                                                       |
| `insert.js`   | Insert web items, images, uploads, the ask dialog                                                                                                 |
| `find.js`     | Find and replace                                                                                                                                  |
| `format.js`   | The format pane (docked right) and its colour panel                                                                                               |
| `menus.js`    | Context menus and slide menu entries                                                                                                              |
| `panes.js`    | Side panes: comments, accessibility, outline, layouts, notes                                                                                      |
| `editzoom.js` | Edit-mode zoom and pan of the slide (keys, wheel, View > Zoom, scrollbars); state in `S.view`, applied by `nav.js` fit                            |
| `canvas.js`   | Rulers in points, rays, guides (the deck's `guides:`), the grid and the snap switch; hands the extra snap targets to the snapper in `editcore.js` |

Showing

| Module         | Owns                                                                                                                                                                      |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `nav.js`       | Slide navigation: steps, show, morphs, fit, autorun                                                                                                                       |
| `present.js`   | Presenting mode: fullscreen, bar, menu, laser                                                                                                                             |
| `presenter.js` | The presenter window's cockpit: the slides plugin window `slides.presenter` (`?window=slides.presenter`), talking to the editor over the host channels `deck` and `laser` |
| `zoom.js`      | Region zoom                                                                                                                                                               |
| `ink.js`       | Pen, highlighter, eraser                                                                                                                                                  |
| `rec.js`       | Screen and microphone recording                                                                                                                                           |
| `prepare.js`   | Pre-show checklist                                                                                                                                                        |
| `share.js`     | Phone remote and audience link: slide feed, QR links                                                                                                                      |

## Module map: plugins/slides/service/ (the slides service half)

A Rust crate (`skyde-slides-service`) linked into the app; its binary `slides-service` runs the same half alone, which
is how its tests drive it (`plugins/slides/tests/halfproc.py`). Its side of the contract is `native/crates/service`.

| Module (src/)      | Role |
|--------------------|------|
| `lib.rs`           | The half: `initialize`, the table of `slides/...` methods and `tools/call`, the context every method gets |
| `deckfile.rs`      | The deck file on disk: its frontmatter and its code fences |
| `deckio.rs`        | The open deck as the half reads and writes it: text, outputs, comments, assets, includes |
| `decks.rs`         | The decks of the workspace folder |
| `documents.rs`     | What the host asks of a deck: its cells, the files it references, its sidecars, its front matter |
| `references.rs`    | What a deck brings into a workspace: the files it references and its old snapshots |
| `paths.rs`         | Path guard of the half: what lies inside a folder, symbolic links resolved |
| `exports.rs`       | Exports of the page's frozen deck: a notebook, two zips and a .pptx |
| `pptx_export.rs`   | A .pptx written as Office Open XML from the page's post (`pptx_export/`: package, slides, shapes, code highlighting) |
| `renders.rs`       | Slide renders: the half asks the page for pictures and keeps them in `.skyde/renders/` |
| `sharefeed.rs`     | The slide markup viewers get (`markup.rs`, the HTML cleaner), and the half's share calls |
| `theming.rs`       | Deck themes: building one, the trust a code-running one needs, and its cached files |
| `themes/`          | Template importers to the one theme JSON of `docs/FORMATS.md`: `pptx` (a .pptx or .potx file), `web` (a URL or a Sphinx folder, sampled by the open page in a hidden frame on the web proxy's origin) |
| `pytext.rs`        | Python-compatible text forms the page and the files already use (repr, JSON layout) |

## Where to start reading

- Open a deck and render slide 1: `native/crates/app/src/main.rs` -> `core/src/server.rs` (the page and its routes) ->
  `plugins/slides/page/index.js` -> `deckdoc.js` (load through `host.documents`, the slides half's `documents.rs`) ->
  `deck.js` (parse) -> `slides.js` (build and mount the slide) -> `nav.js` (show).
- Run a cell: `frontend/cell.js` -> the slides page's `deckrun.js` (`run`) -> `net.js` (`send`) -> `core/src/router.rs` (`run_op`) ->
  `kernel/src/session.rs` (`execute`), `wire.rs` and `runs.rs` (the Jupyter wire and the run pump) -> `Host::emit` ->
  `net.js` -> `runtime.js` (`onEvent`) -> `cell.js` (`output`, `done`).
- The slides page modules import each other in a few cycles (`deckrun`, `deckdoc`, `nav`, `present`, `editor`);
  `main.js` (the host) and the slides page's `index.js` are imported by nobody and wire their modules at boot. The host
  imports nothing under `plugins/` and a plugin's page imports only its own folder (pinned in
  `tests/host/test_plugin_boundaries.py`). The plugin host (`plugins.js`) is on no cycle: the kernel and
  toast calls of the host API reach it as hooks from `main.js` (pinned in `tests/host/test_plugin_boundaries.py`).

## Main data flows

**Open a deck and render it.** `skyde-host deck.md` (or `make run DECK=deck.md`) opens the app window on `http://127.0.0.1:<port>/?token=...`
(`--no-browser` only prints the URL); the page reads the token from the URL and sends it with every call (`net.js`). `GET /api/open` names the open documents (`POST /api/open {path}` opens another; the host keeps only the file root and the open list, never a deck); the slides service's `deck` method (`deckio.deck`)
returns the text, the saved outputs from the sidecar and a version, and the page asks the slides service (`theme`) for the theme. The page
parses the text with `deck.js`, builds slides with `slides.js` and shows the last saved outputs until a cell runs.

**Run a cell.** In the page: the Run button or Shift+Enter in `cell.js` calls its `onRun`, which `deckdoc.js` wired to
`runtime.run(cell, advance)`. `run` reads the cell's timeout (kept in the cell element's `data-timeout`, written by
`slides.js` from the item's options) and calls `net.send({op: "execute", cell, code, timeout, lang})` on the
WebSocket. In the host: `router::run_op` calls `Session::execute` (`kernel/src/session.rs`), which sends the code over the Jupyter
wire (`wire.rs`; ports forwarded over the transport). The run pump (`runs.rs`) turns kernel messages into `output`
events and emits `done` once both the reply and the idle status have arrived. Events go through `Host::emit`
to every connected page's bounded queue (`pages.rs`), over the socket to `net.js`, into `runtime.onEvent`, which calls
`cell.output(ev)` and `cell.done(ev)` of the cell with that id. Figures the kernel writes to the outputs folder are
announced by the host agent, pulled to a local cache and served as `/media/...`. Metrics lines from the agent become
`metrics` events for the gauges.

**Save and co-working.** Every deck write carries the version the page last saw (the SHA-256 of its bytes). The service's
`save` method accepts it only if it equals the file's current version, otherwise 409; the page then
offers to reload or merge. The write goes through `host/write_file` (atomic, the outputs sidecar first). The deck is a document of the
page's document store (`docstore.js`), which watches the file through `watch_files`, so outside edits appear live.
Comments follow the same version rule or live in their own file.

**Theme build and trust.** A deck's `template:` frontmatter names a .pptx (parsed, nothing executed), a Sphinx folder
or a URL (both sampled by the open page in a hidden frame, a Sphinx folder first built with sphinx on the user's Python). Because those run code on this
Mac, the slides service first asks the host (`host/trust_check`): until the user confirms in the page (`slides/trust`, which the service turns into `host/trust_grant`) the reply of `slides/theme` carries
`theme_untrusted` instead of a theme. The host keeps the confirmation, keyed by deck path, template, python and the
SHA-256 of the template folder (`platform/src/tree.rs`, the one walk with its skip list), so changed code must be trusted
again. Built themes are cached in the plugin's state folder and their fonts and images served by `slides/theme_asset`
(`/plugins/slides/api/theme_asset/<hash>/<file>`).

**Web proxy origin.** A `{web}` item shows an app running on the host. The page asks `web_open`; the host records the
host port (only ports named by a `{web}` item of the open deck are accepted) and answers with an event holding the web
listener's origin and a token for that one item. The page puts that in an iframe. `web/src/proxy.rs` authenticates the item
token, reaches the app through `Transport::tunnel` (a direct channel on the SSH connection, no local listener) and
streams the response with a size cap and a sandboxing CSP.

**Share feed.** The share listener is the host's (`web/src/sharing.rs`, `share_server.rs` and its fixed pages in `pages.rs`);
what the room may see is the slides half's (`plugins/slides/service/src/sharefeed.rs`). The page calls
`slides/share_start`, `slides/share_state`, `slides/share_revoke` and `slides/share_stop` through the generic route;
the service checks the mode and reduces each `share_state` snapshot (`payload()` and the HTML sanitiser) to an
allow-list, then asks the host (`host/share_start`, `host/share_feed`, `host/share_revoke`, `host/share_stop`).
`Sharing` starts the HTTPS listener inside the host with a self-signed certificate (`cert.rs`) and a random token per role;
the payloads are handed to it in memory. The listener serves them to the audience (`/v`) and the phone remote
(`/r`); the remote can send back only `next`, `prev` and `goto N`, which arrive as `remote_nav` events.

**Slide renders.** The page owns the one slide-to-PNG renderer. The slides service (`service/renders.py`) asks it for
one slide at a time through the host's generic page request (`host/page_request {kind: "render", params: {slide}}`,
answered `{number, total, png}`), writes `.skyde/renders/` for the menu item (`slides/render`) and answers MCP image
content for the tool `slides_render` (the manifest's `service` tool, through the `{image}` rule).

## Security invariants

- **Loopback only.** The host and the web listener bind 127.0.0.1 (`core/src/server.rs`, `web/src/proxy.rs`); only the share listener, while a share runs, answers on the LAN. Every `/api`, `/ws`, `/files`, `/theme` and
  `/media` request needs the main token (constant-time compare) and a loopback Host; a browser-sent Origin must be
  the host's own. State-changing POSTs additionally require an Origin header.
- **The main token never leaves the page's own origin.** Proxied apps get only a per-item token, in a different origin
  and a sandboxed CSP; download links use their own one-time nonce; share links carry role tokens in the URL
  fragment. The page's CSP allows frames only from the web listener's origin; no Referer is sent.
- **Trust prompt.** Anything that would run code on this Mac to build a theme waits for the user's confirmation in
  the page; a deck cannot choose the interpreter (only one the app itself listed).
- **Separate web origin.** Host apps run on another port, so they cannot read the page, the API or each other.
- **The audience sees visible code only.** The share feed carries an allow-list of tags, attributes and CSS; kernel
  output, errors, terminal, gauges, hidden cells, folders and host names are dropped before leaving the host. The
  audience never receives speaker notes. Share links expire with the process and can be revoked per role.
- **Paths stay inside folders.** Deck, asset, include, media and theme-asset paths are resolved with
  `realpath` and checked against their base folder; names are matched against strict patterns.
- **No code from files.** `conf.py` is parsed, never executed; .pptx XML is read with entities and network off.
- **Credentials.** SSH passwords are asked in the page, passed straight to the login and never stored; a key file
  is read only to sign in (`ssh/src/auth.rs`) and never sent anywhere.

## Where state lives

| State                                          | Location                                                                                           |
| ---------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| The deck                                       | `<deck>.md` (the user's file; written atomically)                                                  |
| Last outputs of cells                          | `<deck>.md.outputs.json` sidecar (a workspace: `.skyde/outputs.json`)                                 |
| Comments                                       | `<deck>.md.comments.json` (a workspace: `.skyde/comments.json`)                                       |
| Decks moved into workspaces                    | `~/.cache/skyde/moved.json`                                                                |
| A workspace and its versions                   | a folder on this Mac chosen by the user: git commits, `.skyde/workspace.json` (see `docs/FORMATS.md`) |
| Unsaved draft                                  | browser localStorage, per deck path                                                                |
| Theme cache                                    | the slides plugin's state folder, `~/.cache/skyde/plugins/slides/themes/`                       |
| Trust list                                     | `~/.cache/skyde/trust.json` (0600)                                                         |
| Private-network site hosts the user allowed    | `~/.cache/skyde/private_sites.json` (0600)                                                 |
| Pulled figures                                 | `~/.cache/skyde/media/<session>/`                                                          |
| Transfer temp files                            | `~/.cache/skyde/transfer/` (deleted after each transfer)                                   |
| Share certificate                              | `~/.cache/skyde/share/`                                                                    |
| Kernel, its variables, host files              | on the kernel host, in the tmux session `skyde-<name>` and `.skyde/<name>/`                   |
| Live session state (connection, running cells) | memory of the host only; a restart re-adopts the kernel from tmux                                |
