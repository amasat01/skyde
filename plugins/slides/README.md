# Slides plugin

The slides product behind the platform contract (`docs/PLUGINS.md`), both halves in this folder. The service half
is a Rust crate (`service/`, linked into the app) that knows nothing of the host but the contract, themes included
(`service/src/themes/`: the PowerPoint and web importers; `service/src/theming.rs`: build, trust questions and
cached files); renders (`renders.rs`) and the share feed (`sharefeed.rs`, the markup viewers get) are here too.

The page half is `page/`: `index.js` (the entry the host imports; its `start(host)` wires the deck), `host.js` (the
host API object every other module reaches the host through), the deck's modules beside them (module map:
`docs/ARCHITECTURE.md`), the stylesheets the manifest's `styles` names (`deck.css`, `deck-modes.css`,
`vendor/katex/katex.css`) and `vendor/` (KaTeX, Mermaid, markdown-it, built by `tools/vendor/build.mjs`). The deck
prints through `host.print`, and the share pages wear the same `styles`. `tools/deck.mjs` drives the same parser
and edit functions from a script.

The `deck` file kind (`*.md`) is `claim: "explicit"`: a Markdown file opens as a deck only from the workspace's
`open` list, `--deck` or the plugin's Open and New pages; the Explorer, search and quick open show it as text.

| method | meaning |
|---|---|
| `slides/export {kind, spec, outputs?, dir?}` | `ipynb`, `markdown`, `images` or `pptx` from the page's frozen deck; answers `{bytes, type}` (`exports.py`, `pptx_export.py`) |
| `slides/cells {path}` | `{cells, web, outputs}`: the code cells of the deck in order, its `{web}` ports and the outputs sidecar (`documents.py`); `run-check` and `web_open` use it |
| `slides/files {path}` | `{files, trees, text, history, sidecars}`: what a workspace made from the deck copies; the host walks each tree (`references.py`) |
| `slides/frontmatter {text}` | the flat `key: value` pairs of a deck's front matter |
| `slides/deck {path}`, `slides/save {path, text, outputs, version}` | the deck, its outputs and its version (SHA-256 of its bytes); a save over another version is a 409 `changed on disk` (`deckio.py`) |
| `slides/comments {path}`, `slides/save_comments {path, comments, version}` | the comments sidecar under the same version rule |
| `slides/asset {path, name, bytes}`, `slides/include {path, file}` | store an image or video beside the deck; the text of another deck of its folder |
| `slides/decks {}` | the decks of the open folder: the workspace's, or a plain deck's own folder; `[]` while nothing is open; the page opens one with `POST /api/open` (`decks.rs`) |
| `slides/theme {path, template, mode?, python?}`, `slides/trust {path, template, python?, decline?}` | the theme for a deck's template keys, or the question whether to trust a template that runs code; the user's answer. The host keeps the trust and hashes the template folder (`host/trust_check`, `host/trust_grant`, `host/tree_files`); the built themes live in the `state` folder (`theming.py`, `themes/`) |
| `slides/templates {path?}` | the `.pptx` files and Sphinx folders a deck can name: those of its folder and of the workspace folder, with their `assets/`, as `{template, runs_code}` relative to the deck's folder (`theming.py`); Design > Template and File > New list them |
| `slides/carry_trust {path, to}`, `slides/theme_asset {path}` | give a copy of a deck the trust of the original; the bytes of a built theme's file, reached as `GET /plugins/slides/api/theme_asset/<hash>/<file>` |
| `slides/render {slides?}` | write the page's pictures of the slides into `.skyde/renders/` (the page request `render {slide}`; `renders.py`) |
| `slides/share_start {mode}`, `slides/share_state {...}`, `slides/share_revoke {role}`, `slides/share_stop {}` | the share calls: the state is sanitised here (`sharefeed.py`), the process and the LAN listener are the host's (`host/share_*`) |
| `tools/call {name, arguments}` | the manifest's `service` tool `render {index}` (`slides_render`): one slide as `{image}`, MCP image content |

Writes go through the host (`host/write_file`; `hostlink.py`). Method params and answers: `docs/PROTOCOL.md`.

The export formats are in `docs/FORMATS.md`; the route is in `docs/PROTOCOL.md`. Tests: `tests/`, the service's unit tests and the deck's browser tests, which use the rootdir `conftest.py` fixtures
and run in the gate with the host's (`make gate` collects `tests plugins`).

## Template edits in the deck

Design > Edit template moves, resizes and hides the pieces of a layout for every slide on it, and the deck keeps
the result as one front matter key per edited layout (the template file is never changed). A slide's own `boxes:`
wins over the layout's key, which wins over the template's own place.

```
---
template: corp.potx
theme: {brand: "#12303F"}
footer: Live code demo
template_default: {title: 4 19 90 9, body: 4 31 90 55, number: hidden, title_slot: Slide Title}
template_title: {title: 4 41 76 11, logo: 2 3 9 6, title_slot: Corp_Title}
---
```

- The key is `template_` and the layout a slide writes in `layout:`; spaces in a layout name are written `-`
  (`template_Title-and-Content` is the layout `Title and Content`). A key whose layout the template lacks is kept
  and reported.
- Members: `title`, `body`, `left`, `right`, `footer`, `number`, `date`, `logo`, each `x y w h` in percent of the
  slide or `hidden`; `title_slot` names the template placeholder (by its name in the `.pptx`) that holds the
  title. Unknown or invalid members are kept as written and reported.
- `footer:` stays the deck's footer text; hiding the footer writes `footer: hidden` in the layout key.
- A text piece's style: `<piece>_size` (the unit of a text block's `size`), `<piece>_color` (`#rrggbb`),
  `<piece>_font`, `<piece>_bold` (`true` or `false`), `<piece>_align` (`left`, `center`, `right` or `justify`)
  and `<piece>_valign` (`top`, `middle` or `bottom`), for `title`, `body`, `left`, `right`, `footer` and
  `number`. A picture of the layout's own artwork is a member named by its name in the template with `-` for
  spaces (`IMG_Corp_Logo: 1 91 12 8`, or `hidden`); resizing keeps its proportions. Written in this order: the
  pieces each followed by its style, the artwork pictures, `title_slot`.
- A slide's own text style is one key on the slide, `style: {title_align: center, body_font: Inter}`, with the
  template style members of its `title`, `body`, `left` and `right`; it overrides the layout's `template_<layout>`
  on that slide only and is written by the format pane when a region is selected.
- The logo, footer, slide number, date and artwork pictures are the template's, like a slide master: outside
  Edit template they cannot be selected, moved or deleted, and a double-click on one opens Edit template with it
  selected. A `boxes:` line already in a deck for one still applies. In the mode Copy puts a picture piece on the
  clipboard as a PNG and a text piece as its text. `logo_size` scales the theme's default logo frame, so a moved
  logo keeps its size.
- With nothing selected, Edit template's format pane shows the Theme settings (Design > Customize opens the same
  place); both write into the deck. The edits made in the mode have one undo history that lives only inside it:
  Cmd+Z outside the mode never takes them back.
- Design > Rebuild template builds the deck's web template again from its site, instead of the copy kept from the
  last build (choosing the same address again stays a quick load of that copy). The web template is also checked
  against its site in the background after it loads: when the site's page, stylesheets or logo changed, it is
  built again and applied with the note "Template updated from <host>"; offline, nothing happens. A build that fails keeps the
  template on the stage and says why.
