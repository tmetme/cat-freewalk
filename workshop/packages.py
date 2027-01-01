"""Data-only skin package validation."""

import base64
import json
import re
import struct

LIMIT = 16 * 1024 * 1024
SKIN = r"[a-z0-9][a-z0-9-]{0,62}"
VERSION = re.compile(
    r"(0|[1-9][0-9]{0,19})\.(0|[1-9][0-9]{0,19})\.(0|[1-9][0-9]{0,19})"
)
MANIFEST_FIELDS = {
    "schema",
    "id",
    "name",
    "version",
    "mode",
    "movement",
    "scale",
    "anchor",
    "dot",
    "previews",
}
MODEL_FIELDS = {"behavior", "clips", "parts", "elevation", "ink", "outline", "shade"}
FILES = {"cel": {"model.json"}, "sprite": {"sprite.json", "sprite.png"}}


def require(valid):
    if not valid:
        raise ValueError("invalid package")


def unique(pairs):
    obj = dict(pairs)
    require(len(pairs) == len(obj))
    return obj


def document(raw):
    obj = json.loads(
        raw.decode("utf-8"),
        object_pairs_hook=unique,
        parse_constant=lambda _: require(False),
    )
    require(isinstance(obj, dict))
    return obj


def version(text):
    match = VERSION.fullmatch(text)
    require(match)
    numbers = tuple(map(int, match.groups()))
    require(max(numbers) <= (1 << 64) - 1)
    return numbers


def sprite_preview(info, png):
    # The server never executes model code or inflates the image. Clients
    # validate graphics and the behavior schema again before installing.
    require(png.startswith(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"))
    require(png.endswith(b"\x00\x00\x00\x00IEND\xaeB\x60\x82"))
    w, h = struct.unpack(">II", png[16:24])
    require(0 < w <= 8192 and 0 < h <= 8192 and w * h <= 16_777_216)
    require((w, h) == (info["sheet_width"], info["sheet_height"]))
    fw, fh = info["frame_width"], info["frame_height"]
    require(type(fw) is type(fh) is int and 0 < fw <= w and 0 < fh <= h)
    animations = info["animations"]
    require(isinstance(animations, dict) and "idle" in animations)
    for clip in animations.values():
        row, col, frames = clip["row"], clip.get("col_start", 0), clip["frames"]
        require(type(row) is type(col) is type(frames) is int)
        require(0 <= row < h // fh and col >= 0 and 0 < frames <= w // fw - col)
        require(type(clip["fps"]) in (int, float) and 0 < clip["fps"] < float("inf"))
    idle = animations["idle"]
    return [
        w,
        h,
        fw,
        fh,
        idle.get("col_start", 0),
        idle["row"],
        idle["frames"],
        idle["fps"],
    ]


def validate(skin_id, raw):
    require(len(raw) <= LIMIT and re.fullmatch(SKIN, skin_id))
    package = document(raw)
    require(set(package) == {"manifest", "files"})
    info, files = package["manifest"], package["files"]
    require(isinstance(info, dict) and isinstance(files, dict))
    require(
        info["id"] == skin_id and type(info["schema"]) is int and info["schema"] == 1
    )
    require(set(info) <= MANIFEST_FIELDS)
    require(
        len(json.dumps(info, ensure_ascii=False, allow_nan=False).encode()) <= 64 * 1024
    )
    version(info["version"])
    name, mode = info["name"], info["mode"]
    require(
        isinstance(name, str)
        and name.strip()
        and len(name) <= 64
        and name.isprintable()
    )
    require(mode in FILES and set(files) == FILES[mode])
    decoded = {}
    for key, data in files.items():
        require(isinstance(data, str))
        data = data.encode("ascii")
        decoded[key] = base64.b64decode(data, validate=True)
        require(data == base64.b64encode(decoded[key]))
    if mode == "sprite":
        preview = sprite_preview(
            document(decoded["sprite.json"]), decoded["sprite.png"]
        )
    else:
        require(len(decoded["model.json"]) <= 512 * 1024)
        model = document(decoded["model.json"])
        require(set(model) <= MODEL_FIELDS)
        require(isinstance(model["parts"], list) and 1 <= len(model["parts"]) <= 64)
        require(
            all(
                isinstance(part, dict) and isinstance(part["id"], str)
                for part in model["parts"]
            )
        )
        preview = None
    return info, preview
