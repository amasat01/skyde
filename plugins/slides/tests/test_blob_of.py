"""blobOf reads data: URLs in the page without fetch(), which the page's real CSP refuses."""

import pytest
from helpers import VIEW, ready

PNG_1X1 = (
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH"
    "/q842iQAAAABJRU5ErkJggg=="
)
CASES = {
    "base64 png": (f"data:image/png;base64,{PNG_1X1}", "image/png", 70),
    "percent-encoded svg with a charset": (
        "data:image/svg+xml;charset=utf-8,"
        "%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%2F%3E",
        "image/svg+xml;charset=utf-8",
        len('<svg xmlns="http://www.w3.org/2000/svg"/>'),
    ),
    "base64 text with a charset": (
        "data:text/plain;charset=US-ASCII;base64,aGVsbG8=",
        "text/plain;charset=us-ascii",  # a Blob lowercases its type
        5,
    ),
}


@pytest.mark.parametrize("name", CASES)
def test_blob_of_decodes_every_form_of_data_url_without_the_network(open_deck, name):
    url, media_type, size = CASES[name]
    p = ready(open_deck("# T\n", **VIEW))
    got = p.evaluate(
        "async (u) => { const m = await import('/plugins/slides/page/deckblob.js');"
        " const b = await m.blobOf(u); return [b.type, b.size]; }",
        url,
    )
    assert got == [media_type, size]
