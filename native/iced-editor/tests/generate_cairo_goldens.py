"""Regenerate the small PNG test oracles with the repository's actual Python/Cairo renderer.

From the repository root, with pycairo installed:
    PYTHONPATH=src python native/iced-editor/tests/generate_cairo_goldens.py
Pillow, Qt, a compositor and an external screenshot are not required.
"""
from pathlib import Path
import struct
import zlib

from pentad_capture.model import Document

HERE = Path(__file__).parent / 'cairo_goldens'
HERE.mkdir(exist_ok=True)


def chunk(kind, raw):
    return struct.pack('>I', len(raw)) + kind + raw + struct.pack('>I', zlib.crc32(kind + raw))


def png(path, width, height, depth, typ, samples, palette=None, transparency=None):
    """Independent tiny PNG writer; filter 'up' makes the alpha sweep very small."""
    previous, payload = None, bytearray()
    for row in samples:
        if previous is None:
            payload.extend(b'\x00' + row)
        else:
            payload.append(2)
            payload.extend((v - p) % 256 for v, p in zip(row, previous, strict=True))
        previous = row
    header = struct.pack('>IIBBBBB', width, height, depth, typ, 0, 0, 0)
    path.write_bytes(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) +
                     (chunk(b'PLTE', palette) if palette else b'') +
                     (chunk(b'tRNS', transparency) if transparency else b'') +
                     chunk(b'IDAT', zlib.compress(payload, 9)) + chunk(b'IEND', b''))


def render(name, doc):
    # Use the *actual* Cairo serializer, even if an optional native codec was built
    # inside the Python checkout. It flattens the validated operations from Document.
    surface = doc.render_surface()
    try:
        surface.write_to_png(str(HERE / (name + '.png')))
    finally:
        surface.finish()


def main():
    # Each possible straight channel value against every possible alpha, including
    # invisible nonzero RGB (row 0) and all-opaque pixels (row 255).
    png(HERE / 'source.png', 256, 256, 8, 6,
        [bytes(v for x in range(256) for v in (x, 255-x, x^0x55, a)) for a in range(256)])
    d = Document(HERE / 'source.png')
    try:
        render('canonical', d)
        d.box('crop', (238.99, 204.01), (224.5, 199.9))
        render('fractional-crop', d)
        d.undo()
        d.box('redact', (210, 220), (107, 39))
        d.box('crop', (240, 203), (19, 27))
        d.box('redact', (19, 27), (32, 54))
        d.box('redact', (239, 202), (240, 203))
        render('composite', d)
        d.box('crop', (32, 40), (125, 62))
        render('nested', d)
        d.box('crop', (102, 35), (129, 66))
        render('expanded', d)
    finally:
        d.close()

    # Match the maintained loader for other still-PNG input formats too.
    cases = [
        ('palette', 4, 1, 8, 3, [bytes([0, 1, 2, 3])],
         bytes([241, 22, 94, 8, 152, 72, 81, 5, 202, 91, 33, 99]), bytes([0, 25, 129, 255])),
        ('gray2', 4, 1, 2, 0, [bytes([0b00011011])], None, None),
        ('rgba16', 3, 1, 16, 6,
         [struct.pack('>12H', 0x0123, 0x4567, 0x89ab, 0x89ab, 0x1122, 0x7788,
                      0xfedc, 0x9876, 0xab01, 0x39cc, 0x80ff, 0x3300)], None, None),
    ]
    for name, *params in cases:
        png(HERE / f'{name}.png', *params)
        d = Document(HERE / f'{name}.png')
        try:
            render(name + '-reference', d)
        finally:
            d.close()


if __name__ == '__main__':
    main()
