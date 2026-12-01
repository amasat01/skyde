# SkyDE

A local browser app for live code presentations. A Markdown deck becomes 16:9 slides with morph transitions
between them. Code cells on the slides run live in a Jupyter kernel on a local or remote machine. A `.pptx`
template can supply the look, gauges show CPU, RAM and GPU load of the machine running the code, and there is a
presenter view and a presenting mode.

## Prerequisites

- A Rust toolchain (`cargo`) to build the host in `native/`; for the macOS app bundle also `cargo install tauri-cli --version '^2'`.
- Python venv from `requirements.txt` (`make venv`): the plugins' service halves run in it, and so do the tests.
- On the host that runs the code (local or over ssh): `tmux`, and `ipykernel` in the Python you point the app at.
- Google Chrome and node, only to run the tests (`make dev` installs the pinned test, format and type tools).
- node and network, only for `make vendor` (rebuilds `frontend/vendor/` and `plugins/slides/page/vendor/`).

## Install

Needs macOS, Xcode command line tools (`xcode-select --install`, with Xcode itself for the app icon's `actool`),
Rust with `cargo install tauri-cli --version '^2'`, Python 3, node, and [Homebrew](https://brew.sh).

```
git clone https://github.com/amasat01/skyde.git && cd skyde
make venv dev
make brew-install
```

`make brew-install` builds the app, installs it as the cask `skyde/local/skyde` from a local tap (with `tmux`), and
nothing leaves the Mac. Launch SkyDE from Launchpad or Spotlight. `make brew-uninstall` removes it.

## Run

```
make venv dev
make host                              # builds native/target/release/skyde-host
make run DECK=examples/demo.md         # DECK: a deck file or a workspace folder
```

The app window opens on the deck, with the host inside the same process; the URL
(`http://127.0.0.1:<port>/?token=...`) is also printed. Click the status pill to connect: host `local` or an
alias from `~/.ssh/config`, the path of the Python to use, and a session name. The kernel lives in a tmux session
on the host, so it survives a host restart and is picked up again on reconnect. Cmd/Ctrl+S saves the deck and
its outputs; in a workspace Cmd/Ctrl+Shift+S saves a version.

Every save that replaces a file of the open folder keeps the replaced content: the last 20 versions of each file are
in a hidden `.versions/<file name>/` folder next to it (not for the outputs file; not on a remote host's folder).
File > Restore previous version lists them for the file in front, newest first; Restore puts one into the open
document as one edit that Undo takes back, and saving writes it. A save never fails for want of a version: the
reason is shown instead. `.versions/journal.log` beside them lists each write (time, file, sizes before and after, who
asked), the last 1000.

`skyde-host` is the same binary `make run` starts:

```
skyde-host [--port N] [--no-browser] [--share-bind ADDR] [--appearance system|off]
        [--plugins DIR] [--python PATH] [--frontend DIR] [deck]
skyde-host run-check [--target local|<ssh alias>] [--python PATH] [--save] <deck>
```

`--no-browser` stays headless and only prints the URL, `--share-bind` sets the address the share listener binds
(instead of the LAN one), `--appearance off` stops reading the Mac's glass and accent settings, `--plugins` and
`--frontend` name the plugin and page folders, `--python` the Python the plugins' service halves run with (else
`python3`). `run-check` runs every cell of a deck headlessly and prints a table (`docs/FORMATS.md`).

Closing the window stops the host. Exporting a PDF in the window opens a save panel and prints the page natively.
`make app-bundle` builds the macOS app bundle (`cargo tauri build`).

## Workspace

A workspace is a folder on this Mac for one presentation: the deck, its helper `scripts/`, `assets/`, comments and cell
outputs, and a git repository whose commits are the deck's VERSIONS. Git must be installed on this Mac.

- Create: File button (the deck name), Workspace, type the folder (for example `~/SkyDE/my-talk`, new or empty), Create.
- Open: the same dialog with Open, or `skyde-host ~/SkyDE/my-talk`.
- Versions tab: Save version (Cmd/Ctrl+Shift+S, optional name in the box beside it), Open (read-only), Restore
  (your current state is saved as a version first; history is never rewound). A dirty workspace is also saved as a version
  when you start presenting. The app never pushes.
- The kernel sees `SKYDE_WORKSPACE` (the folder) and `SKYDE_TARGET` (the folder you connected with), both importable, workspace
  first; the connection sheet's "Kernel works in" chooses the working folder, no restart. For a remote kernel the app keeps a
  one-way copy of the workspace on the host (`~/.skyde/mirrors/<id>`, sent from this Mac on connect and after every
  save) and `SKYDE_WORKSPACE` points there; a copy edited on the host is replaced and a toast names the files.

- Share a workspace: Export > Workspace bundle (.skydebundle) writes one file (the history and the cell outputs). To open one, type
  the new folder and the bundle file in the Open dialog (Open bundle), or `skyde-host file.skydebundle --into <folder>`;
  it becomes a new workspace and a received template asks for trust like any other.
- Slide pictures for review: Export > Render slides for review writes `.skyde/renders/1.png`, `2.png`, ... (git-ignored), for
  a person or an agent to look at.
- Agents: the host prints an MCP endpoint (`http://127.0.0.1:<port>/mcp`, the page token as a Bearer header) with tools
  to list, read, edit and check slides, run a cell, read its outputs and render a slide. They work in the open editor
  page, so an edit shows live and is one undo step. Running a cell is code execution, with the page's authority.
  Client config: `docs/PROTOCOL.md`.
- Make a workspace from a plain deck: File > Make a workspace..., type the folder; the original stays
  and, opened again, offers the workspace. What is copied: `docs/FORMATS.md`.

A plain `.md` deck works as before: sidecars beside it, no versions. Layout and rules: `docs/FORMATS.md`.

## Appearance

The gear in the ribbon's top strip opens File > Settings, where Appearance is. Two looks: Glass (translucent, floating panes; the default on Apple
devices) and Expressive (attached panes, rounded pill controls; the default elsewhere), each in Light, Dark or System
(the device's setting). Glass takes its accent from the Mac when the host runs on one, or a colour you choose;
Expressive builds its palette from an accent colour. A deck with a template keeps its slides and gives the chrome its
brand colour (the first of its dark colours that is a colour, not black or grey, else its first accent).
Decks without a template use the look's own slide style,
light or dark like the editor. The choices are kept
per device in the browser.

## Keyboard

Keys are ignored while typing in an editor or form field.

| Key | Action |
|---|---|
| Right, Space, PageDown / Left, PageUp, click (presenting) | next / previous step of the slide (reveals, builds, highlights), then the slide |
| Home, End | first / last slide |
| Shift+Enter | run the cell (in its editor) |
| Shift+Enter, Cmd/Ctrl+Shift+Enter | in a Python file's editor: run the selection (or the line) / the file, in the kernel |
| Tab / Shift+Tab | indent / dedent by 4 spaces in a cell (Esc then Tab leaves the cell) |
| Ctrl+Enter, Cmd+Enter | run the cell (in its editor) |
| Esc | leave the editor, dialog or presenting mode; deselect the box; commit inline text |
| Enter | on a selected cell: focus its editor |
| I, I | on a selected cell: interrupt the kernel (twice) |
| 0, 0 | on a selected cell: restart the kernel, after a confirmation (twice) |
| Arrows, Shift+Arrows | with a box selected: nudge 0.1 % / 1 % |
| Delete, Backspace | with a box selected: remove it |
| Shift/Cmd-click, drag on empty stage | add to the selection / marquee-select; arrows and Delete act on all |
| Cmd/Ctrl+C, X, V, D | copy, cut, paste, duplicate the selected items |
| Cmd/Ctrl+G, Shift+Cmd/Ctrl+G | group / ungroup the selection |
| Cmd/Ctrl+Z, Shift+Cmd/Ctrl+Z | undo / redo every edit (not while typing in a code cell) |
| double-click | edit a text block or the slide title inline (Enter or click away commits, Shift+Enter newline) |
| F5, f | present from this slide (Shift+F5 from slide 1) |
| Cmd+Return, Cmd+Shift+Return | outside an editor or field: present from this slide / from slide 1 |
| Cmd/Ctrl+B, I, U | in the inline text editor: bold, italic, underline the selection (an empty selection formats the whole box) |
| g | gauges overlay |
| t | the docked terminal panel on or off (the Terminal button does the same); Esc stays in the terminal |
| c | hide or show the toolbar |
| p | open the presenter window |
| l | laser pointer |
| m | presenting mode: show the bottom bar |
| Cmd/Ctrl+S | save deck and outputs |
| Cmd/Ctrl+Shift+S | save a version (workspace only) |

## Test

- `make gate`: format and type checks, `make native` (the Rust host's format, lints and tests), then all tests (`pytest tests plugins`, includes the browser tests). The entry point CI runs.
- `make test-fast`: builds the host, then the host-level, agent and node tests, no browser.
- `make native`: only the Rust host's format check, clippy and tests.

## Modules

One page maps every module and the main flows: `docs/ARCHITECTURE.md`. Start there; read `native/crates/core/src/server.rs` and `frontend/main.js` first.

## Contracts

- `docs/PROTOCOL.md`: HTTP routes, WebSocket ops and events, remote layout.
- `docs/REMOTE.md`: first-run checklist for a remote host (ssh alias, Python with ipykernel, tmux, GPU, network drop).
- `docs/PLUGINS.md`: the plugin contract: manifest, page half and host API, conditions, service half (JSON-RPC), the bus, MCP tool naming.
- `docs/FORMATS.md`: deck syntax, outputs sidecar, theme JSON.
- `docs/ARCHITECTURE.md`: the processes, a module map of native/crates and frontend/, the main data flows, security invariants, where state lives.

## Security

The host listens on 127.0.0.1 only (the share listener answers on the LAN only while a share runs). `/api`, `/deck` and `/ws` need the per-run token and a local Origin, and
pages carry a strict CSP. A deck whose theme runs code on this Mac (a Sphinx folder or a URL) is built only after you trust it in the page. Use one driving tab per session (the presenter window only follows).

## Licences

Vendored libraries in `frontend/vendor/` are built from npm packages by `tools/vendor`: CodeMirror (MIT),
DOMPurify (MPL-2.0 or Apache-2.0), ansi_up (MIT), xterm.js and its fit addon (MIT), Google's material-color-utilities (Apache-2.0); the slides plugin's markdown-it (MIT), KaTeX (MIT) and Mermaid (MIT) are built into `plugins/slides/page/vendor/`. Fonts are SIL OFL 1.1: see `frontend/vendor/fonts/LICENSES.txt`. A template has its
own licence and it applies to every deck that uses it; see `assets/templates/*/SOURCE.txt`. The bundled example
uses SlidesCarnival "Hexagonal Tech", CC BY 4.0, credit to SlidesCarnival required.
