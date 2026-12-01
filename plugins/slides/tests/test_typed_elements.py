"""The element types that `$()` promises match the page's markup.

The host's `$` is typed by TypedElements in frontend/state.js, the deck's by DeckElements in
plugins/slides/page/deckstate.js.

The type checker trusts the typedef, so a stale entry would type an element wrongly with no error.
The oracle is the markup itself, read with the standard HTML parser: index.html and the deck's parts
(the `PARTS` template string of plugins/slides/page/deckparts.js).
"""

import re
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
FRONTEND = ROOT / "frontend"
SLIDES_PAGE = ROOT / "plugins" / "slides" / "page"

# The DOM interface each typed tag has (the HTML standard's element-to-interface table).
INTERFACE_OF_TAG = {
    "button": "HTMLButtonElement",
    "dialog": "HTMLDialogElement",
    "form": "HTMLFormElement",
    "input": "HTMLInputElement",
    "select": "HTMLSelectElement",
    "textarea": "HTMLTextAreaElement",
}
FMT_POS_PREFIX = "fmt-pos-"  # typed by one template entry instead of one line per id


class _IdTags(HTMLParser):
    """Collects {id: tag} for every element of the page that has an id."""

    def __init__(self):
        super().__init__()
        self.tags = {}

    def handle_starttag(self, tag, attrs):
        element_id = dict(attrs).get("id")
        if element_id:
            self.tags[element_id] = tag


def deck_parts():
    """Return the deck's markup: the `PARTS` template string of the slides page's deckparts.js."""
    source = (SLIDES_PAGE / "deckparts.js").read_text(encoding="utf-8")
    found = re.search(r"const PARTS = `(.*?)`;", source, re.S)
    assert found, "deckparts.js: the PARTS template string was not found where this test reads it"
    return found.group(1)


def page_tags():
    """Return {id: tag} for index.html and the deck's parts."""
    parser = _IdTags()
    parser.feed((FRONTEND / "index.html").read_text(encoding="utf-8"))
    parser.feed(deck_parts())
    return parser.tags


def typedef_entries(module, name):
    """Return {id: interface} from the element typedef `name` in the page module file `module`."""
    source = module.read_text(encoding="utf-8")
    block = re.search(r"@typedef \{\{\n(.*?)\n \* \}.*?\} " + name + r"\n", source, re.S)
    assert block, f"{module}: the {name} typedef was not found where this test reads it"
    return dict(re.findall(r'^ \*   "([^"]+)": (\w+);$', block.group(1), re.M))


def typed_entries():
    """Return {id: interface} of both typedefs; an id is typed by one of them only."""
    host = typedef_entries(FRONTEND / "state.js", "TypedElements")
    deck = typedef_entries(SLIDES_PAGE / "deckstate.js", "DeckElements")
    assert not host.keys() & deck.keys(), f"typed by both: {sorted(host.keys() & deck.keys())}"
    return host | deck


def test_every_typed_id_is_an_element_of_that_type_in_index_html():
    tags = page_tags()
    wrong = {
        element_id: (interface, tags.get(element_id))
        for element_id, interface in typed_entries().items()
        if INTERFACE_OF_TAG.get(tags.get(element_id, "")) != interface
    }
    assert not wrong, f"typedef entry vs index.html tag: {wrong}"


def test_every_typed_kind_of_element_in_index_html_is_in_the_typedef():
    typed = typed_entries()
    missing = sorted(
        element_id
        for element_id, tag in page_tags().items()
        if tag in INTERFACE_OF_TAG
        and element_id not in typed
        and not element_id.startswith(FMT_POS_PREFIX)
    )
    assert not missing, f"index.html elements the typedef does not type: {missing}"


def test_the_fmt_pos_fields_are_inputs():
    tags = page_tags()
    fields = {i: t for i, t in tags.items() if i.startswith(FMT_POS_PREFIX)}
    assert fields and set(fields.values()) == {"input"}, fields
