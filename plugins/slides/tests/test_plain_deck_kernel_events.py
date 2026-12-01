"""A plain deck has no workspace: the kernel-folder events must not break the page."""

from helpers import VIEW, open_rig_page


def test_kernel_folder_events_on_a_plain_deck_raise_no_page_error(browser, rig):
    rig.set_deck("# One\n")
    page = browser.new_page(**VIEW)
    page.errors = []
    page.on("pageerror", lambda e: page.errors.append(str(e)))
    open_rig_page(page, rig)
    for event in (
        {"ev": "kernel_cwd", "cwd": "workspace"},
        {"ev": "error", "msg": "needs a workspace", "op": "set_kernel_cwd"},
    ):
        rig.broadcast(event)
    page.wait_for_function("document.querySelector('#toast')?.textContent.includes('needs')")
    assert page.errors == []
    page.close()
