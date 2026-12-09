from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter

resample = getattr(Image, "Resampling", Image).LANCZOS
packs_root = Path("assets/packs")

def normalize_sprite(path: Path):
    with Image.open(path) as raw:
        im = raw.convert("RGBA")
        bbox = im.getbbox()
        if not bbox:
            return
        cropped = im.crop(bbox)
        cw, ch = cropped.size
        canvas = Image.new("RGBA", (512, 512), (0, 0, 0, 0))
        if "sleep" in path.stem.lower():
            # Fit sleeping pose wide & low so curled body rests cleanly on mattress
            scale = min(468.0 / cw, 340.0 / ch)
            nw, nh = max(1, int(cw * scale)), max(1, int(ch * scale))
            resized = cropped.resize((nw, nh), resample)
            x = (512 - nw) // 2
            y = 502 - nh
        else:
            # Fit standing/walking/active sprites to exact same height & bottom anchor
            scale = min(460.0 / cw, 472.0 / ch)
            nw, nh = max(1, int(cw * scale)), max(1, int(ch * scale))
            resized = cropped.resize((nw, nh), resample)
            x = (512 - nw) // 2
            y = 504 - nh
        canvas.paste(resized, (x, y), resized)
        canvas.save(path, format="PNG")

def make_poly_fg(room_path: Path, out_path: Path, norm_poly, blur_px: float):
    with Image.open(room_path) as raw:
        im = raw.convert("RGBA")
        w, h = im.size
        mask = Image.new("L", (w, h), 0)
        pts = [(int(px * w), int(py * h)) for px, py in norm_poly]
        ImageDraw.Draw(mask).polygon(pts, fill=255)
        mask = mask.filter(ImageFilter.GaussianBlur(radius=blur_px))
        im.putalpha(mask)
        im.save(out_path, format="PNG")

for pack_dir in sorted(p for p in packs_root.iterdir() if p.is_dir()):
    pack = pack_dir.name.lower()
    for sp in sorted(pack_dir.glob("*.png")):
        stem = sp.stem.lower()
        if stem.startswith("room_") or stem.startswith("fg_"):
            continue
        normalize_sprite(sp)

    for mode in ("day", "night"):
        room = pack_dir / f"room_{mode}.png"
        if not room.is_file():
            continue
        # Quilt lower-front edge mask so sleeping Miffy tucks naturally under blanket
        bed_poly = [
            (0.14, 0.72), (0.39, 0.74), (0.43, 0.88), (0.12, 0.88)
        ]
        make_poly_fg(room, pack_dir / f"fg_bed_{mode}.png", bed_poly, blur_px=6.0)

        # Desk / Easel right-edge foreground mask so working paws sit naturally up to desk/canvas
        if pack == "artist":
            desk_poly = [
                (0.755, 0.45), (0.98, 0.45), (0.98, 0.96), (0.745, 0.96)
            ]
        else:
            desk_poly = [
                (0.745, 0.46), (0.99, 0.46), (0.99, 0.96), (0.735, 0.96)
            ]
        make_poly_fg(room, pack_dir / f"fg_desk_{mode}.png", desk_poly, blur_px=3.5)
    print(f"Diorama pack ready: {pack_dir.name}")
