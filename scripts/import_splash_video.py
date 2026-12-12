"""Extract splash video frames into assets/splash_frames/.

The source clip can have any frame rate. Output frames are retimed to the
requested FPS so `frame_count / fps` matches the clip duration exactly. A 24 FPS
source sampled at 30 FPS repeats the nearest source frame, which keeps the
original timing instead of slowing the intro down.

Usage:
    python scripts/import_splash_video.py assets/splash_intro.mp4
    python scripts/import_splash_video.py assets/splash_intro.mp4 --fps 30
    python scripts/import_splash_video.py assets/splash_intro.mp4 --max-sec 3
"""

import argparse
import pathlib
import sys

import cv2

p = argparse.ArgumentParser()
p.add_argument("video")
p.add_argument("--fps", type=float, default=30.0, help="output frame rate")
p.add_argument(
    "--max-sec",
    type=float,
    default=0.0,
    help="limit the extracted length in seconds (0 = full video)",
)
args = p.parse_args()

out_dir = pathlib.Path("assets/splash_frames")
out_dir.mkdir(parents=True, exist_ok=True)

# Remove every stale frame first so an old shorter extraction never survives.
for old in out_dir.glob("*.png"):
    old.unlink()

cap = cv2.VideoCapture(args.video)
if not cap.isOpened():
    sys.exit(f"Could not open video: {args.video}")

src_fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
src_frames = int(cap.get(cv2.CAP_PROP_FRAME_COUNT) or 0)
duration = src_frames / src_fps if src_frames > 0 else args.max_sec
if args.max_sec > 0:
    duration = min(duration, args.max_sec) if duration > 0 else args.max_sec
if duration <= 0:
    sys.exit("Could not read the video duration; pass --max-sec")

total_out = int(round(duration * args.fps))
if total_out <= 0:
    sys.exit("Nothing to extract")

saved = 0
src_index = 0
current = None

for out_index in range(total_out):
    wanted = int(out_index * src_fps / args.fps)
    if src_frames > 0:
        wanted = min(wanted, src_frames - 1)
    # Read until the source frame for this output time is in hand.
    while src_index <= wanted:
        ok, frame = cap.read()
        if not ok:
            break
        current = frame
        src_index += 1
    if current is None:
        break
    saved += 1
    cv2.imwrite(str(out_dir / f"frame_{saved:04d}.png"), current)

cap.release()
print(
    f"Saved {saved} frames at {args.fps:g} FPS "
    f"({saved / args.fps:.3f}s) to {out_dir}"
)
