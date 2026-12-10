# Copyright (C) 2026 Postquant Labs Incorporated
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU Affero General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU Affero General Public License for more details.
#
# You should have received a copy of the GNU Affero General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.
#
# SPDX-License-Identifier: AGPL-3.0-or-later

"""The box frame on a stream that cannot encode it (xqsa.quip.display.for_stream)."""

from __future__ import annotations

import io

import pytest

from xqsa.quip.display import WIDTH, box, for_stream

BOX = box("Job order 1 receipt", [[("Network", "aglais")], [("Status", "final")], [("Fee", "1 AGLS")]], double_before=2)


def _stream(encoding: str) -> io.TextIOWrapper:
    """A text stream as redirected output is: strict, in ``encoding``. cp1252 is the Western Windows code page."""
    return io.TextIOWrapper(io.BytesIO(), encoding=encoding, errors="strict", newline="")


def _written(stream: io.TextIOWrapper) -> bytes:
    stream.flush()
    return stream.buffer.getvalue()


@pytest.mark.parametrize("encoding", ["cp1252", "cp437", "ascii", "latin-1"])
def test_frame_falls_back_to_ascii_where_the_stream_cannot_encode_it(encoding) -> None:
    stream = _stream(encoding)
    text = for_stream(BOX, stream)
    assert text.isascii()
    assert stream.write(text) == len(text)
    assert _written(stream) == text.encode("ascii")
    lines = text.splitlines()
    assert lines[0] == "+- Job order 1 receipt " + "-" * (WIDTH - 24) + "+"
    assert lines[1] == "| Network     aglais" + " " * (WIDTH - 21) + "|"
    assert lines[2] == "+" + "-" * (WIDTH - 2) + "+"
    assert lines[4] == "+" + "=" * (WIDTH - 2) + "+"
    assert [len(line) for line in lines] == [WIDTH] * len(lines)


def test_the_unconverted_frame_is_what_such_a_stream_refuses() -> None:
    stream = _stream("cp1252")
    with pytest.raises(UnicodeEncodeError):
        stream.write(BOX)
        stream.flush()


@pytest.mark.parametrize("encoding", ["utf-8", "utf-16", "cp65001"])
def test_frame_is_kept_where_the_stream_encodes_it(encoding) -> None:
    assert for_stream(BOX, _stream(encoding)) == BOX


def test_stream_without_a_known_encoding_keeps_the_frame() -> None:
    assert for_stream(BOX, io.StringIO()) == BOX  # ``encoding`` is None.

    class Odd(io.StringIO):
        encoding = "no-such-codec"

    assert for_stream(BOX, Odd()) == BOX


def test_text_the_ascii_frame_does_not_rescue_is_left_to_the_stream() -> None:
    text = box("t", [[("Name", "\u017b\u00f3\u0142w")]])
    assert "\u017b" in for_stream(text, _stream("cp1252"))
