"""Contract: the worker's constants and codes match `worker/schema/*.json`.

The Rust client validates against the same files and runs the mirror of these checks.
"""

from __future__ import annotations

from typing import get_args

import pytest
from jsonschema import Draft202012Validator
from support import SCHEMA_DIR, load_schema

from kotev_worker import parse, rpc


@pytest.mark.parametrize("name", sorted(path.name for path in SCHEMA_DIR.glob("*.json")))
def test_every_schema_is_a_valid_draft_2020_12_schema(name: str) -> None:
    Draft202012Validator.check_schema(load_schema(name))


def test_error_codes_match_the_reply_schema() -> None:
    codes = load_schema("reply.json")["$defs"]["error"]["properties"]["code"]["oneOf"]
    assert {(entry["const"], entry["title"]) for entry in codes} == {
        (int(code), code.name.lower()) for code in rpc.Code
    }


def test_every_refusal_reason_has_an_error_code() -> None:
    assert {reason.upper() for reason in get_args(parse.Reason)} <= set(rpc.Code.__members__)


def test_line_limits_match_the_schemas() -> None:
    assert load_schema("request.json")["x-kotev-max-line-bytes"] == rpc.MAX_REQUEST_BYTES
    assert load_schema("reply.json")["x-kotev-max-line-bytes"] == rpc.MAX_REPLY_BYTES


def test_request_bounds_match_the_schema() -> None:
    properties = load_schema("request.json")["properties"]
    assert properties["params"]["properties"]["path"]["maxLength"] == rpc.MAX_PATH_CHARS
    assert properties["id"]["maximum"] == rpc.MAX_ID
    assert set(properties["method"]["enum"]) == set(rpc.methods(()))


def test_result_bounds_match_the_schemas() -> None:
    parse_schema = load_schema("parse.result.json")
    page = parse_schema["$defs"]["page"]["properties"]
    assert parse_schema["properties"]["pages"]["maxItems"] == parse.MAX_PAGES
    assert parse_schema["properties"]["margins"]["maxLength"] == parse.MAX_MARGIN_CHARS
    assert page["number"]["maximum"] == parse.MAX_PAGES
    assert page["text"]["maxLength"] == parse.MAX_PAGE_CHARS
    assert page["heading_path"]["maxItems"] == parse.MAX_HEADING_DEPTH
    assert page["heading_path"]["items"]["maxLength"] == parse.MAX_HEADING_CHARS
    assert page["blocks"]["maxItems"] == parse.MAX_PAGE_BLOCKS
    block = parse_schema["$defs"]["block"]["properties"]
    assert block["char_start"]["maximum"] == parse.MAX_PAGE_CHARS
    assert block["char_end"]["maximum"] == parse.MAX_PAGE_CHARS
    preflight = load_schema("preflight.result.json")["properties"]
    assert (
        preflight["pages_scanned"]["maximum"] == preflight["pages_unreadable"]["maximum"] == parse.MAX_PAGES
    )
    req_props = load_schema("request.json")["properties"]["params"]["properties"]
    assert req_props["page"]["maximum"] == parse.MAX_PAGES
    assert req_props["max_width"]["minimum"] == parse.MIN_CROP_WIDTH
    assert req_props["max_width"]["maximum"] == parse.MAX_CROP_WIDTH
    crop = load_schema("render_crop.result.json")["properties"]
    assert crop["png_base64"]["maxLength"] == parse.MAX_CROP_BASE64_CHARS
    assert crop["width"]["maximum"] == parse.MAX_CROP_WIDTH
    assert crop["height"]["maximum"] == parse.MAX_CROP_HEIGHT
