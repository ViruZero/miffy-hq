"""Extract crisp study-loop frames from sources/study_miffy.mp4.

The Timer tab used to play a 256-color GIF, which looked pixelated on a
maximized window. This script samples the HD source into JPEG frames at a
fixed rate. Slint then plays the frames as one continuous loop.

Usage:
    python scripts/import_study_video.py
    python scripts/import_study_video.py sources/study_miffy.mp4 --fps 12
"""

import argparse
import pathlib
import sys

import cv2

p = argparse.ArgumentParser()
p.add_argument("video", nargs="?", default="sources/study_miffy.mp4")
p.add_argument("--fps", type=float, default=12.0, help="output frame rate")
p.add_argument("--width", type=int, default=1280, help="output width (16:9)")
p.add_argument("--height", type=int, default=720, help="output height (16:9)")
p.add_argument("--quality", type=int, default=90, help="JPEG quality")
args = p.parse_args()

out_dir = pathlib.Path("assets/study_frames")
out_dir.mkdir(parents=True, exist_ok=True)

# Remove stale frames first so an old longer extraction cannot survive.
for pattern in ("*.jpg", "*.jpeg", "*.png"):
    for old in out_dir.glob(pattern):
        old.unlink()

cap = cv2.VideoCapture(args.video)
if not cap.isOpened():
    sys.exit(f"Could not open video: {args.video}")

src_fps = cap.get(cv2.CAP_PROP_FPS) or 24.0
src_frames = int(cap.get(cv2.CAP_PROP_FRAME_COUNT) or 0)
duration = src_frames / src_fps if src_frames > 0 else 0.0
if duration <= 0:
    sys.exit("Could not read the video duration")

total_out = int(round(duration * args.fps))
if total_out <= 0:
    sys.exit("Nothing to extract")

saved = 0
src_index = 0
current = None
encode = [int(cv2.IMWRITE_JPEG_QUALITY), args.quality]

for out_index in range(total_out):
    wanted = int(out_index * src_fps / args.fps)
    if src_frames > 0:
        wanted = min(wanted, src_frames - 1)
    while src_index <= wanted:
        ok, frame = cap.read()
        if not ok:
            break
        current = frame
        src_index += 1
    if current is None:
        break
    resized = cv2.resize(
        current, (args.width, args.height), interpolation=cv2.INTER_AREA
    )
    saved += 1
    path = out_dir / f"frame_{saved:04d}.jpg"
    if not cv2.imwrite(str(path), resized, encode):
        sys.exit(f"Could not write {path}")

cap.release()

# The source clip is a near-loop, but the last pose is not pixel-identical to
# the first. Three blended frames make the wrap back to frame 1 a soft dissolve
# instead of a visible cut.
if saved >= 2:
    first = cv2.imread(str(out_dir / "frame_0001.jpg"))
    last = cv2.imread(str(out_dir / f"frame_{saved:04d}.jpg"))
    for step in range(1, 4):
        mix = step / 4.0
        blended = cv2.addWeighted(last, 1.0 - mix, first, mix, 0)
        cv2.imwrite(
            str(out_dir / f"frame_{saved + step:04d}.jpg"), blended, encode
        )
    saved += 3

print(
    f"Saved {saved} loop frames at {args.fps:g} FPS "
    f"({args.width}x{args.height}, {saved / args.fps:.3f}s) to {out_dir}"
)
