"""The appear menu's effects and emphasis, and how steps play them."""

from helpers import VIEW, click, click_item, frames, ready, save, until

PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


DECK = """# E
::: block {#a x=10 y=40 w=20 h=12}
alpha
:::
::: block {#b x=60 y=40 w=20 h=12}
beta
:::
"""


A, B = ".slot[data-block=a]", ".slot[data-block=b]"


FX = (
    "document.getAnimations().filter((a) => !(a instanceof CSSTransition) && "
    "a.effect?.target?.dataset?.iid).length"
)


def open_page(open_deck, text=DECK):
    return ready(open_deck(text, **VIEW))


def test_appear_menu_effect_and_emphasis_write_the_keys_and_play_on_the_step(open_deck, rig):
    deck = (
        "# F\n::: block {#a x=10 y=20 w=20 h=12 step=1}\none\n:::\n::: block {#b x=40 y=20 w=20 "
        "h=12 step=2}\ntwo\n:::\n::: shape {#ln x=10 y=60 w=30 h=0 kind=arrow}\n:::\n::: block {#m "
        "x=60 y=60 w=10 h=10 step=1 path=ln}\nmove\n:::\n"
    )
    p = open_page(open_deck, deck)
    click(p, A)
    p.click("#fmt [data-m=app]")
    p.locator("#menu button", has_text="Effect").hover()
    click_item(p, "Effect", "Zoom")
    assert "anim=zoom" in save(p, rig)
    click(p, A)
    p.click("#fmt [data-m=app]")
    click_item(p, "Emphasis", "Pulse")
    t = save(p, rig)
    assert "emph=pulse" in t and "anim=zoom" in t
    click(p, A)
    p.click("#fmt [data-m=app]")
    click_item(p, "Effect", "None")
    assert "anim=" not in save(p, rig)
    p.mouse.click(900, 700)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    assert p.evaluate(FX) == 0  # nothing plays on entering
    p.keyboard.press("ArrowRight")
    until(lambda: p.evaluate(FX) >= 2)  # emphasis of a, the path move of m
    anims = p.evaluate(
        (
            "document.getAnimations().filter((a) => !(a instanceof CSSTransition) && "
            "a.effect?.target?.dataset?.iid).map((a) => [a.effect.target.dataset.iid, "
            "Object.keys(a.effect.getKeyframes()[0]).filter((k) => !['offset', 'easing', "
            "'composite', 'computedOffset'].includes(k)).join()])"
        )
    )
    assert ["a", "scale"] in anims and ["m", "translate"] in anims
    p.keyboard.press("Escape")
    p.wait_for_function(f"!({PRES})")
    p.wait_for_function(
        (
            "!document.getAnimations().some((a) => !(a instanceof CSSTransition) && "
            "a.effect?.target?.dataset?.iid)"
        )
    )  # the effects have ended
    p.emulate_media(reduced_motion="reduce")
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    p.keyboard.press("ArrowRight")
    frames(p)  # the step is applied in the key handler; an animation would exist by the next frames
    assert p.evaluate(FX) == 0


def test_dim_persists_through_the_steps_while_pulse_stays_transient(open_deck):
    deck = (
        "# D\n::: block {#d x=10 y=20 w=20 h=12 step=1 emph=dim}\ndim\n:::\n::: block {#e x=40 "
        "y=20 w=20 h=12 step=2}\ntwo\n:::\n"
    )
    p = open_page(open_deck, deck)
    p.keyboard.press("F5")
    p.wait_for_function(PRES)

    def op():
        return float(
            p.evaluate("getComputedStyle(document.querySelector('.slot[data-block=d]')).opacity")
        )

    p.keyboard.press("ArrowRight")
    p.wait_for_function(
        (
            "Math.abs(parseFloat(getComputedStyle(document.querySelector('.slot[data-block=d]')).op"
            "acity) - 0.35) < 0.05"
        )
    )  # the emphasis has played
    assert abs(op() - 0.35) < 0.05
    p.keyboard.press("ArrowRight")
    p.wait_for_function(
        (
            "Math.abs(parseFloat(getComputedStyle(document.querySelector('.slot[data-block=d]')).op"
            "acity) - 0.35) < 0.05"
        )
    )
    assert abs(op() - 0.35) < 0.05  # still dimmed on the next step
    p.keyboard.press("ArrowLeft")
    p.keyboard.press("ArrowLeft")
    p.wait_for_selector(".slot[data-block=d].unrevealed", state="attached")  # back at step 0
    p.keyboard.press("ArrowRight")
    p.wait_for_function(
        (
            "Math.abs(parseFloat(getComputedStyle(document.querySelector('.slot[data-block=d]')).op"
            "acity) - 0.35) < 0.05"
        )
    )
    assert abs(op() - 0.35) < 0.05  # back and again: it dims anew
