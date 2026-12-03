# Formats

Written from `plugins/slides/page/deck.js`, `plugins/slides/page/slides.js` and `plugins/slides/service/src/themes/`.

## Deck

A deck is one Markdown file. Slides are separated by a line `---`. `examples/tour.md` is a complete small deck
(its own template, a cell with a plot, two columns, maths, a diagram); this is its start in the editor's text view:

![The first slides of examples/tour.md as text](images/source-dark.png)

Frontmatter is a flat block of `key: value` lines between two `---` lines (no nesting); a value in matching quotes reads as its content (`background: "#fff"`). The block at the very top
is the deck frontmatter and is also slide 1's own. A `---` block right after a separator is that slide's
frontmatter. Keys read by the app:

| Key | Where | Meaning |
|---|---|---|
| `template` | deck | `.pptx` or `.potx` file or Sphinx folder, relative to the deck file, or an `http(s)` URL (Design > Template and File > New write it; Theme JSON below) |
| `theme` | deck | the deck's own overrides of its template, a flow map of optional members: `{brand: "#12303F", accent: "#00AE9D", background: "#FFFFFF", text: "#12303F", code_bg: "#1E3A34", heading_font: "Arial", body_font: "Arial", logo_size: 60}`. `brand` is the template's dark brand colour (`dk2`, which is also the app's accent), `accent` its first accent, `code_bg` the panel colour of code cells (`--code-bg`, a web theme's); `background` and `text` win over every layout's own colours (a slide's own `background` and `text` keys still win); `logo_size` is a whole number of percent, 10 to 200, of the template logo's own size. Colours are `#rrggbb`; a font name is 1 to 64 letters, digits, spaces, `.`, `+`, `_` or `-`. An invalid member is ignored and named in a message. No effect without `template`. Design > Customize edits it (one undo step per change; "Template" removes a member, "Reset to template" the key); it is applied over the template for the stage, thumbnails, presenter and the PDF / HTML export, without building the template again |
| `footer`, `header`, `logo` | deck or slide | text (logo: image path) shown on the slide; the slide's value wins |
| `page_numbers` | deck or slide | `true` shows the slide number |
| `run_all` | deck | `confirm` makes Run all (ribbon, Kernel view, Restart and run all) ask first; absent = it runs at once |
| `cells` | deck | `editor` shows cells as plain editors; anything else is the default look |
| `size` | deck | `fhd` (default) or `4k`: the resolution of the pictures the app makes of the slides (see Canvas tools); set in Design > Slide size |
| `kernel` | deck | `{host: h100, python: ~/envs/x/bin/python, folder: ~/project}`, every member optional: the host (`local` or none is this Mac), its Python and the kernel's working folder; a relative `folder` is read from the host's home folder, as `cd` reads it. The connection sheet opens with these values over the remembered ones and says "From the deck"; a field you change there wins for that connect. The status pill shows the kernel's folder and warns when it differs from the deck's, with a button that reconnects in the deck's folder. Other members are ignored |
| `guides` | deck | `[{axis: x, at: -120}, {axis: y, at: 40}]`: guide lines for items to snap to, `at` in points from the slide centre; `x` is a vertical line, `y` a horizontal one |
| `layout` | slide | layout name, default `default` |
| `background` | slide | the slide's own background: a CSS colour (`#102030`, `var(--accent1)`, `color-mix(...)`), a `linear-gradient(...)`, or the path of an image relative to the deck (drawn cover, served from `/files/`). Absent = the theme's |
| `template_background` | deck, slide | the background drawn behind every slide that has no `background` of its own: the same kinds of value as `background` (colour, gradient, or the path of an image, such as an SVG with artwork, relative to the deck); a slide's `template_background: false` leaves it out. It is part of the slide, not an item, so it cannot be selected or moved while editing |
| `background-size` | slide | `cover` (default) or `contain`, for an image background |
| `text` | slide | `light` or `dark`: readable text colour tokens (`--fg`, the title colour) for that background. Absent = the theme's |

The background keys apply in Edit mode, presenting, the presenter window and cockpit previews, thumbnails and the PDF / HTML export. With nothing selected on the slide (click an empty part of it) the format pane offers Background...; the slide panel's right-click menu has Format background... too. The panel has the Solid colour panel, a Gradient tab, an Image tab (a path, Choose from Files... which uploads next to the deck, or drop an image on the panel), the Text Light / Dark choice, Apply to all slides and Reset to theme; each action is one undo step.

A value of `false` switches a footer, header, logo or page number off for that slide. Unknown keys are kept and
ignored.

Layouts: `default`, `title`, `two-cols`, `code` always exist. With a template, any template layout name works,
and the aliases below map the four names (and `section`) to template layouts. An unknown name logs a warning and
falls back to `default`.

Regions: a line `::name::` starts a region. `::left::` and `::right::` are the usual pair (`right` fills the
template's second body box). Text before any region is the `default` region.

Body text is Markdown, with images and video paths relative to the deck (served from `/files/`). Output is
sanitised HTML.

### Text formatting

Select a text block and the format pane docks on the right. With the box selected (or nothing selected in the inline editor)
it sets block attributes: `size=<px>` (shown in pt, pt = px / 2), `color=<css>` (`var(--accent1)` follows the theme),
`font="<family>"` (quoted when it has spaces; `var(--font)` is the theme body font) and the bare flags `bold italic
underline strike`. The alignment buttons set `align=left|center|right|justify` and `valign=top|middle|bottom`
(vertical needs a box with a height); they always act on the whole box, and clicking the pressed one goes back to the theme's. Absent = the theme's value. With a selection in the inline editor it writes Markdown around it:
`**bold**`, `*italic*`, `~~strike~~`, `<u>`, `<sub>`, `<sup>`, and `<span style="color:..;font-size:..px;font-family:..">`
for colour, size and font. Cmd/Ctrl+B, I and U work inside the editor. The font list shows the theme's fonts, the bundled
ones and common families only when they are installed.

The colour button (an "A" over a bar in the current colour) opens the colour panel. *Theme colours* are one column per
theme token that exists (`--bg --fg --accent1`..`--accent6`) with six rows: the colour, lighter 80 / 60 / 40 % and
darker 25 / 50 %. They write values that follow the theme: `var(--accent1)`, `color-mix(in srgb, var(--accent1) 40%,
white)` (lighter 60 %), `color-mix(in srgb, var(--accent1) 75%, black)` (darker 25 %). *Standard colours* are
PowerPoint's ten fixed hex values. *Automatic* removes the colour (back to the theme). *More colours...* opens a
continuous picker (saturation/brightness square, hue strip, hex field, eyedropper where the browser has one) and writes
`#rrggbb`. Esc closes the panel; arrow keys move in the grid and the picker.

### Shapes

A shape is a block with its own kind, optional Markdown body shown centred (the text attributes above apply to it):

```
::: shape {#note x=30 y=40 w=25 h=15 kind=callout fill=var(--accent2) stroke=none tail=20,130}
Look here
:::
```

| Attribute | Meaning |
|---|---|
| `kind` | `rect` (default), `rounded`, `ellipse`, `line`, `arrow`, `callout` |
| `fill` | a CSS colour or `none`; default `var(--accent1)` (`line` and `arrow` have no fill) |
| `stroke`, `width` | outline colour or `none` (default none; `line` and `arrow` `var(--fg)`) and its width in px (default 3) |
| `dash` | bare flag: dashed outline |
| `opacity` | 0..100, the fill's opacity (default 100); see the item attribute `opacity` |
| `flip` | `h`, `v` or `hv`: a `line` or `arrow` runs from the box's top-left to its bottom-right, mirrored by `flip`; `w` or `h` may be 0 |
| `tail` | `dx,dy`: a `callout`'s tail tip in % of its box (default `20,130`) |

It is drawn as one SVG under the text. Insert > Shape offers Rectangle, Rounded rectangle, Ellipse, Line, Arrow,
Callout and Highlight (a rectangle with `fill=var(--accent1) opacity=25 stroke=var(--accent1) width=3`). A selected shape
shows Fill and Outline (the colour panel with "No fill" / "No outline"), the outline width and a dashed toggle in the
format pane, next to the Opacity group and the text controls. A line or arrow shows two end handles (they write
`x y w h flip`), a callout one handle at the tail tip (it writes `tail`). While a handle is dragged the picture is
redrawn when you let go.

### Maths, tables, diagrams, icons, morph, include
- Maths: `$x^2$` inline and `$$\int_0^1 f$$` display, in any Markdown (KaTeX, fonts local). `\$` is a dollar sign; code spans and code cells are left alone.
- Tables: Markdown tables take the theme's colours; `:--`, `:-:`, `--:` set the column alignment. In Edit mode, double-click a table in a text block for a grid editor (rows, columns, alignment, cells).
- Mermaid: a fenced `mermaid` block inside a text block draws as an SVG in the theme's colours; a syntax error shows its message in the box. The library loads only when a deck has such a block.
- Icons (Lucide, ISC): `::: icon {#id name=heart color=var(--accent1) width=2 x=40 y=40 w=8 h=14}` with an empty body. `color` is any CSS colour (the icon uses `currentColor`), `width` the stroke width (default 2). Insert, Icon opens a searchable picker; double-click an icon to change it.
- Morph: a cell with `:morph-from: <cell id>`, when entered forwards while presenting from the slide that holds that cell, animates the code token by token (kept tokens move, others fade, about 600 ms; none with reduced motion), then shows the live editor. Animations > Morph code lists the previous slide's code cells and writes the key (None removes it); Insert > Table adds a Markdown table block of the size picked.
- Include: a slide whose only content is a fence `{include} other.md` (path relative to the deck, `.md`, inside the deck's folder) is replaced by the slides of that file, read-only: an edit shows "edit this slide in other.md". The included file cannot include files itself, and including the deck itself is refused (a visible error slide). Cells and blocks in the included file should carry ids.

### Gradient text

The `color` attribute, and the colour of an inline `<span style="color:...">`, may be
`linear-gradient(<deg>deg, <c1>, <c2>)`; it is drawn as a text-clipped background (`background-clip: text`, transparent
text). The colour panel's Gradient tab picks two stops (from the theme grid, the standard row or the picker) and an angle
(0, 45, 90, 135, 180, 270) with a live preview, and applies to the selected text boxes (or the inline selection).

### Cells, outputs, gauges, blocks

A live cell is a fence with a language and then option lines `:key: value` (read until the first other line):

````
```{code-cell} python
:id: train
:x: 10
:y: 20
:w: 50
:h: 40
:show: both
:style: exhibit
print("hi")
```
````

- `id`: cell id; without one the cell gets `c1`, `c2`, ... in order. Use ids if you want outputs to persist across edits.
- `x y w h`: position and size in percent of the stage. Without them the item flows in its region. The editor writes these.
- `show` (default `both`; `code`, `output`) and `style` (default `exhibit`, or `editor` from `cells:`) are set on the cell element for CSS. `show: none` hides the cell while presenting, in the presenter window and cockpit previews and in the PDF / HTML export (it takes no space there); in Edit mode it is faded to about 40 %, stays editable and its grip tab reads "hidden". The Appear menu's "Show code while presenting" writes or removes it. Its output can still be shown by an `{output}` box; with none on the slide Edit mode says so inside the cell. `run: enter`, prerun and Run slide include hidden cells (Run slide in source order).
- The language defaults to `python`.
- Cell look, a limited set so the syntax colours and the theme stay consistent; absent = the theme's look. `bg`: `panel` (default), `transparent`, `lighter`, `darker`, or `accent1`..`accent6` (a light tint, 14 % of the accent in the panel colour). `border`: `none`, `subtle` (a softer line), `accent`, or a `#rrggbb` colour (a deck gives each case its own identity with it). `radius`: `square` or `rounded`. `code-size`: the editor's font size in px (an output inside the cell follows proportionally). The Cell menu (bar button and right-click) writes them for every selected cell, one undo step each.
- Any `{output}` box shows a small run button (top right, on hover, in Edit mode and while presenting) that runs its cell; the presenting right-click menu on an output box offers Run cell and Clear output.
- `fade-in: true` on a cell or an `{output}` box: when its output area goes from empty to filled it fades in over 400 ms (none with reduced motion); absent = off. The Appear menu's "Fade in new output" writes or removes it.
- `timeout` (seconds): the host interrupts the cell when it elapses and the run ends with status `timeout`.
- Files a cell saves into the directory in the environment variable `SKYDE_OUTPUTS` on the host (images png jpg jpeg gif svg webp, video mp4 webm mov, up to 200 MB) are pulled by the host and shown by media blocks; see `docs/PROTOCOL.md`.

```` ```{output} train ```` puts the output of cell `train` in its own spot; it takes the same `:x:` `:y:` `:w:` `:h:`
lines. ```` ```{gauges} ```` puts the CPU, RAM and GPU gauges there, with the same placement lines.

```` ```{terminal} ```` places the session's live terminal (one per session, the same node as the docked panel) with the same
placement lines. ```` ```{media} <glob> ```` (default `*`) shows the newest file of the session's outputs folder
(`$SKYDE_OUTPUTS` in the kernel) whose name matches the glob: an image, or a video muted, looping and autoplaying. The
last file per glob is kept in the outputs sidecar under `media:<glob>`, so a reopened deck shows its last frame.
Clear all outputs (the Kernel view's, the ribbon's and the command's) leaves a cold deck: every cell loses its output and its
status strip (count, status, run time), every `{media}` slot is emptied, and the next save writes the outputs sidecar with no
cell and no `media:<glob>` entry. The files stay on the kernel's host. A reconnect lists the whole outputs folder again, so the
command also keeps a cut-off in the sidecar, `media-cleared-through`: the newest file mtime (seconds, the host's clock) it
emptied; a `{media}` slot ignores every file at or below it, and only a newer file shows again. A clear made before the host has
listed its files (no connection yet) is kept as `pending` there and the next listing sets the cut-off to its newest file. Like
a run's output, the cleared state is written by the next save (Cmd+S writes the outputs even when the text did not change), not
by the command itself. A cell's own Clear output also resets its status
strip; it leaves `{media}` slots alone, since a slot belongs to a glob and not to a cell.
A cell option `:timeout: <seconds>` stops the run after that time (status text "Stopped after <s> s").
Deck frontmatter `plots: theme|default` (default `theme`): once per ready kernel the page sends a silent setup that gives
matplotlib the theme's colours (transparent figures, foreground text/axes/ticks, muted grid, the accent colour cycle,
the body font); `default` leaves matplotlib alone.

Deck frontmatter `gauges: <x> <y> <w> <h> [style=strip|compact|full] [size=<px>]` (percent of the slide; `strip` is the default: dial with its label beside it; `compact`: label and percentage only; `full`: larger dials, label and sub-line below; `size` is the dial diameter in slide pixels) puts the CPU, RAM and GPU gauges, while the gauges overlay is on, in a slim
strip at that rectangle of every slide that has no `{gauges}` item of its own: each dial with its label beside it, scaling with the stage,
so a deck can keep them in a band its content leaves free. The deck opens with the overlay on; the G key toggles it. Without the key the
overlay sits in the window's bottom right corner as before.

In Edit mode the overlay of a deck with this key is a frame over its rectangle: click it to select, drag it or its corner handles to
move and resize it (the arrow keys and the Position fields of the format pane work too), and the pane's Gauges group sets the style
and the dial size. Each change rewrites only the key, as one undo step, keeping it short (the default style and an unset size are left
out); Delete removes the key. Insert > Overlay writes the key with a slim band along the bottom (`gauges: 3 92 40 6`) when the deck has none.

Deck frontmatter `panel: opacity=92.5 radius=22 soft=28` (all three optional) sets the look of the pictures a kernel draws and
of the videos a media block shows: the base opacity in percent, the corner radius and the soft edge in pixels of a 1400
px wide picture. A template can give the same numbers as the tokens `--panel-opacity`, `--panel-radius` and
`--panel-soft`; the deck's `panel` wins over the template's, and a media block's own `:soft:` and `:radius:` win over
both for that block. The setup the page sends to a ready kernel carries the numbers in force in its environment as JSON
(`SKYDE_PANEL`), so a library drawing its own pictures can follow them; a video cannot be transparent, so the page shapes
its corners and fades its edges itself (radius and soft edge), while the opacity is the kernel's to draw.

A block is free text or an image with its own position:

```
::: block {#figure x=80 y=4 w=14 h=14}
![figure](fig.png)
:::
```

`#id` names it for morph transitions (default `b1`, `b2`, ...). Without `x y w h` it flows.

Fence rule: a fence opens with three or more backticks and closes with a line of at least as many. When saved
code contains a backtick run that would close the fence, the editor makes both fences longer.

Notes: if the last non-blank thing in a slide is an HTML comment `<!-- ... -->`, its text is the speaker note
(shown in the presenter window) and is not rendered. In Edit mode the notes pane under the stage ("Click to add speaker
notes"; the Notes button hides it) edits it; leaving the field writes the comment (one undo step), an empty field removes it.

### Arranging: z, group, step, build

These attributes work on every item: `{...}` attributes of a block, `:key: value` option lines of a cell, output, gauges,
media or terminal. The editor writes them; absent = today's behaviour.

- `z=<int>`: stacking order of placed items (CSS z-index; default by source order). The Arrange menu's Bring to front,
  Bring forward, Send backward and Send to back rewrite `z` as 1..n over the slide's placed items; forward and backward
  swap with the nearest overlapping neighbour.
- `group=<a>` or `group=<a>/<b>` (a nested path, outermost first): members of a group. Clicking a member selects the outermost
  group; each further click on a member of the selection goes one level deeper, the last one selects the item alone. Moving
  moves all, resizing the group box scales every member's rect. Arrange > Group (Cmd/Ctrl+G, two or more items) writes a fresh
  id on all of them; a selection that already holds groups nests them (`new/old`). Ungroup (Cmd/Ctrl+Shift+G) removes one
  level. Align and distribute treat an outermost group as one object.
- `opacity` (0..100, default 100; `opacity=40` in `{...}` of a block, `:opacity: 40` of any other item): a code cell fades only its panel
  (background and border), its code stays opaque; an `{output}` box, terminal, text block, image, media, web view, QR
  code, control and gauges fade as a whole; a shape fades its fill (the shape table). The format pane's Opacity group (a slider and a number field, shown
  for every selection) writes it on every selected item, one undo step per drag. In Edit mode only, an item at 20 or
  less that shows nothing else (a whole-fading kind, or an `{output}` box with no output) keeps a dashed outline so it
  can be selected; the outline never shows while presenting, in previews, thumbnails, renders or exports. A value outside
  0..100 is a finding of the deck check.
- `step=<n>` (n >= 1) and `build=items`: the Appear menu writes them ("With the slide" removes both, "On click n" sets
  `step`, "Items one by one" sets `build=items` on text blocks). Presenting them is described with the show mode.

Selecting: click, Shift/Cmd-click toggles, dragging on empty stage draws a marquee that selects what it touches.
Several items get a dashed box with corner handles; dragging, the arrow keys (0.1 %, Shift 1 %) and Delete act on all.
Cmd/Ctrl+C, X and V copy, cut and paste the items' source (an internal clipboard and, as text, the system clipboard);
pasting adds the items to the current slide with fresh ids, +2 % when it is the slide they came from. Cmd/Ctrl+D
duplicates. The terminal and gauges (one per deck) are not copied. Align (left, centre, right, top, middle, bottom) goes
to the selection's bounds, or to the slide for one item; Distribute (three or more) evens the gaps.

The slide panel's right-click menu: New slide after, Duplicate, Delete, Move up, Move down, Layout.

Right-click in Edit mode (the same menu list as the Arrange / Appear buttons, one command implementation each): on an item it selects it first unless it is already selected (a multi-selection stays and the menu acts on all of it) and offers Cut, Copy, Paste, Duplicate, Delete, Arrange, Group / Ungroup, Appear, Format... (the bar's panel for that kind), Copy as Markdown (the item's source on the system clipboard); a cell adds Run, Clear output, Show code while presenting and Cell style, an output box adds Run cell. On an empty part of the slide: Paste, Format background..., Layout, New slide after, Copy slide as Markdown, Speaker notes. Shortcut hints sit at the right; unavailable entries are greyed; submenus open on hover or Right and close on Left or Esc. Presenting mode keeps its own menu.

### Steps: reveals, builds, highlights, run on enter

While presenting, a slide can be revealed click by click. Edit mode always shows everything (items with a step carry a small
number badge); PDF and HTML export show the final state.

- `step=<n>` (block attribute or cell/output/gauges/media option line `:step: n`): the item appears on click `n`.
- `build=items` on a text block: its top-level list items (paragraphs when there is no list) appear one per click,
  starting at the block's `step` (default 1). The block itself is visible from the start.
- Cell `:highlight: 1-3|5|7-9` (lines may also be listed `1,3`): each `|` group is one click, starting at the cell's `step`
  (default 1); the group's lines are highlighted, the rest dimmed. One click past the last group all lines are normal again.
- A slide's steps are the highest of all of these. Next, Right, Space, PageDown and a click advance one step, then the next
  slide (at step 0); Previous, Left and PageUp go back one step, then to the previous slide at its last step. The position
  reads `3/10 · 2/4` when the slide has steps. The presenter window and cockpit show the next state: the same slide with one
  more step, or the next slide. Reduced motion: no fade.
- Cell `:run: never`: the cell never runs, for code that is shown and not meant to run: Run all (the Kernel view's and the ribbon's), "Run this and below", a control's `:runs:`, the run keys and every run button and menu item (on the cell and on its `{output}` boxes, editing and presenting) leave it out or do nothing, and the controls that would offer a run are hidden. `:run:` takes one value, so a cell is `never` or `enter`, not both (a repeated key keeps its last value). The cell shows a small "Not run live" label while editing and presenting (never in exports, thumbnails or renders), and its cached output from the outputs sidecar still shows.
- Cell `:run: enter`: in presenting mode the cell runs when its slide is shown, once per show (again after a kernel restart).
  Deck frontmatter `prerun: true` queues the next slide's `:run: enter` cells as soon as the kernel is idle, so they are not
  re-run on entering that slide.

### Comments, rotate, crop, connectors, effects

- Comments (ribbon Review > Comments, right-click an item > Add comment, or click a pin): stored next to the deck as
  `<deck>.comments.json`, `{itemId: [{id, text, ts, resolved}]}`, through the slides service's `comments` and `save_comments` methods (a
  stale `version` is a 409, as for the deck). Edit mode shows a numbered pin on each commented item (never presenting, in
  previews, thumbnails or exports). The panel lists, replies, resolves, deletes and jumps to the item. Comments follow item ids;
  a deleted item's comments stay listed as "(item removed)".
- `rotate=<deg>` on any placed item: turns it about its centre. A round handle above the selected item rotates it (Shift snaps to
  15 degrees); hit-testing follows the rotated shape, while the stored x y w h stay the unrotated rect (align, distribute and the
  marquee use the visible shape for selecting, the stored rect for geometry).
- `crop=<l>,<t>,<r>,<b>` on an image block (% of the picture cut from each side). Double-click a lone picture to crop: drag a side
  handle (the box shrinks with the picture, so the rest stays put), Enter or Esc leaves. Crop and the new x y w h are one edit.
- `::: shape {#id kind=connector from=<id> to=<id> route=straight|elbow}`: an arrow between the two items' nearest edge midpoints,
  redrawn while either moves. Both ends must be placed items. Insert > Shape > Connector: click the source, then the target.
  Right-click a connector > Route. Stroke, width and dash apply as for a line; a connector is selected, never moved.
- `anim=fade|fly-left|fly-right|fly-up|zoom|wipe` (400 ms entrance) and `emph=pulse|grow|dim` (400 ms) play when the item's `step`
  is reached while presenting (no effect without `step`, none with reduced motion). `path=<id of a line or arrow shape>`: on its
  step the item travels along that line and ends at its own place (800 ms). Edit mode shows the final state. The Appear menu has
  Effect and Emphasis submenus.

### Sections, summary slide, pasteboard, find, accessibility

- Slide key `section: <name>`: this slide starts a section that runs to the next `section:`. The slide panel shows a collapsible
  header per section; its menu (the `...` button, or right-click on a slide or header) has Add section here, Rename section and
  Remove section (one undo step each).
- Slide key `summary: true`: the slide also shows one tile per section (name and its first slide's title). While presenting,
  clicking a tile jumps to that slide.
- Pasteboard: in Edit mode a 25 % margin around the stage shows the items whose rect lies wholly outside 0..100. They are dimmed,
  can be dragged back in, and are never drawn while presenting, in the previews, the thumbnails and the exports. `deck.mjs check`
  reports them as info, not warnings. An item only partly outside still draws (and still warns).
- Find (Cmd/Ctrl+F) and Replace (Cmd/Ctrl+Alt+F), also in the ribbon's Review tab: searches titles, text blocks, notes and cell code (never
  attributes or fences), marks every match on the stage, Enter / Shift+Enter move between them. Replace and Replace all are one undo step.
  Pure helpers `findAll(text, q, matchCase)` and `replaceMatches(text, matches, replacement)` in `edit.js`.
- Check accessibility (ribbon Review > Accessibility; `node tools/deck.mjs check <deck> [--order]` for the source): images without alt text, text contrast
  below 4.5:1 (the page uses the rendered colours of the current slide; the tool only literal `color` against the slide `background`),
  and each slide's reading order (source order, with `z`). Each finding in the page selects its item.
- Insert web item... (ribbon Insert > Web item..., or right-click on the empty slide) adds a `{web}` item (an http(s) address, or a port of the host).

### Canvas tools: rulers, rays, guides, grid, points, 4K

Positions on the slide are counted in points on PowerPoint's 960 x 540 pt slide, from its centre: x runs -480 to 480 and y -270 to 270 downwards. View > Rulers shows rulers in points around the slide; the selection's extent is shaded on both. View > Rays draws lines from the selected item's edges and centre to the rulers. Dragging out of a ruler makes a guide (kept in the deck's `guides:` key; double-click edits its position in pt; drag it back onto a ruler to delete it). View > Grid shows a grid whose spacing in pt sits beside it; View > Snap turns snapping off or on. These settings are kept per browser. None of the tools draw while presenting, in thumbnails, renders or exports; they change nothing in the deck except the guides.

Dragging an item snaps it to the slide centre, to the edges and centres of the other items (the guide line spans the aligned items), to the deck's guides, to the grid when it is shown, to where items sit on the other slides (the guide names that slide), and to a gap that equals another gap between items on the slide. While dragging, the distance in pt to the nearest item on each side is shown, and an equal gap is drawn in full.

The format pane's Position and size group has X and Y (the item's top-left corner on the rulers' axes), W and H in pt, and the rotation in degrees; each committed field is one undo step and applies to every selected item.

`size: 4k` makes the stage's pictures draw at the pixels they show (figures the kernel draws get at least twice the pixels) and the slide images, the renders folder and the preview use 3840 x 2160; `fhd` uses 1920 x 1080. It never moves anything: positions are relative.

### Panes and zoom in Edit mode

The format pane has a grip on its left edge: drag it, or focus it and press Left / Right (Shift for larger steps), Home (widest) or End (narrowest); double-click resets the width, which this browser remembers. The slide is fitted again at every size change, so the whole slide, its corners and edge line stay visible between the panes, the ruler strips and the notes.

Zoom runs from 10 % to 400 % (100 % is one stage pixel per screen pixel): Cmd/Ctrl + `=` and `-` step through 25, 50, 75, 100, 150, 200, 300 and 400 %, Cmd/Ctrl + `0` fits the slide, a trackpad pinch (or Cmd/Ctrl + any scroll) zooms around the pointer, a mouse wheel zooms one step per notch around the pointer (Shift + wheel pans across), a two-finger trackpad scroll pans, and View > Zoom has the same as buttons. A mouse wheel is told from a trackpad by the shape of its events; a high-resolution mouse wheel that scrolls like a trackpad pans, and Cmd/Ctrl + scroll zooms for it. These keys do not zoom the browser page. When the slide is larger than the space, scrollbars appear and holding Space while dragging pans. Wheels and gestures act only over the slide area. Selecting, dragging, resizing, snapping, guides and rulers work at every zoom and count in points. The zoom is kept per deck in this browser only; presenting always starts at fit and keeps its own zoom (Z).

### Presenting: hide, time, transition, loop

Slide keys (between the `---` lines of a slide) and one deck key:

- `hide: true`: a backup slide. Next/Previous skip it while presenting; it is still reachable by number + Enter, Ctrl+G (title
  search) and the G grid, where it is dimmed. Edit mode shows every slide, dimmed in the slide panel.
- `time: <seconds>`: the slide's target time. The presenter view shows the slide and show clocks against the targets.
  **Rehearse** (bar or menu) records the time per slide; End show then offers "Save timings", which writes `time:` on the slides
  (one undo step).
- `transition: morph|fade|push|none`: how the slide is entered (default `morph`, today's behaviour). Animations > Transition writes it (Morph, the default, removes the key); "Apply to all" gives every slide the same value in one undo step.
- Deck key `loop: <seconds>`: kiosk mode. While presenting, advance every N seconds and wrap from the last slide to the first.

### QR codes (`{qr}` items)

One resolver, three layers; the most specific wins: (1) the theme's default, derived from its tokens (the accent when it reads at 4:1 on the
slide, else `--fg`; transparent background; `rounded` modules and eyes when the theme's radius tokens are 8 px or more, else `square`);
(2) the deck key `qr: <attrs>` on slide 0, e.g. `qr: style=dots eye=circle fg=var(--accent2) logo=deck frame=label`; (3) the item's own
options (`:style: dots`). Attributes: `style` square|rounded|dots|diamond|bars; `eye` square|rounded|circle|leaf; `fg` (a colour, `var(--x)`
or `linear-gradient(<angle>deg, c1, c2...)` across the modules); `eye-color`; `bg` (a colour or `transparent`, the default, which takes the
slide's own background); `logo` (a path, `deck` for the deck or theme logo, or `none`) and `logo-size` 10..22 (% of the area; clamped to 18, the largest the decoders in the tests read reliably); `frame`
none|box|label with `label` (default "Remote" / "Scan to follow"); `margin` (quiet zone in modules, at least 2, default 4). Error correction is
M, or H with a logo. Guard: a colour below 4:1 against the background is replaced by black or white, whichever reads better. The item's
context menu has "QR style...": a live preview, swatches, colours (any CSS value, gradients too), logo, frame, "Use as deck default" and
"Reset to theme"; each change is one undo step. The presenter view's codes use the same resolved style.

### Presenting: zoom, ink, recording, sharing

- **Z**, then drag a rectangle on the stage (or click for 2x): that region is magnified smoothly (instantly with reduced motion); Z or Esc
  returns. The presenter window mirrors it. In Edit mode View > Magnify does the same on the editing stage (the command arms the pick; Z or
  Esc returns, and editing waits meanwhile); the percent zoom is unchanged. **P** pen, **H** highlighter, **E** eraser, **C** clear the slide's ink; Esc puts the tool down.
  Ink is kept per slide for the show (stage coordinates, so it survives a resize), mirrored in the presenter window, and cleared on End show.
  **Keep ink on slide** (menu) saves it as one `::: shape {kind=ink d="<svg path data>" stroke width opacity}` item per tool, in its
  bounding box, as one undo step. (The path attribute is `d`, because `path=` names a motion path.)
- **Record** (bar or menu): this tab plus the microphone (browser permission prompts apply), a red dot while recording, and
  `<deck>-<date>.webm` downloads on stop or End show. A denied permission is said in a toast and nothing records. Slide Show > Record
  starts and stops a recording while editing; one started that way keeps running when a show ends, one started by the show ends with it.
- **Share**: Present asks "Share this show? Off / Phone remote / Audience link / Both" (the deck's `share: off|remote|audience|both`
  key on slide 0 only pre-selects the default; "Remember" writes it). Sharing starts a listener of its own inside the host, with
  its own HTTPS port on the LAN address (a self-signed certificate made on first use, kept in the host's cache folder); the QR encodes
  `https://<LAN ip>:<port>/r#<token>` (remote) or `/v#<token>` (audience). The presenter view shows the QR codes and the certificate's
  SHA-256 fingerprint, and a Revoke button per link. The viewer gets the slide's markup only (no cell outputs, errors, folders or host
  names; notes only on the remote); the remote sends `next`, `prev` or `goto N` (a slide number), which the presenter page applies.
  Tokens die when the share stops. Slide Show > Share and File > Share start or stop a share while editing (Phone remote, Audience link, Both): the
  audience follows the slide shown in the editor and the remote moves it. Presenting then keeps the running share and skips the question,
  and End show stops only a share the show started. Item ```` ```{qr} ```` with `:for: remote|audience` (Insert > QR: Phone remote, Audience link) or `:url: <http(s) address>` (Insert > QR: A link; the code always shows that address while presenting, with no share needed) is a placeholder in Edit mode ("QR code appears here
  while presenting") and the live code while presenting when that sharing is on (hidden when off).

While presenting: a number then Enter jumps to that slide (1-based, hidden slides count), Ctrl+G finds a slide by title, G shows the
grid, B / W show a black / white screen (any click or the same key closes it), `?` lists the keys. A run with no kernel never opens
the connection sheet on stage: the cell keeps its cached output, the presenter view shows "offline", and the connection is retried
in the background with backoff.

## Editing API

`plugins/slides/page/edit.js` is the one way the deck text changes. Every function is pure, `(text, ...args) -> newText`, splices
only the bytes it edits and leaves all others unchanged. The editor (Edit mode) is built on it; scripts can use it too.
Slides count from 0. An item is addressed by `itemId`: a cell id, a block id, `output:<cell id>` (an output with its own `:id:` line is addressed by that id), or `gauges`.

| Function | Effect |
|---|---|
| `setRect(text, slide, itemId, {x,y,w,h})` | position in % of the stage (option lines, or the block's `{...}` attributes) |
| `setAttrs(text, slide, itemId, {key: value\|true\|null})` | set or remove attributes of any item: a block's `{...}` (`id` is its `#id`), or option lines `:key: value` for the other items |
| `setNotes(text, slide, notes)` | the slide's trailing `<!-- ... -->`: added, replaced, removed when empty |
| `copyItems(text, slide, ids)` / `pasteItems(text, slide, source, dx)` | the source of items / append it to a slide with fresh ids and group ids, x y moved by `dx` %; returns `{text, ids}`; an output pasted with its cell follows the pasted cell, alone it keeps pointing at the original |
| `setMarkdown(text, slide, blockId, md)` | the Markdown body of a block |
| `setTitle(text, slide, md)` / `titleOf(text, slide)` | the slide's first `#`..`###` line (added when missing) / read it |
| `insertBlock(text, slide, {kind, rect, content, id})` | `kind`: `text`, `shape` (`attrs` = e.g. `kind=arrow`), `image` (content = path), `cell` (content = code), `output` (content = cell id), `gauges`; appended before the notes; id default `<kind>-<4 hex>` (`newId`) |
| `deleteItem(text, slide, itemId)` | remove the whole block or fence |
| `addSlide(text, at, layout)`, `duplicateSlide(text, i)`, `deleteSlide(text, i)`, `moveSlide(text, from, to)` | slide structure; the deck frontmatter stays at the top, with the first slide |
| `setSlideKeys(text, slide, {key: value\|null})` | keys of the slide's frontmatter (`layout`, `background`, `background-size`, `text`): replaced where they stand, added, or removed with `null` |
| `setLayout(text, slide, layout)` | the slide's `layout:` key (`default` removes it); `setSlideKeys` with one key |
| `ensureIds(text)` | an explicit id for every cell and block without one, so outputs stay attached when slides move |

## Runtime cells, host apps and the environment

- A cell whose code changed since its last successful run in this session shows a small "stale" badge; running it clears the badge (a failed run does not). Cells never run in this session are not stale (their cached "Last run" state is separate).
- Cell context menu: "Run this and below" runs that cell and every later cell of the deck in deck order, stopping at the first failure.
- `fit=scale|scroll` on a cell or an output: `scale` shrinks the output to its box, `scroll` keeps its size and scrolls.
- Deck key `env_file: <path>` (relative to the kernel's working folder, or absolute): on the host, `KEY=VALUE` lines (`export` prefix, `#` comments and quotes allowed) are loaded into the kernel's `os.environ` when it attaches. The kernel reads the file itself: values never pass through the host, the page, an event or the outputs sidecar. A missing file shows a warning in the connection status; the connect still works.
- ```` ```{web} <path-or-url> ```` with `:port: <n>`: a frame on an app running on the host (a dashboard, TensorBoard). The host forwards the app's port over the existing SSH connection (a local run uses the port directly) and serves it on its own origin (a second 127.0.0.1 listener) under `/web/<item token>/<id>/`, opened when the slide is first shown. Only ports declared by `{web}` items of the open deck can be opened, never the host's or the share process's own; an SSH forward is a direct channel of the existing connection, not a local listener. Without `:port:` the item shows a full `https://` URL as is. The frame is sandboxed (scripts, forms and popups; no same-origin access, so the app cannot reach the host). Absolute-path asset URLs inside the app (`/static/x.js`) are not rewritten.
- Dropping a folder on the Files tree uploads it recursively, keeping relative paths and creating the folders on the host; the "Replace?" question is asked per file.

### Controls, compare, languages, run-check, base-path apps

- ```` ```{control} ```` with `:var: <name>`, `:kind: slider|dropdown|toggle`, `:min:` `:max:` `:step:` (slider) or `:options: a|b|c` (dropdown), `:value:`, `:label:` and `:runs: <cell ids, space separated>`: an input on the slide. Changing it sets the kernel variable silently (`name = <repr of a number, true/false or one of the listed options>`: a typed value is never code) and runs the `:runs:` cells in order, 300 ms after the last change while a slider is dragged. The variable exists after the first change: give it a default in a cell.
- Cell bar button "Compare": keeps the previous run's output in memory and shows it above the new one ("Previous run").
- ```` ```{code-cell} r ```` (any language name or kernelspec name on the host, e.g. `r`, `julia`, `bash`): that language's kernel starts lazily from the host's `jupyter kernelspec list`, in its own tmux session, with its own variables. A missing kernelspec is a cell error. Stop and Restart act on the cell's kernel; the toolbar Restart restarts python and drops the others (they start again on their next run).
- `skyde-host run-check <deck> [--target local|<ssh alias>] [--python P] [--save]`: runs every cell in deck order through the same session code, prints a table (cell, status, ms, first error line) and exits 1 on any failure. Outputs are written to the sidecar only with `--save`. Over ssh it needs key or agent authentication (no prompts).
- ```` ```{embed} <file or topic> ```` with `:plugin: <id>`, `:view: <view id>`, optional `:params: <json>` and `:state: <json>`, and the usual `:x: :y: :w: :h:`: a plugin's presented view on the slide (`docs/PLUGINS.md`, "Embedding a view on a slide"). Only the interactions the plugin declares work; the ribbon is not touched; a double-click opens the file's own tab. Static copies (thumbnails, the presenter window, shared slides, HTML, PDF and picture exports) show the view's still picture; the `.pptx` export has it as a picture, or a labelled "Embedded view: <plugin>/<view>" box when the view has none.
- `{web}` with `:base: true` and `:id: <name>`: for apps that must be served under a base path (Streamlit `--server.baseUrlPath web/<name>`, TensorBoard `--path_prefix /web/<name>`, Gradio `root_path`). The host keeps that prefix, serves `/web/<name>/...` with a cookie set by the first request, and passes WebSockets. Rewriting `/`-rooted URLs in responses was rejected: it cannot reach URLs built by JavaScript or WebSocket URLs, while a base path is supported by these apps themselves.
- Dropping a folder also creates its empty sub-folders on the host.

### Opening decks, exports

- Open...: (plain decks) lists the `.md` decks in the open deck's folder and one folder level below; picking one switches the page to it (`POST /api/open`) and keeps the kernel and the connection. New deck... writes `# <name>` to a new file there (an existing name is refused). Unsaved edits ask first. Hidden files, `*.snapshots` folders and `assets` are not listed.
- Every export is a static copy of the deck as the page shows it now: the code cells as they stand and the outputs of their last run (a cell with `show: none` and no `{output}` box contributes neither code nor output; `show: code` or `output` leaves out the other half). The File backstage's Export page has:
  - PDF and HTML: the slides as drawn, one 16:9 page per slide (the HTML is one self-contained file).
  - Handout PDF (with notes): the PDF with each slide's speaker notes below it, one slide per page.
  - Jupyter notebook (.ipynb): nbformat 4.5, a Python 3 notebook. Per slide a markdown cell with the slide's text, then its code cells with their outputs (stream, images, text, HTML, errors), in slide order.
  - Slide images (.zip): one `slide-001.png` per slide, 1920 x 1080 for `size: fhd` and 3840 x 2160 for `size: 4k`.
  - Markdown + images (.zip): `<deck>.md` (slides separated by `---`, code in fences, speaker notes as a trailing comment) and `images/`, with each image output as a file and each text output as a fenced block.
- Export > PowerPoint (.pptx): 16:9 slides, one per slide, in the final state of every reveal: titles and text (bold, italic, `code`, colour and size spans), bullet lists, shapes (rectangle, rounded, ellipse, callout, line, arrow), images, speaker notes; each code cell as a monospace text box; an image output from the cell's last run as a picture, other outputs as monospace text. When the deck has `template: x.pptx` (a file inside the deck's folder) the file starts from that template's masters, layouts and slide size. Icons, diagrams (mermaid) and the QR code of a live share are pictures the page drew. Opacity is native for pictures (including image outputs) and for filled shapes and placeholder boxes; text boxes, code cells and outputs (PowerPoint draws them as plain text boxes without a panel) and connector lines stay opaque. Items with no native form that the page could not draw (controls, web items, gauges, the terminal, the QR code without a live share) are a labelled rounded rectangle in the theme's panel colour: "Control: <variable>", "Live web view: ...", "Live gauges", "Terminal", "QR code (live during the show)". Layout and place: each slide is written on the template layout the slide view shows for its `layout` value (`default` when the slide names none, through the template's aliases); a template with no layout for the value refuses the export by name, listing the layouts it has, and a deck without a template uses the Blank layout of the presentation written for it. An item without its own `x y w h` is placed where the slide view lays it out (the page measures it on the built slide and posts it as `stage`; an own `x`, `y`, `w` or `h` wins member by member); a picture in the text is placed at its own measured box (`images`), a diagram likewise (`diagram`); a title or body text with a template placeholder takes the placeholder (at its moved place when the slide has `boxes:`), without one it is a text box at its stage place. A slide of the post may carry `title_slot: <name>`, a slot name from the theme JSON: its title (role `title`) then fills the layout's placeholder of that name, at its stage place, in place of the layout's title placeholder, and no other box takes that placeholder; a layout with no placeholder of that name refuses the export ("the layout <L> has no placeholder <name>"). Without `title_slot` nothing changes. A slide of the post may also carry `template: {<member>: [x, y, w, h] | "hidden" | <value>, ...}`, the slide's resolved `template_<layout>` members of the deck. A member named like a picture of the slide's layout in the theme JSON (`pictures`, spaces as `-`) places it: `[x, y, w, h]` in percent of the slide moves and resizes it, `"hidden"` removes it, written into the layout XML of the exported copy; the template file is never changed. A picture the layout shows from its master cannot be moved or removed in the master for one layout, so a layout that posts a place or `"hidden"` for one takes over the master's shapes in the copy (every shape of the master that is not a placeholder, in the master's drawing order beneath the layout's own, with their images) and stops showing the master; layouts that post nothing for it keep the master as it is. A layout draws a picture once for all its slides, so slides of one layout that post different places for it refuse the export by the picture's name; a member that is neither a place nor `"hidden"` is refused likewise. A text piece's style members `<role>_size` (in stage pixels, as a block's `size`), `<role>_color` (`#rrggbb`), `<role>_font` (a font name) and `<role>_bold` (true or false), for the roles `title`, `body`, `left`, `right`, `footer` and `number`, set the size, colour, font and weight of the text of the item with that `role`; an item's own `size` or `color` option wins. Members of other names are ignored. What the slide view does not show (for example a heading on a layout with no title box) is not exported. A live-only item (gauges, terminal) is measured from the slide's static view, where it has no content, so its height is 0 unless it has its own `h`.
- A `{control}`'s variable is set to its `:value:` when the kernel becomes ready (and after a restart), without running its `:runs:` cells.
- Cells in other languages are highlighted by their fence language (`r`, `julia`, `bash`/`sh`/`shell`; python otherwise). `tools/deck.mjs list` also prints `cells` (id and language in deck order), the list `skyde-host run-check` uses; cells of `{include}`d decks are in neither (the page expands includes at load).

## Editing from a script or an assistant

A deck is plain text and the editor reads it live, so a script or an assistant can edit the file while a human edits
in the browser. Ids are the handle: give every item you want to touch an explicit id (`{#id ...}` for a block,
`:id:` for a cell), and address it by (slide index from 0, id). Rects are `x y w h` in percent of the stage. The
attributes are listed in "Cells, outputs, gauges, blocks" and "Attributes on every item" above.

`node tools/deck.mjs` (node >= 18) uses the page's own parser and edit functions, so a script never needs a second parser:

- `node tools/deck.mjs list talk.md` prints `{keys, slides: [{index, title, layout, keys, notes, items: [{id, kind, rect, attrs}]}]}`.
- `node tools/deck.mjs check talk.md` prints warnings (duplicate ids, unknown attribute keys, unknown deck or slide keys, rects outside 0..100,
  outputs of missing cells, skipped steps) and exits 1 when there are any.
- `node tools/deck.mjs edit talk.md setAttrs '[0, "title-box", {"color": "var(--accent1)", "step": "2"}]'` calls an
  `edit.js` function with `(text, ...args)` (`setAttrs setRect setNotes insertBlock addSlide duplicateSlide deleteSlide
  moveSlide setLayout copyItems pasteItems`), writes the file atomically and prints `{ok, changed, ids}` (`ids`: items
  that are new).

While the page is open the host watches the file for the page's document store. A change that is not the page's own save reaches
the page as `file_changed`: with no unsaved edits the page reloads the text in place (same slide, outputs kept, one undo step, so
Cmd+Z brings the previous text back); with unsaved edits a bar offers "Reload theirs" or "Keep mine" (which saves over the
file). Autosave (the Autosave button in the header, on by default, remembered) saves 2 s after the
last edit and never while you are typing in an editor; Cmd+S saves at once.

## Workspace

A workspace is a folder on this Mac, chosen by the user (suggested `~/SkyDE/<name>`), that is a git repository
(branch `main`, no remote; the app never pushes and never resets). Create it from the Open dialog (Workspace > Create) and open
it with `skyde-host <folder>` or the Open dialog (Workspace > Open). Creating it needs git on this Mac and refuses by name
without it.

```
<name>/
  <name>.md           the deck
  README.md           generated once: the layout and how the kernel sees it
  scripts/            helper scripts (a `.gitkeep` keeps the folder in git)
  assets/             media and includes the deck references
  .gitignore          .skyde/outputs.json and .skyde/renders/
  .skyde/workspace.json  {format: 1, id: <uuid>, open: ["<name>.md"], target: {host, path}, kernel: {cwd}}; `open` lists the documents opened at start (may be empty); a manifest that names one file as `deck` is read as `open: [deck]`
  .skyde/comments.json   comments, committed
  .skyde/outputs.json    last outputs of cells, git-ignored (the plain deck's `<deck>.outputs.json`)
  .skyde/renders/<n>.png slide pictures for review (Export > Render slides for review), git-ignored, not mirrored
```

`target` is the folder the kernel runs against on `host` (`local` is this Mac): the connect's working folder, remembered
per workspace and used as the default for a local connect without one (`path` null until a connect chose one). `kernel.cwd` is
`target` (default) or `workspace`. The format also lists the kernel's python and session; this version does not write them. A remote kernel works from the
workspace's mirror on its host (see `docs/PROTOCOL.md`, Workspace mirror).

Make a workspace (File > Make a workspace..., from a plain deck; it asks for the folder, suggested
`~/SkyDE/<deck name>`) copies, with their relative paths:

- the deck and its included decks;
- its template (a `.pptx` or the whole Sphinx folder without `.git`, `node_modules`, `__pycache__`); one outside the
  deck's folder goes to `assets/<its name>` and only the workspace's deck, never the original, gets that `template:`
  value (a clash with a referenced `assets/` name is refused by name);
- every media word of the deck and its includes that names an existing file inside the folder (a percent-encoded name is
  decoded first), and whatever the copied `.css` files load with `url(...)` (relative to the sheet, inside the folder);
- the sidecars, into `.skyde/`.

The old `<deck>.snapshots/` folder (older versions of the app) becomes the first versions, oldest first (named as the
snapshot; one identical to the one before adds none), then the deck as it is is the last version
`Create the workspace from <deck>`. A file name a workspace keeps for itself (`README.md`, `.gitignore`, `.skyde`, `.git`,
the new deck's name) is refused before anything is made, and a failed copy leaves no folder behind. The original stays
where it is; the app remembers the move in `~/.cache/skyde/moved.json` and, when the original is opened again,
offers to open the workspace. The open deck's template trust is granted to the copy (same bytes, same hash).

A plain deck `.md` keeps its sidecars beside it (`<deck>.outputs.json`, `<deck>.comments.json`) and is edited as before.

Versions are commits made by the app (identity `SkyDE <skyde@localhost>`, never signed). Save version (Cmd+Shift+S, or the button in the Versions tab; unsaved edits are written first)
commits everything not git-ignored with the name typed, or the date and time; nothing is committed when nothing changed.
The page makes `Automatic version before presenting` in the background when the show starts and the tree is dirty. The
Versions tab lists the commits in `git log --topo-order`; Open shows the deck of that version read-only; Restore first
commits a dirty tree (`Automatic version before restoring <id8>`), then makes the tree equal to the version by applying the
difference as a patch (files added since are removed, deleted ones return) and commits it as `Restore <id8>: <name>`. Saves
and git operations of one workspace never overlap (one lock in the host).

### Workspace bundle

`<deck>.skydebundle` is how a workspace travels to another Mac: Export > Workspace bundle (.skydebundle) in the page. It is a zip
(stored, not compressed) of:

- `history.bundle`: a `git bundle` of the workspace's `main` branch, the whole history (a dirty tree is committed first as
  `Automatic version before export`).
- `files/<path>`: the git-ignored files the deck needs and git does not carry. Today only `.skyde/outputs.json` (the cells'
  last outputs); slide renders are rebuilt. No large-media list exists yet: media that is committed travels in the history.
- `manifest.json`: `{format: 1, id, open, created (ISO 8601 UTC), contents: {history: "history.bundle", files: [<paths>]}}`;
  `contents` states what the zip holds.

Opening one (File > Open: type the new workspace's folder, then the bundle file and Open bundle, or
`skyde-host file.skydebundle --into <folder>`) creates a NEW workspace: the history is cloned (no remote is kept), the
carried files are put back, and the workspace gets a new `id` (so it never shares a mirror) and an empty `target` (the
sender's folder means nothing here), committed as `Open the bundle as a new workspace`. Trust is not carried: a template that
runs code asks for trust on this Mac like any other. Refused by name, before anything is written: a file that is not a zip, a
zip without a readable manifest, a `format` other than 1, a manifest that does not list its history and files, an entry or
listed file whose path is absolute or climbs out of the folder, and a target folder that is not empty.

## Graph file (`*.graph.json`)

Owned by the graph plugin: `plugins/graph/README.md`.

## Outputs sidecar

`<deck>.outputs.json` next to the deck, written on save: an object `{cellId: [event, ...]}`. Each event is the
`output` event of `docs/PROTOCOL.md` (`ev`, `cell`, `type`, `content`) plus `ts` (ms). Cells without output are
left out. On load they show greyed with a "Last run" badge until the cell runs again. An unreadable sidecar is
ignored with a warning.

## Theme JSON

The slides half calls `load_theme` (`plugins/slides/service/src/themes/`) for the deck's frontmatter:
`template:` (a path relative to the deck, or a URL), optional `template_mode: light|dark` (default: the app's mode, the theme rebuilt when it changes) and
optional `template_python:` (the python that builds a local Sphinx folder; used only when it names a python the app listed or picked for this Mac, else the host's default python; the build runs through `host/run_local`). Kinds: a
`*.pptx` or `*.potx` file; a directory containing `conf.py` (Sphinx); an `http(s)://` URL. Every kind produces the same JSON.
Templates over 50 MB are refused. Template trust: a Sphinx folder runs its `conf.py` and a URL is rendered in a browser, both on this Mac. The service builds them only after the page's prompt ("This deck builds its theme by running code on this Mac: <exact command>. Trust this deck?" Trust / Not now) was answered Trust; until then the deck shows the default theme and a notice, and nothing runs. The answer is kept by the host (`trust.json` in its cache folder, mode 0600) per deck path (resolved), `template:` value and python. A `.pptx` template runs no code and needs no trust. A URL theme reaches public addresses, and private-network addresses (RFC 1918, RFC 6598 shared space, RFC 4193 unique local) only for a host the user allowed: the first time a site is on a private network the page asks "Allow a site on your private network?" and the answer is kept by the host per host name (`private_sites.json` beside `trust.json`); loopback, link-local (cloud metadata included), unspecified, multicast and reserved addresses are refused always, the site's own host included. The host is resolved once and every connection, the browser's too, goes to that checked address; assets that were refused or failed are listed by name in the theme's `assets_dropped`. Trust covers every file of the template folder: any change asks again. Fields:

- `name`, `source: {file, sha256}`, `stage: {w, h}` (w is 1920; h follows the slide ratio).
- `tokens`: CSS custom properties: `--dk1 --lt1 --dk2 --lt2 --accent1 ... --accent6 --hlink`, `--font-head`,
  `--font-body` (of the first master's theme), `--bg`, `--fg` (those of the layout `default` maps to, below).
  Colours are `#RRGGBB`; values that fail validation are dropped. The app also derives
  `--accent` (from `--accent1`), `--accent-2`, and surface, border and muted shades from `--fg` and `--bg`.
- `master`: `{background, boxes}` of the first master; `background` is an SVG string.
- `layouts`: `{layoutName: {type, background, boxes, slots, pictures, tokens}}`, the layouts of every master in order (a name
  several share keeps the last). Each is drawn over its own master; its `tokens` are its `--bg` (its own
  background colour, else its master's) and `--fg`: the text colour of its master's colour map when it reads on
  `--bg` (WCAG contrast 4.5:1), else its body or title box colour that does, else the most readable of
  `dk1 lt1 dk2 lt2`. They are set on its slides when they differ from the theme's, unless the slide has a `text`
  key. `type` is `title`, `titleOnly`, `obj`, `twoObj`, `secHead`, `other` or the template's own.
- Slots (`.pptx` and `.potx` templates only; a web or Sphinx theme has no `slots` key): `[{name, x, y, w, h, font,
  size, color, align, valign, bold}]`, every text placeholder of the layout (type title, `ctrTitle`, `subTitle`,
  body or object; not picture, date, footer or number) in the layout's own order, `name` the shape's name in
  the template (`Slide Title`), the rest as for a box and read the same way. A layout with none has `[]`. A deck's
  `title_slot: <name>` (below, in the export) names one.
- Pictures (`.pptx` and `.potx` templates only; a web or Sphinx theme has no `pictures` key): `[{name, x, y, w, h,
  href, ratio}]`, the top-level pictures of the layout's artwork the page can place as pieces: first those of the
  layout's master (none when the layout hides the master's shapes, `showMasterSp="0"`), then the layout's own, in
  drawing order. `name` is the shape's name in the template with spaces written `-` (`IMG_Corp_Logo`,
  `Right-Parallelogram`), the member name of a deck's `template_<layout>` key; x y w h are percent of the stage;
  `href` the image as a `data:` URI; `ratio` the drawn width over height; `crop`
  (`[left, top, right, bottom]`, fractions of the picture) is present only for a cropped picture. They are not
  drawn into `background`. A picture inside a group, a rotated or flipped picture and a picture placeholder stay
  in `background`; the master's own `master.background` keeps all its pictures. A layout with none has `[]`.
- Boxes: `{role: {x, y, w, h, font, size, color, align, valign, bold}}`; x y w h in percent of the stage, `size` in
  stage pixels, `align` l/c/r, `valign` t/m/b, `font` is `head`, `body` or a family name. Roles: `title`,
  `subtitle`, `body`, `body2`, `pic`, `footer`, `slide_number`, `date`.
  A page number that a template draws as a plain text box holding a `slidenum` field (instead of a `sldNum`
  placeholder) is the `slide_number` box of its master and, when the layout shows the master's art, of each
  layout: the shape's place, its paragraph's alignment, and the field's size, colour and face. The slide draws
  its number in that box, the deck's `page_numbers` key deciding whether it shows. A layout that has no footer
  box gets one from the theme: a one-line strip (12 pt, the layout's `--fg` at 60 % over its `--bg`) as wide as,
  and left-aligned with, its body box (its title box, else 5 % from the left), ending just above the lowest
  band of artwork. That band is the highest top among the master's and layout's shapes that start in the lower
  half of the slide and reach its bottom 15 %; with none, the strip ends 3 % above the bottom edge.
  A picture the template crops (`a:srcRect`) is drawn cropped, the window stretched to its frame.
- `aliases`: `{title, default, two-cols, code, section}` to a layout name. `title` picks a layout of type
  `title`, `default` type `obj`, `two-cols` type `twoObj`, `code` type `titleOnly`, `section` type `secHead`;
  each falls back to the first layout with a title. A template with no title placeholder at all maps `default`,
  `two-cols` and `code` to its first layout with a content placeholder; anything left takes its first layout.

Web themes (Sphinx folder or URL) add the optional tokens `--font-code`, `--code-bg`, `--hl-keyword`,
`--hl-string`, `--hl-number`, `--hl-comment`, `--hl-func`, `--hl-type`, `--header-bg`, `--header-fg`, and
`assets: {base, logo, fonts: [{family, weight, style, file}]}`; the files are requested as `base + file` (see
`theme_asset` in `docs/PROTOCOL.md`). `source` is `{kind: "web", spec, mode, conf, sampled}`: `conf` holds the literal
values found in `conf.py` (read with `ast`, never executed), `sampled` the selector that matched each role.

### Native block (web themes)

Web themes also carry `native`: the compiled site's own CSS and markup, so slides can look like the docs.

- `css`: the file name (`native.css`, served as `assets.base + css`). It holds every stylesheet the page uses,
  read through CSSOM (`@import` inlined; opaque or cross-origin sheets read as text), with each selector scoped:
  `html`, `:root` and `body` forms (with their attribute and class suffixes) become `.docs-native`, everything
  else is prefixed `.docs-native `. `@media`, `@supports`, `@layer`, `@keyframes` and `@font-face` are kept. Every
  `url()` is downloaded (woff2, woff, svg, png, jpg, gif, webp) and rewritten to `/plugins/slides/api/theme_asset/<hash>/<file>`; `data:`
  URIs stay; anything that cannot be downloaded is dropped, so no remote URL is left (CSP unchanged).
- `header`, `footer`: static HTML snapshots of the first non-empty header and footer (scripts, iframes, forms,
  inputs, buttons, search, `on*` attributes, `<a href>`, ids and comments removed; `img` sources point into the
  cache), or null.
- `article`: the ancestor chain from `<body>` down to the main article element, `[{tag, class, attrs}]`.
- `html_attrs`, `body_class`: the `<html>` attributes (`data-theme`, `data-mode`, class, ...) and the `<body>` class
  to put on the `.docs-native` root.
- `sidebar`: the classes of the docs' left navigation (`container`, `nav`, `ul`, `li`, `a`, `current_li`,
  `current_a`, `nested_ul`), or null.
- `stats`: `{bytes, rules, assets}` of `native.css`. A failed extraction leaves `native` out and sets
  `native_error`; the token theme still works.

A local Sphinx folder without `_build/html` is not built in full. The importer builds a synthetic minimal project
in the cache: `conf.py`, the `html_static_path`, `templates_path`, `html_logo` and `html_favicon` files it references,
one index (headings, link, lists, table, inline code, a highlighted code block, note and warning, a toctree) and two
one-line stub pages. If that build fails it retries once with only the look-affecting extensions from `conf.py`
(`sphinx_design`, `sphinx_copybutton`, `sphinx_togglebutton`, `sphinx_book_theme`, `pydata_sphinx_theme`, `furo`,
`myst_parser`, `sphinx_inline_tabs`); `source.dropped_extensions` lists the ones dropped.

### Native layouts (frontend)

When the theme has `native`, every slide is a `.slide.nat` holding a `.docs-native` root (the `html_attrs` and `body_class`
go on it; `native.css` is loaded inline with its `url()`s carrying the page token). The slide's content sits inside the
`article` chain, after the header snapshot (as on the real page, so its padding and widths apply). Placed items
(`x y w h`) stay positioned on the slide itself. The slide is laid out at about 1440 px wide (CSS `zoom`, as the docs
are designed for a browser window). Layouts: `docs` (a sidebar listing the deck's slide titles in the docs' own nav
classes, the current one marked `active` and `aria-current`), `title` (centred), `two-cols`, `code`, anything else is
`default`. The footer snapshot is shown with `template_footer: true` in the deck or slide frontmatter; the header snapshot, shown by default, is switched off with `template_header: false` (its links, search and buttons are removed, so on some sites it is an empty bar). Without `native`
(or with `native_error`) the token theme applies as before.

### Web importer

`plugins/slides/service/src/themes/web.rs` has the open page load the site in a hidden, sandboxed frame on the web
proxy's origin (`host.web.open`, the page request `sample`), in the requested mode (`data-theme`/`data-mode` on
`<html>` or `<body>` where the site uses them, and the frame's `color-scheme` for `prefers-color-scheme`, which
WebKit, the app's engine, follows and Chrome does not), and reads
computed styles; elements that are missing fall back to the body values. Selectors, first match wins:

| role | selectors |
|---|---|
| body | `body` (`--bg`, `--fg`, `--font-body`) |
| article | `article.bd-article`, `main`, `[role=main]`, `div.document`, `article`, `.body` |
| h1, h2 | the same prefixes + `h1` / `h2` (`--font-head`) |
| link | `article a.reference`, `main a`, `article a`, `a` (`--accent1`) |
| header | `.bd-header`, `header.header`, `.wy-nav-top`, `header`, `nav.navbar`, `.navbar` (`--header-*`, `--accent2`) |
| code, pre | `article p code`, `code.literal`, `code`; `.highlight pre`, `pre` (`--font-code`, `--code-bg`) |
| tokens | `.highlight .k/.kn/.kd`, `.s/.s2/.s1`, `.mi/.m/.mf`, `.c/.c1/.cm`, `.nf`, `.nc` |
| logo | `.navbar-brand img`, `.bd-header img`, `header img`, `.logo img`, `img.logo`, first `img` |

Colours are composited over their ancestors' backgrounds and normalised to `#RRGGBB`. `--accent2` is the header
background when it differs from the page background, else the h1 colour, else `--accent1` rotated 30 degrees;
`--accent3..6` are `--accent1` rotated by 72, 144, 216 and 288 degrees; `--dk1/--lt1` are the darker and lighter of
`--bg`/`--fg`, `--dk2/--lt2` blend them 20% / 10% toward the other. The five layouts (`title`, `default`, `two-cols`,
`code`, `section`) are generated: the background is `--bg` with a 7% header band (the header colour, else
`--accent1`); `title` is a full brand band and `section` a band over the top 45%. The site's logo is the `logo` box
(`boxes.logo`, percent of the stage, at the left of the band) of `default`, `two-cols` and `code`, painted into no
background: the page draws `assets.logo` there as the `logo` piece, which Edit template moves, resizes and hides. A
site-flow slide whose site header has no picture draws it at the layout's `logo` box too.
A local Sphinx folder is built (`python -m sphinx -b html -q`, 180 s limit) from a COPY in the cache unless
`_build/html/index.html` already exists; the source tree is never written. Chrome and Sphinx are needed only when
a theme is imported, never to present.

Cache: `~/.cache/skyde/themes/<sha1 of spec + mode + (URL | source mtime)>/` holds `theme.json`, the logo
and the fonts. A cached theme is reused as is, and a web address theme records `source.site_stamp` (a hash of the page, the
stylesheets it links and the logo file as fetched) and `source.logo_url`. The `theme` reply carries `cached: true` when the cache answered (false after a build). After a cached
load the page asks the `theme_check` call, in the background, whether the site's stamp changed: if it did, the service builds the theme
afresh and answers `{changed: true, theme}` (the page applies it and says "Template updated from <host>"); an
unchanged site answers `{changed: false}`, and one that cannot be read (offline, an error answer, a private
host the user did not allow) keeps the cached theme with `offline` naming why. A theme takes the logo and every
sampled element that is drawn in its mode (a site's hidden light or dark variant is skipped). Design > Rebuild template asks the `theme` call for `rebuild: true`,
which builds afresh and replaces the folder only when the build succeeds (a failed one leaves the cached theme in use).

## Adding a template's fonts

Fonts are served from `frontend/vendor/fonts/`; nothing loads from the network. For a template that names other
fonts, add its `@fontsource/<name>` package to `tools/vendor/package.json`, list it in `tools/vendor/build.mjs`,
and run `make vendor`. That copies the latin woff2 files, regenerates `fonts.css` and appends the licence to
`LICENSES.txt`.

### Mermaid style
A diagram is drawn with Mermaid's base theme from the slide's tokens: transparent background, panel/accent-tint nodes, accent borders and arrows, `--fg` text, the theme's body font, corner radius from the theme. It fills its box (`fit=contain`, aspect kept, centred). Layers, most specific last: theme, the deck key `mermaid: look=handDrawn curve=step` (one line of the attributes below), attributes on the `::: block` that holds the diagram.
`look` classic|handDrawn (diagram types without a hand-drawn look stay classic), `curve` basis|linear|step (flowcharts), `palette` mono|accents (nodes and subgraphs cycle `--accent1`..`--accent6`), `radius` px, `line` px, `font` family, `fit` contain|natural. Right-click a diagram box, Diagram style…, edits them with a preview; "Use as deck default" writes the deck key, "Reset to theme" clears both.
