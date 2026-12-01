"""A window the page opens runs under the same test rig as the pages the tests create."""

from helpers import VIEW, ready


def test_a_popup_waits_on_a_predicate_that_becomes_true_later_under_the_page_csp(open_deck):
    p = ready(open_deck("# One\n", **VIEW))
    with p.context.expect_page() as info:
        p.evaluate("window.open(location.href)")
    popup = info.value
    popup.wait_for_selector(".slide")
    popup.evaluate("setTimeout(() => { window.later = true; }, 300)")
    assert popup.wait_for_function("window.later === true") is True
