"""The notebook, slide-images and markdown exports of the slides service.

They cover refusals, file naming and zip contents; the .pptx export has test_pptx_export.py.
"""

import base64
import io
import zipfile

import pytest
from halfproc import HalfError
from pictures import png_bytes

SLIDE = {"text": "# One", "notes": "", "cells": [{"id": "a", "code": "1", "events": []}]}


def export(half, kind, spec):
    """The file `slides/export` answers for `kind`: (bytes, mime type)."""
    answer = half.call("slides/export", {"kind": kind, "spec": spec})
    return base64.b64decode(answer["bytes"]), answer["type"]


def test_an_unknown_export_kind_is_refused_by_name(half):
    with pytest.raises(HalfError, match="unknown export docx") as refused:
        export(half, "docx", {})
    assert refused.value.status == 404


def test_a_spec_missing_its_slides_is_refused_naming_the_key(half):
    with pytest.raises(HalfError, match="KeyError") as refused:
        export(half, "ipynb", {"name": "x"})
    assert refused.value.status == 400


def test_the_markdown_file_name_cannot_leave_the_zip(half):
    data, _ = export(half, "markdown", {"name": "../evil/x", "slides": [SLIDE]})
    assert zipfile.ZipFile(io.BytesIO(data)).namelist() == [".._evil_x.md"]


def test_the_images_zip_holds_each_slide_picture_unchanged(half):
    url = "data:image/png;base64," + base64.b64encode(png_bytes(2, 2)).decode()
    slides = [{"png": url}] * 2
    data, _ = export(half, "images", {"slides": slides})
    z = zipfile.ZipFile(io.BytesIO(data))
    assert z.namelist() == ["slide-001.png", "slide-002.png"]
    assert z.read("slide-002.png") == png_bytes(2, 2)
