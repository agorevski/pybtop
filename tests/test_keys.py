import pytest

from pybtop.keys import KeyDecoder, MouseEvent


def test_split_utf8_survives_timeout_without_pending_escape():
    decoder = KeyDecoder()
    text = "é漢🙂"
    keys = []
    for byte in text.encode():
        keys.extend(decoder.feed(bytes([byte])))
        assert not decoder.pending_escape
        assert decoder.flush() == []
    assert keys == list(text)


def test_ctrl_u_and_invalid_utf8_in_text():
    decoder = KeyDecoder()
    assert decoder.feed(b"a\x15b\xffc") == ["a", "ctrl+u", "b", "\ufffd", "c"]


def test_pending_escape_resolves_on_timeout_or_sequence_completion():
    decoder = KeyDecoder()
    assert decoder.feed(b"a\x1b") == ["a"]
    assert decoder.pending_escape
    assert decoder.flush() == ["esc"]
    assert not decoder.pending_escape
    assert decoder.feed(b"\x1bO") == []
    assert decoder.pending_escape
    assert decoder.feed(b"P\x1b[A\x1b[<0;3;2M") == ["f1", "up", MouseEvent("click", 3, 2)]
    assert not decoder.pending_escape


@pytest.mark.parametrize("partial", [b"\x1bO", b"\x1bO1;2", b"\x1b[5", b"\x1b[<0;1;"])
def test_timeout_discards_partial_sequences_without_replaying_commands(partial):
    decoder = KeyDecoder()
    assert decoder.feed(partial) == []
    assert decoder.pending_escape
    assert decoder.flush() == []
    assert not decoder.pending_escape
    assert decoder.feed(b"q") == ["q"]


def test_unknown_ss3_does_not_swallow_following_keys():
    decoder = KeyDecoder()
    assert decoder.feed(b"\x1bORq") == ["q"]
