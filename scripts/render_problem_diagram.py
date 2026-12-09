import json
import math
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

def load_font(size, bold=False):
    candidates = [
        "C:/Windows/Fonts/segoeuib.ttf" if bold else "C:/Windows/Fonts/segoeui.ttf",
        "C:/Windows/Fonts/arialbd.ttf" if bold else "C:/Windows/Fonts/arial.ttf",
    ]
    for path in candidates:
        if Path(path).is_file():
            try:
                return ImageFont.truetype(path, size)
            except Exception:
                pass
    return ImageFont.load_default()

def arrow(d, x1, y1, x2, y2, color, width=5, head=18):
    d.line([(x1, y1), (x2, y2)], fill=color, width=width)
    ang = math.atan2(y2 - y1, x2 - x1)
    p1 = (x2 - head * math.cos(ang - 0.42), y2 - head * math.sin(ang - 0.42))
    p2 = (x2 - head * math.cos(ang + 0.42), y2 - head * math.sin(ang + 0.42))
    d.polygon([(x2, y2), p1, p2], fill=color)

def draw_piston_polytropic(params, out_path):
    W, H = 1600, 920
    im = Image.new("RGB", (W, H), (255, 255, 255))
    d = ImageDraw.Draw(im)
    ft = load_font(34, bold=True)
    fl = load_font(28, bold=True)
    fs = load_font(26, bold=False)

    gas = params.get("gas", "Gas")
    p1 = float(params["p1_kpa"])
    p2 = float(params["p2_kpa"])
    v1 = float(params["v1"])
    v2 = float(params["v2"])
    n = float(params["n"])
    compress = v2 < v1

    # Header bar
    d.rectangle([0, 0, W, 84], fill=(246, 241, 232))
    d.line([(0, 84), (W, 84)], fill=(215, 202, 184), width=3)
    d.text((40, 22), f"Thermodynamics — Polytropic Piston-Cylinder ({gas})", fill=(42, 34, 28), font=ft)

    # LEFT: Piston-Cylinder Cross Section
    cx1, cy1, cx2, cy2 = 120, 230, 560, 790
    wall = 20
    d.rectangle([cx1, cy1, cx2, cy2], fill=(224, 235, 248))
    # Gas chamber region
    py = 460 if compress else 550
    d.rectangle([cx1 + wall, py + 44, cx2 - wall, cy2 - wall], fill=(198, 226, 252))
    # Cylinder walls (U-shape)
    d.rectangle([cx1, cy1, cx1 + wall, cy2], fill=(95, 108, 124))
    d.rectangle([cx2 - wall, cy1, cx2, cy2], fill=(95, 108, 124))
    d.rectangle([cx1, cy2 - wall, cx2, cy2], fill=(95, 108, 124))
    # Piston head & rod
    d.rectangle([cx1 + wall + 2, py, cx2 - wall - 2, py + 44], fill=(140, 152, 168), outline=(55, 65, 81), width=4)
    rod_x = (cx1 + cx2) // 2
    d.rectangle([rod_x - 16, 150, rod_x + 16, py], fill=(165, 175, 190), outline=(55, 65, 81), width=4)
    # Motion arrow
    if compress:
        arrow(d, rod_x + 56, 240, rod_x + 56, 390, (210, 68, 68), width=6, head=22)
        d.text((rod_x + 76, 290), "Compressing", fill=(185, 45, 45), font=fs)
    else:
        arrow(d, rod_x + 56, 390, rod_x + 56, 240, (46, 134, 95), width=6, head=22)
        d.text((rod_x + 76, 290), "Expanding", fill=(36, 114, 78), font=fs)

    # Gas labels inside chamber
    d.text((cx1 + 110, py + 95), f"{gas}", fill=(25, 55, 95), font=fl)
    d.text((cx1 + 65, py + 145), f"P1 = {p1:.0f} kPa", fill=(30, 41, 59), font=fs)
    d.text((cx1 + 65, py + 185), f"V1 = {v1:.2f} m^3 -> V2 = {v2:.2f} m^3", fill=(30, 41, 59), font=fs)
    d.text((cx1 + 65, py + 225), f"PV^{n:.2f} = C", fill=(170, 58, 42), font=fl)

    # RIGHT: P-V Process Diagram
    ox, oy = 820, 770
    ax_w, ax_h = 660, 540
    arrow(d, ox, oy, ox, oy - ax_h, (35, 42, 54), width=5, head=20)
    arrow(d, ox, oy, ox + ax_w, oy, (35, 42, 54), width=5, head=20)
    d.text((ox - 55, oy - ax_h - 10), "P (kPa)", fill=(35, 42, 54), font=fl)
    d.text((ox + ax_w - 95, oy + 18), "V (m^3)", fill=(35, 42, 54), font=fl)

    vmin, vmax = min(v1, v2), max(v1, v2)
    pmax = max(p1, p2) * 1.18
    vspan = vmax * 1.22

    def to_xy(vv, pp):
        return (ox + int((vv / vspan) * (ax_w - 70)), oy - int((pp / pmax) * (ax_h - 70)))

    pts = []
    steps = 48
    for i in range(steps + 1):
        vv = vmin + (vmax - vmin) * (i / steps)
        pp = p1 * ((v1 / vv) ** n)
        pts.append(to_xy(vv, pp))

    # Shaded boundary work area
    poly = [(pts[0][0], oy)] + pts + [(pts[-1][0], oy)]
    d.polygon(poly, fill=(232, 242, 234))

    # Dashed guides
    x1p, y1p = to_xy(v1, p1)
    x2p, y2p = to_xy(v2, p2)
    for px_i, py_i, v_lbl, p_lbl in [(x1p, y1p, f"{v1:.2f}", f"{p1:.0f}"), (x2p, y2p, f"{v2:.2f}", f"{p2:.0f}")]:
        for yy in range(py_i, oy, 18):
            d.line([(px_i, yy), (px_i, min(oy, yy + 9))], fill=(140, 150, 165), width=3)
        for xx in range(ox, px_i, 18):
            d.line([(xx, py_i), (min(px_i, xx + 9), py_i)], fill=(140, 150, 165), width=3)
        d.text((px_i - 28, oy + 14), v_lbl, fill=(40, 48, 60), font=fs)
        d.text((ox - 92, py_i - 16), p_lbl, fill=(40, 48, 60), font=fs)

    # Polytropic curve & direction arrow
    d.line(pts, fill=(195, 62, 52), width=7)
    mid = steps // 2
    if compress:
        arrow(d, pts[mid + 2][0], pts[mid + 2][1], pts[mid - 2][0], pts[mid - 2][1], (195, 62, 52), width=6, head=22)
    else:
        arrow(d, pts[mid - 2][0], pts[mid - 2][1], pts[mid + 2][0], pts[mid + 2][1], (195, 62, 52), width=6, head=22)

    for px_i, py_i, tag in [(x1p, y1p, "State 1"), (x2p, y2p, "State 2")]:
        d.ellipse([px_i - 11, py_i - 11, px_i + 11, py_i + 11], fill=(195, 62, 52), outline=(255, 255, 255), width=3)
        d.text((px_i + 16, py_i - 24), tag, fill=(30, 41, 59), font=fl)

    d.text(((x1p + x2p) // 2 - 48, oy - 75), "W_b = Area", fill=(54, 110, 68), font=fl)

    im.resize((800, 460), Image.Resampling.LANCZOS).save(out_path, format="PNG")

def draw_beam_point_load(params, out_path):
    W, H = 1600, 920
    im = Image.new("RGB", (W, H), (255, 255, 255))
    d = ImageDraw.Draw(im)
    ft = load_font(34, bold=True)
    fl = load_font(28, bold=True)
    fs = load_font(26, bold=False)

    L = float(params["length_m"])
    a = float(params["a_m"])
    F = float(params["force_kn"])

    d.rectangle([0, 0, W, 84], fill=(246, 241, 232))
    d.line([(0, 84), (W, 84)], fill=(215, 202, 184), width=3)
    d.text((40, 22), "Statics — Simply Supported Beam with Point Load", fill=(42, 34, 28), font=ft)

    bx1, bx2, by = 220, 1380, 490
    d.rectangle([bx1, by - 22, bx2, by + 22], fill=(214, 224, 238), outline=(45, 58, 76), width=5)

    # Pin support at A
    d.polygon([(bx1, by + 22), (bx1 - 46, by + 102), (bx1 + 46, by + 102)], fill=(148, 163, 184), outline=(45, 58, 76), width=4)
    d.line([(bx1 - 65, by + 102), (bx1 + 65, by + 102)], fill=(45, 58, 76), width=5)
    d.text((bx1 - 95, by - 14), "A", fill=(30, 41, 59), font=ft)
    arrow(d, bx1, by + 185, bx1, by + 110, (46, 134, 95), width=6, head=22)
    d.text((bx1 - 24, by + 195), "R_A", fill=(36, 114, 78), font=fl)

    # Roller support at B
    d.ellipse([bx2 - 36, by + 22, bx2 + 36, by + 94], fill=(148, 163, 184), outline=(45, 58, 76), width=4)
    d.line([(bx2 - 65, by + 96), (bx2 + 65, by + 96)], fill=(45, 58, 76), width=5)
    d.text((bx2 + 56, by - 14), "B", fill=(30, 41, 59), font=ft)
    arrow(d, bx2, by + 185, bx2, by + 106, (46, 134, 95), width=6, head=22)
    d.text((bx2 - 24, by + 195), "R_B", fill=(36, 114, 78), font=fl)

    # Applied Point Load F at distance a
    fx = bx1 + int((a / L) * (bx2 - bx1))
    arrow(d, fx, by - 210, fx, by - 26, (210, 62, 54), width=8, head=26)
    d.text((fx - 76, by - 258), f"F = {F:.1f} kN", fill=(190, 42, 38), font=ft)

    # Dimension lines for a and (L - a)
    dy = by + 280
    d.line([(bx1, dy), (bx2, dy)], fill=(70, 80, 95), width=4)
    for xx in [bx1, fx, bx2]:
        d.line([(xx, dy - 18), (xx, dy + 18)], fill=(70, 80, 95), width=4)
    d.text(((bx1 + fx) // 2 - 58, dy + 20), f"a = {a:.1f} m", fill=(45, 55, 70), font=fl)
    d.text(((fx + bx2) // 2 - 72, dy + 20), f"b = {L - a:.1f} m", fill=(45, 55, 70), font=fl)
    d.text(((bx1 + bx2) // 2 - 90, dy + 72), f"Total Length L = {L:.1f} m", fill=(45, 55, 70), font=fs)

    im.resize((800, 460), Image.Resampling.LANCZOS).save(out_path, format="PNG")

def draw_inclined_plane(params, out_path):
    W, H = 1600, 920
    im = Image.new("RGB", (W, H), (255, 255, 255))
    d = ImageDraw.Draw(im)
    ft = load_font(34, bold=True)
    fl = load_font(28, bold=True)
    fs = load_font(26, bold=False)

    mass = float(params["mass_kg"])
    deg = float(params["angle_deg"])
    mu = float(params["mu"])

    d.rectangle([0, 0, W, 84], fill=(246, 241, 232))
    d.line([(0, 84), (W, 84)], fill=(215, 202, 184), width=3)
    d.text((40, 22), "Dynamics — Block Sliding Down a Rough Inclined Plane", fill=(42, 34, 28), font=ft)

    # Ramp triangle (visual angle clamped for clarity)
    rad = math.radians(max(18.0, min(42.0, deg)))
    x0, y0 = 260, 770
    base = 1040
    top_y = y0 - int(base * math.tan(rad))
    d.polygon([(x0, y0), (x0 + base, y0), (x0 + base, top_y)], fill=(236, 229, 218), outline=(55, 65, 81), width=5)

    # Block centered halfway up the slope
    ux, uy = math.cos(rad), -math.sin(rad)
    nx, ny = -math.sin(rad), -math.cos(rad)
    dist = 520
    bx, by = x0 + ux * dist, y0 + uy * dist
    bw, bh = 180, 120
    c1 = (bx - ux * bw / 2, by - uy * bw / 2)
    c2 = (bx + ux * bw / 2, by + uy * bw / 2)
    c3 = (c2[0] + nx * bh, c2[1] + ny * bh)
    c4 = (c1[0] + nx * bh, c1[1] + ny * bh)
    d.polygon([c1, c2, c3, c4], fill=(198, 226, 252), outline=(35, 58, 92), width=5)

    cx = (c1[0] + c2[0] + c3[0] + c4[0]) / 4
    cy = (c1[1] + c2[1] + c3[1] + c4[1]) / 4
    d.text((cx - 46, cy - 18), f"{mass:.1f} kg", fill=(25, 45, 75), font=fl)

    # Force vectors: Gravity mg, Normal N, Kinetic Friction f_k
    arrow(d, cx, cy, cx, cy + 210, (205, 58, 52), width=7, head=22)
    d.text((cx + 16, cy + 165), "mg", fill=(185, 42, 38), font=fl)
    arrow(d, cx, cy, cx + nx * 190, cy + ny * 190, (46, 134, 95), width=7, head=22)
    d.text((cx + nx * 210 - 20, cy + ny * 210 - 20), "N", fill=(36, 114, 78), font=fl)
    arrow(d, cx, cy, cx + ux * 170, cy + uy * 170, (217, 119, 6), width=7, head=22)
    d.text((cx + ux * 185, cy + uy * 185 - 24), f"f_k (mu={mu:.2f})", fill=(180, 88, 6), font=fl)

    # Angle arc & parameters box
    d.arc([x0 - 110, y0 - 110, x0 + 110, y0 + 110], -deg, 0, fill=(55, 65, 81), width=4)
    d.text((x0 + 128, y0 - 54), f"theta = {deg:.0f} deg", fill=(45, 55, 70), font=fl)
    d.text((220, 160), f"Given: m = {mass:.1f} kg, theta = {deg:.0f} deg, mu_k = {mu:.2f}, g = 9.81 m/s^2", fill=(45, 55, 70), font=fs)

    im.resize((800, 460), Image.Resampling.LANCZOS).save(out_path, format="PNG")

def main():
    if len(sys.argv) < 4:
        sys.exit(1)
    kind = sys.argv[1]
    params = json.loads(sys.argv[2])
    out_path = sys.argv[3]
    Path(out_path).parent.mkdir(parents=True, exist_ok=True)
    if kind == "piston_polytropic":
        draw_piston_polytropic(params, out_path)
    elif kind == "beam_point_load":
        draw_beam_point_load(params, out_path)
    else:
        draw_inclined_plane(params, out_path)

if __name__ == "__main__":
    main()
