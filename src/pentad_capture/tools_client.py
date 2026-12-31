"""Capability discovery and structured result validation for the local Tools owner."""

import base64
import json
from pathlib import Path
import shutil
import subprocess

MAX_REPLY = 2 * 1024 * 1024
MAX_CODES = 64
MAX_CODE_BYTES = 8192
MAX_TOTAL_BYTES = 128 * 1024


def discover_tools():
    """One read-only discovery probe for OCR and QR, no implicit install or scan."""
    cli = shutil.which('pentad-tools')
    if not cli or not Path(cli).is_absolute():
        return None, None
    try:
        p = subprocess.run([cli, 'list'], capture_output=True, timeout=3, check=True)
        if len(p.stdout) > MAX_REPLY:
            return None, None
        data = json.loads(p.stdout)
        if not isinstance(data, dict) or type(data.get('protocol')) is not int or data['protocol'] != 1:
            return None, None
        operations = data.get('operations')
        if not isinstance(operations, list):
            return None, None
        ocr = qr = None
        for op in operations:
            if not isinstance(op, dict) or op.get('missing') != []:
                continue
            if op.get('id') == 'image.ocr':
                ocr = cli
            if op.get('id') == 'image.barcode' and op.get('readOnly') is True:
                fields = op.get('optionFields')
                if isinstance(fields, list) and any(isinstance(field, dict) and field.get('id') == 'qrOnly' and field.get('kind') == 'boolean' for field in fields):
                    qr = cli
        return ocr, qr
    except (OSError, ValueError, TypeError, RecursionError, subprocess.SubprocessError):
        return None, None


def qr_request(path):
    """Only the caller's explicit edited PNG, never a URI embedded in a code."""
    return json.dumps({'operation': 'image.barcode', 'inputs': [path.as_uri()], 'options': {'qrOnly': True}}).encode()


def qr_codes(result):
    """Check the versioned QR-only result before putting it on the canvas/UI."""
    if not isinstance(result, dict) or result.get('ok') is not True or result.get('outputs') != [] or type(result.get('truncated')) is not bool:
        raise ValueError('Invalid Tools QR response')
    codes = result.get('codes')
    if not isinstance(codes, list) or len(codes) > MAX_CODES:
        raise ValueError('Invalid Tools QR response')
    total = 0
    validated = []
    for code in codes:
        if not isinstance(code, dict) or code.get('type') != 'QR-Code' or type(code.get('inputIndex')) is not int or code['inputIndex'] != 0:
            raise ValueError('Invalid Tools QR response')
        content = code.get('text')
        value = {'text': content}
        if isinstance(content, str):
            length = len(content.encode('utf-8', 'strict'))
        elif content is None and code.get('encoding') == 'base64' and isinstance(code.get('dataBase64'), str):
            data = code['dataBase64']
            if len(data) > 4 * (MAX_CODE_BYTES + 2) // 3:
                raise ValueError('Invalid Tools QR response')
            length = len(base64.b64decode(data, validate=True))
            value['dataBase64'] = data
        else:
            raise ValueError('Invalid Tools QR response')
        total += length
        if length > MAX_CODE_BYTES or total > MAX_TOTAL_BYTES:
            raise ValueError('Invalid Tools QR response')
        bounds = code.get('bounds')
        value['bounds'] = bounds if isinstance(bounds, list) and len(bounds) == 4 and all(type(n) is int for n in bounds) else None
        validated.append(value)
    return validated
