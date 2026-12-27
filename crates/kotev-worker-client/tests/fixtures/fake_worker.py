"""A worker that misbehaves on purpose, one way per mode, for the client's failure tests.

Usage: fake_worker.py MODE [RECORD_FILE]
"""

import json
import os
import sys
import time

MODE = sys.argv[1]
RECORD = sys.argv[2] if len(sys.argv) > 2 else None
PAGE = {"number": 1, "text": "ok", "heading_path": [], "ocr_used": False}
PARSED = {"sha256": "0" * 64, "pages": [PAGE], "margins": ""}
PREFLIGHT = {"pages_scanned": 0, "pages_unreadable": 0, "password_protected": False, "ocr_confidence": None}


def send(raw):
    sys.stdout.buffer.write(raw)
    sys.stdout.buffer.flush()


def reply(request_id, result):
    send(json.dumps({"jsonrpc": "2.0", "id": request_id, "result": result}).encode() + b"\n")


for line in sys.stdin.buffer:
    request = json.loads(line)
    if RECORD:
        with open(RECORD, "ab") as record:
            record.write(line)
    request_id = request["id"]
    result = PARSED if request["method"] == "parse" else PREFLIGHT
    if MODE == "ok":
        reply(request_id, result)
    elif MODE == "garbage":
        send(b"this is not json\n")
    elif MODE == "truncated":
        send(b'{"jsonrpc": "2.0", "id": ')
        os._exit(1)
    elif MODE == "hang":
        time.sleep(3600)
    elif MODE == "crash":
        os._exit(3)
    elif MODE == "wrong-id":
        reply(request_id + 1, result)
    elif MODE == "oversized":
        send(b'{"jsonrpc": "2.0", "pad": "' + b" " * (65 << 20))
    elif MODE == "page-zero":
        reply(request_id, {**PARSED, "pages": [{**PAGE, "number": 0}]})
    elif MODE == "injected-field":
        reply(request_id, {**PREFLIGHT, "status": "met"})
    elif MODE == "error-with-path":
        error = {"code": -32003, "message": "/home/user/Client X bid.docx"}
        send(json.dumps({"jsonrpc": "2.0", "id": request_id, "error": error}).encode() + b"\n")
    elif MODE == "until-told":
        # Not for ever: a failed test must not leave this process behind.
        for _ in range(3000):
            if os.path.exists(RECORD + ".go"):
                break
            time.sleep(0.02)
        reply(request_id, result)
    elif MODE == "late-first":
        marker = RECORD + ".late"
        if not os.path.exists(marker):
            open(marker, "w").close()
            time.sleep(6)
        reply(request_id, result)
    elif MODE == "crash-first":
        marker = RECORD + ".crashed"
        if not os.path.exists(marker):
            open(marker, "w").close()
            os._exit(1)
        reply(request_id, result)
