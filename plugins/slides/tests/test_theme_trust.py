"""A deck's code-running theme is built only after the user trusts it.

The service asks the host for the trust (the host keeps it, see tests/host/test_plugin_host_api);
these tests answer as the host and pin what the service asks and builds. The interpreter of a
build is the one the deck names when the host lists it, else "" (the host's default).
"""

import os

import pytest
from halfproc import HalfError


@pytest.fixture
def served(half, tmp_path):
    """The half on the real path of `tmp_path`, which the host's trust requests name."""
    half.use_workspace(tmp_path.resolve())
    return half


def project(tmp_path, python="marker.sh"):
    """A deck whose Sphinx template names `python`, and a marker that shows if anything ran."""
    (tmp_path / "theme").mkdir()
    (tmp_path / "theme" / "conf.py").write_text('open("conf-ran", "w").write("x")\nproject = "P"\n')
    (tmp_path / "marker.sh").write_text(f'#!/bin/sh\necho "$@" > "{tmp_path}/marker-ran"\nexit 1\n')
    os.chmod(tmp_path / "marker.sh", 0o755)
    (tmp_path / "talk.md").write_text(
        f"---\ntemplate: theme\ntemplate_python: {tmp_path}/{python}\n---\n# Hi\n"
    )
    return {"path": "talk.md", "template": "theme", "python": str(tmp_path / python)}


def trusted_key(tmp_path, python=""):
    """The host-side confirmation of the project's template with `python` ("": the default)."""
    deck = str(tmp_path.resolve() / "talk.md")
    return (deck, "theme", python, str(tmp_path.resolve() / "theme"))


def test_an_untrusted_template_runs_nothing_and_says_so(tmp_path, served):
    reply = served.call("slides/theme", project(tmp_path))
    ask = reply["theme_untrusted"]
    assert reply["theme"] is None and ask["template"] == "theme" and "sphinx" in ask["command"]
    assert str(tmp_path / "marker.sh") not in ask["command"]  # the deck's own python is ignored
    assert not (tmp_path / "marker-ran").exists() and not (tmp_path / "conf-ran").exists()
    check = [p for m, p in served.stub.requests if m == "host/trust_check"]
    assert check == [
        {
            "deck": str(tmp_path.resolve() / "talk.md"),
            "template": "theme",
            "python": "",
            "root": str(tmp_path.resolve() / "theme"),
        }
    ]  # the host hashes this folder


def test_a_trust_grant_names_the_deck_template_python_and_folder_and_unlocks_the_build(
    tmp_path, served
):
    asked = project(tmp_path)
    assert served.call("slides/trust", asked) == {"ok": True}
    assert served.stub.trusted == {trusted_key(tmp_path)}
    reply = served.call("slides/theme", asked)
    assert "theme_untrusted" not in reply  # the build is attempted
    assert not (tmp_path / "marker-ran").exists()  # the unknown python is dropped


def test_a_python_the_app_listed_is_honoured_and_shown(tmp_path, served):
    asked = project(tmp_path)
    served.stub.pythons.append(asked["python"])
    ask = served.call("slides/theme", asked)["theme_untrusted"]
    assert asked["python"] in ask["command"] and ask["python"] == asked["python"]
    served.call("slides/trust", asked)
    served.call("slides/theme", asked)
    assert served.stub.trusted == {trusted_key(tmp_path, asked["python"])}
    assert "-m sphinx" in (tmp_path / "marker-ran").read_text()  # the build ran that python


def test_not_now_is_remembered_until_the_service_stops_and_a_grant_clears_it(tmp_path, served):
    asked = project(tmp_path)
    assert not served.call("slides/theme", asked)["theme_untrusted"]["declined"]
    served.call("slides/trust", {**asked, "decline": True})
    reply = served.call("slides/theme", asked)
    assert reply["theme"] is None and reply["theme_untrusted"]["declined"] is True
    assert served.stub.trusted == set()  # nothing was granted
    served.call("slides/trust", asked)
    assert "theme_untrusted" not in served.call("slides/theme", asked)


def test_a_template_that_runs_no_code_is_built_without_asking_and_cannot_be_trusted(
    tmp_path, served
):
    (tmp_path / "talk.md").write_text("# Hi\n")
    asked = {"path": "talk.md", "template": "t.pptx"}
    reply = served.call("slides/theme", asked)
    assert "theme_untrusted" not in reply and ("theme" in reply or "theme_error" in reply)
    assert not [m for m, _ in served.stub.requests if m.startswith("host/trust")]
    with pytest.raises(HalfError, match="runs no code") as refused:
        served.call("slides/trust", asked)
    assert refused.value.status == 400


def test_a_failed_build_is_the_themes_answer_and_no_theme_keys_give_no_theme(tmp_path, served):
    (tmp_path / "talk.md").write_text("# Hi\n")
    assert served.call("slides/theme", {"path": "talk.md"}) == {"theme": None}
    reply = served.call("slides/theme", {"path": "talk.md", "template": "missing.pptx"})
    assert reply["theme"] is None and "missing.pptx" in reply["theme_error"]


def test_the_trust_of_a_deck_carries_to_its_copy_under_the_copys_own_template_value(
    tmp_path, served
):
    project(tmp_path)
    copy = tmp_path / "copy.md"
    copy.write_text("---\ntemplate: assets/theme\n---\n# Hi\n")
    served.stub.trusted.add(trusted_key(tmp_path))
    served.call("slides/carry_trust", {"path": "talk.md", "to": str(copy)})
    granted = [p for m, p in served.stub.requests if m == "host/trust_grant"]
    assert granted == [
        {
            "deck": str(copy),
            "template": "assets/theme",
            "python": "",
            "root": str(tmp_path.resolve() / "theme"),
        }
    ]


def test_an_untrusted_deck_gives_its_copy_nothing(tmp_path, served):
    project(tmp_path)
    copy = tmp_path / "copy.md"
    copy.write_text("---\ntemplate: theme\n---\n# Hi\n")
    served.call("slides/carry_trust", {"path": "talk.md", "to": str(copy)})
    assert not [m for m, _ in served.stub.requests if m == "host/trust_grant"]


def test_the_listing_offers_the_pptx_files_and_sphinx_folders_of_the_deck_and_the_workspace(
    tmp_path, served
):
    (tmp_path / "talks").mkdir()
    (tmp_path / "talks" / "talk.md").write_text("# Hi\n")
    (tmp_path / "talks" / "local.pptx").write_bytes(b"x")
    (tmp_path / "talks" / "notes.txt").write_text("not a template")
    (tmp_path / "house.pptx").write_bytes(b"x")
    (tmp_path / "assets").mkdir()
    (tmp_path / "assets" / "copied.pptx").write_bytes(b"x")
    (tmp_path / "sphinx").mkdir()
    (tmp_path / "sphinx" / "conf.py").write_text("project = 'P'\n")
    (tmp_path / "plain").mkdir()  # a folder without conf.py is no template
    (tmp_path / ".hidden.pptx").write_bytes(b"x")
    # relative to the deck's folder, which is the value the deck's `template:` key takes
    assert served.call("slides/templates", {"path": "talks/talk.md"})["templates"] == [
        {"template": "local.pptx", "runs_code": False},
        {"template": "../house.pptx", "runs_code": False},
        {"template": "../sphinx", "runs_code": True},
        {"template": "../assets/copied.pptx", "runs_code": False},
    ]
    # without a deck (a deck about to be created in the workspace folder) it is the workspace's
    assert [t["template"] for t in served.call("slides/templates", {})["templates"]] == [
        "house.pptx",
        "sphinx",
        "assets/copied.pptx",
    ]
