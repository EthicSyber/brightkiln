"""Paths to and from the C library: the system's own bytes, so every path the system can hold goes through.

`fspath` takes a `str`, `bytes` or any path-like object and gives the bytes the library reads (`os.fsencode`: on
Unix a name that is not UTF-8 comes through as it was, where the file system takes one; macOS's do not, on Windows unpaired surrogates in WTF-8's form); `fsstr`
gives a path from the library back as `str` (`os.fsdecode`, so passing it back in gives the same bytes).
"""
import os as _os

__all__ = []


def fspath(p, what="path"):
    """The bytes of the path `p` (str, bytes or path-like) for the library; `what` names it in errors."""
    if isinstance(p, (str, bytes)) or hasattr(p, "__fspath__"):
        b = _os.fsencode(p)
        if not b:
            raise ValueError(f"the {what} is empty")
        if b"\0" in b:
            raise ValueError(f"the {what} holds a NUL character")
        return b
    raise TypeError(f"a {what} is a str, bytes or path-like, not {type(p).__name__}")


def fsstr(b):
    """A path the library gave (bytes) as `str`."""
    return _os.fsdecode(bytes(b))


def fsopt(p, what="folder"):
    """`fspath` of `p`, or empty bytes for None or an empty path (the current folder, or none)."""
    if p is None or (isinstance(p, (str, bytes)) and not p):
        return b""
    return fspath(p, what)
