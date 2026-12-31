"""Bounded Float32 EXR crop decoder for the explicit local observation verifier.

The parent validates the V1 manifest and caller-pinned capture receipt. This
worker receives only an exact file identity and top-left pixel rectangles.
It emits no complete image or private metadata.
"""
import hashlib
import json
from pathlib import Path
import sys

import numpy as np
import OpenEXR

MAX_PIXELS = 4_194_304
MAX_BYTES = 128 * 1024 * 1024


def require(ok, message):
    if not ok:
        raise ValueError(message)


def digest(path):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size <= MAX_BYTES,
            "invalid file")
    with path.open("rb") as fp:
        return hashlib.file_digest(fp, "sha256").hexdigest()


def decode(path, sha, frame, rects, note):
    w, h = frame
    require(1 <= w and 1 <= h and w * h <= MAX_PIXELS, "image bound")
    require(digest(path) == sha, "image identity")
    require(0 < len(rects) <= 32 and all(
        len(rect) == 4 and all(type(v) is int for v in rect)
        and rect[2:] == [11, 11] and 0 <= rect[0] <= w-11 and 0 <= rect[1] <= h-11
        for rect in rects), "crop bounds")

    def check_header(image):
        require(len(image.parts) == 1, "multipart EXR")
        hdr = image.header()
        require(hdr["type"] == OpenEXR.scanlineimage and
                tuple(hdr["dataWindow"][0]) == (0, 0) and
                tuple(hdr["dataWindow"][1]) == (w-1, h-1) and
                np.array_equal(hdr["dataWindow"], hdr["displayWindow"]),
                "unsupported EXR grid")
        channels = hdr["channels"]
        require({c.name for c in channels} in (set("RGB"), set("RGBA")) and
                len(channels) in (3, 4) and
                all(c.xSampling == c.ySampling == 1 for c in channels),
                "unsupported EXR channels")
        require(note is None or hdr.get("Note") == note, "capture note mismatch")

    check_header(OpenEXR.File(str(path), separate_channels=True, header_only=True))
    image = OpenEXR.File(str(path), separate_channels=True)
    check_header(image)
    channels = image.channels()
    require(all(c.pixels.dtype == np.float32 and c.pixels.shape == (h, w)
                and np.isfinite(c.pixels).all() for c in channels.values()),
            "EXR must contain finite Float32 planes")
    # OpenEXR exposes rows in increasing data-window y: V1 top-left, no flip.
    rgb = np.stack([channels[k].pixels for k in "RGB"], axis=-1)
    require((rgb >= 0).all() and (rgb <= 1e6).all(), "RGB outside V1 bound")
    require(digest(path) == sha, "image changed during decode")
    return [rgb[y:y+rh, x:x+rw].reshape(-1, 3).tolist() for x,y,rw,rh in rects]


def main():
    try:
        req = json.load(sys.stdin)
        values = decode(Path(req["path"]), req["sha256"], req["frame_px"], req["rects"], req["note"])
        print(json.dumps(values, allow_nan=False, separators=(",", ":")))
    except Exception:
        # Never include filename, header or captured pixels in diagnostics.
        raise SystemExit("EXR decode rejected") from None


if __name__ == "__main__":
    main()
