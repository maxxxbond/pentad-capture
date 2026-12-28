"""Optional local codec for the finalized Cairo surface (never used to read input)."""
from __future__ import annotations

import ctypes as C
from functools import lru_cache
from pathlib import Path
import sysconfig

# 4K comfortably fits; the streaming Cairo path handles larger jobs without this extra buffer.
MAX_NATIVE_PIXELS = 16_777_216


class _Buffer(C.Structure):
    _fields_ = [('data', C.c_void_p), ('length', C.c_size_t)]


@lru_cache(maxsize=1)
def _library():
    suffix = sysconfig.get_config_var('EXT_SUFFIX')
    if not suffix:
        return None
    # An absolute install-relative path only; never use cwd, PATH or a user-supplied filename.
    path = Path(__file__).resolve().with_name('_png_kernel' + suffix)
    try:
        lib = C.CDLL(str(path))
        encode = lib.pentad_png_encode_v1
        encode.argtypes = [C.c_void_p, C.c_size_t, C.c_uint32, C.c_uint32, C.c_size_t, C.POINTER(_Buffer)]
        encode.restype = C.c_int
        release = lib.pentad_png_release_v1
        release.argtypes = [C.POINTER(_Buffer)]
        release.restype = None
        return lib
    except (OSError, AttributeError):
        return None


def try_encode(surface):
    import cairo

    width, height = surface.get_width(), surface.get_height()
    if surface.get_format() != cairo.FORMAT_ARGB32 or not 1 <= width * height <= MAX_NATIVE_PIXELS:
        return None
    lib = _library()
    if lib is None:
        return None
    surface.flush()
    # Keep both the Cairo owner and the writable buffer export alive for the entire call.
    data = surface.get_data()
    ptr = C.c_ubyte.from_buffer(data)
    out = _Buffer()
    try:
        ok = lib.pentad_png_encode_v1(C.byref(ptr), len(data), width, height, surface.get_stride(), C.byref(out))
        if ok != 1 or not out.data or not 0 < out.length <= (width*4 + 1)*height*2 + 65536:
            return None
        return C.string_at(out.data, out.length)
    finally:
        if out.data:
            lib.pentad_png_release_v1(C.byref(out))
