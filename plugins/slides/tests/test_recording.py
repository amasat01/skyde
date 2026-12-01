"""Recording a presentation."""

import os
import re

PRES = "document.querySelector('.deck-root').classList.contains('presenting')"


STUB = (
    "navigator.mediaDevices.getDisplayMedia = async () => { const c = "
    "document.createElement('canvas'); c.width = 64; c.height = 64; const g = c.getContext('2d'); "
    "setInterval(() => { g.fillStyle = '#' + Math.floor(Math.random() * "
    "0xffffff).toString(16).padStart(6, '0'); g.fillRect(0, 0, 64, 64); }, 50); return "
    "c.captureStream(20); }; navigator.mediaDevices.getUserMedia = async () => { throw new "
    "DOMException('no mic', 'NotAllowedError'); }; 0"
)


def start(open_deck):
    p = open_deck("# One\n\ntext\n")
    p.keyboard.press("F5")
    p.wait_for_function(PRES)
    return p


def test_record_shows_a_dot_and_downloads_a_webm(open_deck):
    p = start(open_deck)
    p.evaluate(STUB)
    # observe the recorder's own data events (it emits a chunk per second of recording): a download
    # before one would be empty
    p.evaluate(
        (
            "window.__chunk = 0; const st = MediaRecorder.prototype.start; "
            "MediaRecorder.prototype.start = function (...a) { "
            "this.addEventListener('dataavailable', (e) => { window.__chunk += e.data.size; }); "
            "return st.apply(this, a); }; 0"
        )
    )
    p.evaluate("document.querySelector('[data-act=record]').click()")
    p.wait_for_function("document.querySelector('.deck-root').classList.contains('recording')")
    assert (
        p.evaluate(
            "getComputedStyle(document.querySelector('.deck-root'), '::after').backgroundColor"
        )
        == "rgb(229, 34, 42)"
    )
    p.wait_for_function("window.__chunk > 0")
    with p.expect_download() as d:
        p.evaluate("document.querySelector('[data-act=record]').click()")
    assert re.fullmatch(r".+-\d{4}-\d\d-\d\d\.webm", d.value.suggested_filename)
    assert not p.evaluate("document.querySelector('.deck-root').classList.contains('recording')")

    assert os.path.getsize(d.value.path()) > 500


def test_denied_permission_says_so_and_nothing_records(open_deck):
    p = start(open_deck)
    p.evaluate(
        (
            "navigator.mediaDevices.getDisplayMedia = async () => { throw new DOMException('no', "
            "'NotAllowedError'); }; 0"
        )
    )
    p.evaluate("document.querySelector('[data-act=record]').click()")
    p.wait_for_function("document.getElementById('toast')?.textContent.includes('denied')")
    assert not p.evaluate("document.querySelector('.deck-root').classList.contains('recording')")
