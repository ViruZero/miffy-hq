import argparse, pathlib, sys
import cv2

p = argparse.ArgumentParser()
p.add_argument("video")
p.add_argument("--fps", type=float, default=30.0)
p.add_argument("--max-sec", type=float, default=3.0)
args = p.parse_args()

out_dir = pathlib.Path("assets/splash_frames")
out_dir.mkdir(parents=True, exist_ok=True)
for old in out_dir.glob("*.png"):
    old.unlink()

cap = cv2.VideoCapture(args.video)
if not cap.isOpened():
    sys.exit(f"Could not open video: {args.video}")

src_fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
step = max(1, round(src_fps / args.fps))
max_frames = int(args.fps * args.max_sec)

idx = saved = 0
while saved < max_frames:
    ok, frame = cap.read()
    if not ok:
        break
    if idx % step == 0:
        saved += 1
        cv2.imwrite(str(out_dir / f"frame_{saved:04d}.png"), frame)
    idx += 1

cap.release()
print(f"Saved {saved} frames to {out_dir}")
