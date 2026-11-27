"""Vectorized (NumPy) version of Litematica's packed block-state array.

Litematica stores palette indices tightly packed in 64-bit longs, with
``nbits = max(2, ceil(log2(len(palette))))`` bits per entry, and entries MAY
span two longs (unlike vanilla chunk storage since 1.16). Litemapy implements
this with a Python loop per voxel (``LitematicaBitArray``); this module does the
same thing with NumPy so multi-million-voxel regions load in a fraction of a
second. ``tests/test_bitarray.py`` checks it against Litemapy's implementation.
"""
from __future__ import annotations

import numpy as np

_CHUNK = 1 << 22  # entries per batch, bounds temporary memory


def bits_for_palette(palette_len: int) -> int:
    return max(2, (palette_len - 1).bit_length())


def word_count(size: int, nbits: int) -> int:
    return -(-size * nbits // 64)


def unpack(longs, size: int, nbits: int) -> np.ndarray:
    words = np.asarray(longs).astype("<i8", copy=False).view(np.uint64)
    expected = word_count(size, nbits)
    if len(words) != expected:
        raise ValueError(f"BlockStates has {len(words)} longs, expected {expected}")
    words = np.concatenate([words, np.zeros(1, np.uint64)])  # sentinel for spanning reads
    out = np.empty(size, dtype=np.uint32)
    mask = np.uint64((1 << nbits) - 1)
    nb = np.uint64(nbits)
    for start in range(0, size, _CHUNK):
        i = np.arange(start, min(size, start + _CHUNK), dtype=np.uint64)
        off = i * nb
        w = (off >> np.uint64(6)).astype(np.int64)
        sh = off & np.uint64(63)
        val = words[w] >> sh
        span = (sh + nb) > 64
        if span.any():
            val[span] |= words[w[span] + 1] << (np.uint64(64) - sh[span])
        out[start:start + len(i)] = val & mask
    return out


def pack(values: np.ndarray, nbits: int) -> np.ndarray:
    """Return the packed array as signed int64 (what NBT LongArray stores)."""
    size = len(values)
    words = np.zeros(word_count(size, nbits) + 1, dtype=np.uint64)
    nb = np.uint64(nbits)
    v_all = np.asarray(values, dtype=np.uint64)
    if size and int(v_all.max()) >= (1 << nbits):
        raise ValueError("value does not fit in nbits")
    for start in range(0, size, _CHUNK):
        v = v_all[start:start + _CHUNK]
        i = np.arange(start, start + len(v), dtype=np.uint64)
        off = i * nb
        w = (off >> np.uint64(6)).astype(np.int64)
        sh = off & np.uint64(63)
        np.bitwise_or.at(words, w, v << sh)
        span = (sh + nb) > 64
        if span.any():
            np.bitwise_or.at(words, w[span] + 1, v[span] >> (np.uint64(64) - sh[span]))
    return words[:-1].view(np.int64)
