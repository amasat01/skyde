"""The slide background panel: colour, image, fit and its one-undo-step edits."""

import base64

from helpers import EDITOR_DECK, PNG, VIEW, css, ready, save, settle


def open_page(open_deck, text=EDITOR_DECK):
    return ready(open_deck(text, **VIEW))


def empty_click(p):
    p.mouse.click(
        *p.evaluate(
            (
                "(() => { const r = document.querySelector('#stage').getBoundingClientRect(); "
                "return [r.x + r.width * 0.5, r.y + r.height * 0.9]; })()"
            )
        )
    )


def test_slide_keys_draw_colour_gradient_image_and_text_tokens(open_deck):
    t = (
        "---\nbackground: #102030\ntext: light\n---\n# A\n\n---\nbackground: "
        "linear-gradient(90deg, #ff0000, #0000ff)\ntext: dark\n---\n# B\n\n---\nbackground: "
        "pic.png\nbackground-size: contain\n---\n# C\n\n---\n# D\n"
    )
    p = open_page(open_deck, t)
    assert (
        css(p, ".slide", "backgroundColor") == "rgb(16, 32, 48)"
        and css(p, ".slide h1", "color") == "rgb(246, 246, 246)"
        and p.get_attribute(".slide", "data-bg") is not None
    )
    p.click("#thumbs .th:nth-child(2)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '2/4'")
    p.wait_for_function(
        "document.querySelector('.slide')?.style.background.includes('linear-gradient')"
    )
    assert css(p, ".slide h1", "color") == "rgb(22, 22, 22)"
    p.click("#thumbs .th:nth-child(3)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '3/4'")
    p.wait_for_function(
        "document.querySelector('.slide')?.style.backgroundImage.includes('/files/pic.png')"
    )
    assert "contain" in p.evaluate(
        "document.querySelector('.slide').style.backgroundSize"
    ) or "contain" in p.evaluate("document.querySelector('.slide').getAttribute('style')")
    p.click("#thumbs .th:nth-child(4)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '4/4'")
    assert p.get_attribute(".slide", "data-bg") is None  # no key: the theme's look
    p.click("#thumbs .th:nth-child(1)")
    p.wait_for_function("document.querySelector('#pos')?.textContent === '1/4'")
    settle(p)
    p.keyboard.press("f")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('presenting')")
    assert (
        css(p, "#stage .slide", "backgroundColor") == "rgb(16, 32, 48)" and p.errors == []
    )  # presenting too


def test_panel_solid_gradient_image_text_reset_all_and_undo(open_deck, rig):
    p = open_page(open_deck)
    assert p.is_hidden("#fmt-text")  # the pane is open, with nothing selected to format
    empty_click(p)
    p.wait_for_selector("#fmt", state="visible")
    assert p.is_visible("#fmt-bg") and p.is_hidden("#fmt-arr") and p.is_hidden("#fmt-text")
    p.click("#fmt-bg")
    assert (
        p.locator("#fmt-tabs button").count() == 3 and p.inner_text("#fmt-auto") == "Reset to theme"
    )
    assert p.is_visible("#fmt-tabs [data-t=img]")
    p.click("#fmt-panel .sw[title='Red']")
    assert (
        save(p, rig).startswith("---\nbackground: #ff0000\n---\n# A")
        and css(p, ".slide", "backgroundColor") == "rgb(255, 0, 0)"
        and p.is_visible("#fmt-panel")
    )
    p.click("#fmt-tabs [data-t=grad]")
    p.click("#fmt-panel .sw[title='Red']")
    p.click("#fmt-panel .sw[title='Blue']")
    p.select_option("#gr-ang", "135")
    p.click("#gr-ok")
    assert "background: linear-gradient(135deg, #ff0000, #0070c0)\n" in save(p, rig)
    p.click("#fmt-tabs [data-t=img]")
    assert p.is_visible("#bg-path") and p.is_hidden("#fmt-theme")
    p.set_input_files(
        "#bg-file", {"name": "sky.png", "mimeType": "image/png", "buffer": base64.b64decode(PNG)}
    )
    p.wait_for_function(
        "document.querySelector('.slide')?.style.backgroundImage.includes('sky.png')"
    )
    assert (
        "background: assets/sky.png\n" in save(p, rig)
        and "/files/assets/sky.png"
        in p.evaluate("document.querySelector('.slide').style.backgroundImage")
        and p.input_value("#bg-path") == "assets/sky.png"
    )
    p.select_option("#bg-size", "contain")
    p.click("[data-tx=dark]")
    t = save(p, rig)
    assert (
        "background-size: contain\n" in t
        and "text: dark\n" in t
        and css(p, ".slide h1", "color") == "rgb(22, 22, 22)"
    )
    p.fill("#bg-path", "other.jpg")
    p.press("#bg-path", "Enter")
    assert "background: other.jpg\n" in save(p, rig)
    p.click("#bg-all")
    t = save(p, rig)
    assert t.count("background: other.jpg") == 3 and t.count("text: dark") == 3
    p.evaluate("document.activeElement.blur()")
    p.keyboard.press("ControlOrMeta+z")
    assert save(p, rig).count("background: other.jpg") == 1  # one step
    p.click("#bg-reset")
    t = save(p, rig)
    assert t.split("---\n# B")[0].count("background") == 0 and "text: dark" not in t.split("# B")[0]
    p.keyboard.press("ControlOrMeta+z")
    assert "background: other.jpg" in save(p, rig) and p.errors == []


def test_a_deck_template_background_sits_behind_every_slide_but_a_slides_own_wins(open_deck):
    t = (
        "---\ntemplate_background: #102030\n---\n# A\n\n---\n# B\n\n---\nbackground: #405060\n"
        "---\n# C\n\n---\ntemplate_background: false\n---\n# D\n"
    )
    p = open_page(open_deck, t)
    seen = []
    for n in (1, 2, 3, 4):
        p.click(f"#thumbs .th:nth-child({n})")
        p.wait_for_function(f"document.querySelector('#pos')?.textContent === '{n}/4'")
        seen.append(
            p.get_attribute(".slide", "data-bg") is not None and css(p, ".slide", "backgroundColor")
        )
    assert seen == ["rgb(16, 32, 48)", "rgb(16, 32, 48)", "rgb(64, 80, 96)", False]
    assert p.errors == []


def test_slide_panel_menu_opens_the_background_panel_and_a_drop_sets_the_image(open_deck, rig):
    p = open_page(open_deck)
    p.click("#thumbs .th:nth-child(1)", button="right")
    p.click("#menu button:has-text('Format background')")
    assert p.is_visible("#fmt-panel") and p.inner_text("#fmt-auto") == "Reset to theme"
    p.click("#fmt-tabs [data-t=img]")
    p.evaluate(
        """async (b64) => { const f = new File([Uint8Array.from(atob(b64), (c) =>
              c.charCodeAt(0))], 'drop.png', { type: 'image/png' }), dt = new DataTransfer();
              dt.items.add(f);
      document.querySelector('#fmt-panel').dispatchEvent(new DragEvent('drop', { dataTransfer: dt,
        bubbles: true, cancelable: true })); }""",
        PNG,
    )
    p.wait_for_function(
        "document.querySelector('.slide')?.style.backgroundImage.includes('drop.png')"
    )
    assert "background: assets/drop.png\n" in save(p, rig) and p.errors == []


def test_a_cells_html_table_takes_the_themes_header_and_row_lines(open_deck):
    p = open_page(open_deck, "---\ntitle: x\n---\n# A\n")
    p.evaluate(
        """() => {
          const out = document.createElement('div');
          out.className = 'out';
          out.innerHTML = '<table><thead><tr><th>h</th></tr></thead>' +
            '<tbody><tr><td>c</td></tr></tbody></table>';
          document.querySelector('#stage .slide').append(out);
        }"""
    )
    header = css(p, "#stage .slide .out th", "borderBottomWidth")
    cell = css(p, "#stage .slide .out td", "borderBottomWidth")
    assert (header, cell) == ("2px", "1px") and p.errors == []
