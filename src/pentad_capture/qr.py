"""Explicit, local QR decoding of the edited pixels. Never executes decoded text."""
from __future__ import annotations

import base64
import json
import re
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import xml.etree.ElementTree as ET

if not __package__:
    sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from pentad_capture.engine import pentad_screenshot as shot

MAX_RESULT_BYTES = 2 * 1024 * 1024
MAX_CODES = 64
MAX_TEXT = 8192


def parse_qr_xml(raw: bytes) -> list[dict]:
    """Accept decoded QR symbols only, not nearby rectangle guesses or other barcode types."""
    if len(raw) > MAX_RESULT_BYTES or b'<!DOCTYPE' in raw.upper() or b'<!ENTITY' in raw.upper():
        raise ValueError('Invalid or excessively large QR decoder result')
    root = ET.fromstring(raw)
    result = []
    for symbol in root.iter():
        if symbol.tag.rsplit('}',1)[-1] != 'symbol' or symbol.get('type') != 'QR-Code':
            continue
        data = next((child for child in symbol if child.tag.rsplit('}',1)[-1]=='data'),None)
        if data is None or list(data):
            continue
        content = data.text or ''
        if data.get('format') == 'base64':
            try:
                content = base64.b64decode(''.join(content.split()),validate=True).decode('utf-8','strict')
            except (ValueError,UnicodeError):
                continue
        # Avoid presenting an incorrect truncated URL as a valid complete code.
        if len(content) > MAX_TEXT:
            continue
        if content:
            polygon=next((child for child in symbol if child.tag.rsplit('}',1)[-1]=='polygon'),None)
            bounds=None
            if polygon is not None:
                tokens=polygon.get('points','').split()
                if 3<=len(tokens)<=128 and all(re.fullmatch(r'[+-]?\d{1,6},[+-]?\d{1,6}',p) for p in tokens):
                    points=[tuple(map(int,p.split(','))) for p in tokens]
                    xs,ys=zip(*points)
                    if min(xs)<max(xs) and min(ys)<max(ys):
                        bounds=[min(xs),min(ys),max(xs),max(ys)]
            result.append({'text':content,'bounds':bounds})
        if len(result) >= MAX_CODES:
            break
    return result


def decode(path: Path, decoder=None) -> list[dict]:
    decoder = decoder or shutil.which('zbarimg')
    if not decoder:
        raise ValueError('QR scanning needs zbarimg (ZBar)')
    # Explicit file only, not a path or command from decoded content.
    result = shot._run_command([decoder,'--quiet','--nodbus','--xml','--set','*.enable=0','--set','qrcode.enable=1',str(path)],
        timeout=30,capture_output=True)
    if result.returncode == 4:
        return []
    if result.returncode != 0:
        raise ValueError('QR decoder failed')
    return parse_qr_xml(result.stdout)


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    try:
        if len(argv) != 1:
            raise ValueError('One edited PNG is required')
        signal.signal(signal.SIGTERM,shot._cancel_handler)
        signal.signal(signal.SIGINT,shot._cancel_handler)
        result = {'ok':True,'codes':decode(Path(argv[0]))}
    except shot.HelperCancelled:
        result = {'ok':False,'reason':'cancelled'}
    except (OSError,ValueError,ET.ParseError,subprocess.SubprocessError) as err:
        result = {'ok':False,'message':str(err)[:300]}
    print(json.dumps(result),flush=True)
    return 0 if result['ok'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
