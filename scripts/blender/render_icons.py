"""Headless Blender generator for Tabloom v2 — Flat 2D Cel-Shaded Aesthetic Assets.

Generates:
  - Main app icon (1024x1024 RGBA PNG) + Tauri desktop PNGs, Windows .ico, Android mipmaps
  - 14 cohesive flat 2D ink-outlined in-app studio icons (256x256 RGBA PNG)
  - A visual contact sheet for QA inspection

All geometry is rendered through a strict straight-on 2D orthographic camera
with flat emission shaders and crisp 2D ink-outlined silhouettes — zero 3D tilt
or side-wall extrusion.

Run headlessly:
  blender --background --python scripts/blender/render_icons.py
"""

import math
import os
import shutil
import bpy
import bmesh
from mathutils import Vector, Euler

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
REPO_ROOT = os.path.abspath(os.path.join(SCRIPT_DIR, "..", ".."))
OUT_ICONS_DIR = os.path.join(REPO_ROOT, "src", "lib", "assets", "icons")
OUT_TAURI_ICONS_DIR = os.path.join(REPO_ROOT, "src-tauri", "icons")
OUT_PREVIEW_DIR = os.path.join(REPO_ROOT, "assets", "v2-preview")

os.makedirs(OUT_ICONS_DIR, exist_ok=True)
os.makedirs(OUT_TAURI_ICONS_DIR, exist_ok=True)
os.makedirs(OUT_PREVIEW_DIR, exist_ok=True)

# Curated Aesthetic Palette — "Midnight Iris & Sakura Cream"
INK_HEX = "#18162B"

COLORS = {
    "ink": "#18162B",           # Deep plum-indigo outline & shadow
    "canvas": "#23213D",        # Midnight slate badge base
    "canvas_hi": "#302D52",     # Subtle inner frame
    "iris": "#7C8CFF",          # Primary electric periwinkle
    "iris_hi": "#B4BEFF",       # Soft periwinkle highlight
    "iris_lo": "#5C6BE0",       # Deeper periwinkle cel band
    "lavender": "#B69BFF",      # Soft pastel lavender
    "lavender_hi": "#DDD0FF",   # Lavender highlight
    "sakura": "#FF8FA3",        # Tasteful warm rose-blush accent
    "sakura_hi": "#FFC2CD",     # Sakura highlight
    "mint": "#6EE7C8",          # Soft seafoam mint
    "mint_hi": "#B5F7E5",       # Mint highlight
    "peach": "#FFC48C",         # Soft pastel apricot
    "cream": "#FAF6F0",         # Warm studio paper cream
    "cream_lo": "#EAE2D6",      # Warm cream cel shadow band
    "slate_mid": "#9499B8",     # Soft muted slate
}


def hex_to_linear_rgba(hex_str):
    h = hex_str.lstrip("#")
    r, g, b = [int(h[i : i + 2], 16) / 255.0 for i in (0, 2, 4)]

    def srgb_to_lin(c):
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4

    return (srgb_to_lin(r), srgb_to_lin(g), srgb_to_lin(b), 1.0)


def reset_scene(res_x=256, res_y=256, samples=16):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = samples
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.use_denoising = False
    scene.cycles.max_bounces = 1
    scene.cycles.transparent_max_bounces = 8

    scene.render.resolution_x = res_x
    scene.render.resolution_y = res_y
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "8"

    # Standard transform guarantees exact sRGB aesthetic colors without filmic dulling
    scene.view_settings.view_transform = "Standard"
    scene.view_settings.look = "None"
    scene.view_settings.exposure = 0.0
    scene.view_settings.gamma = 1.0
    return scene


def make_flat_mat(color_key):
    name = f"Mat_Flat_{color_key}"
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    nodes.clear()
    out = nodes.new("ShaderNodeOutputMaterial")
    emit = nodes.new("ShaderNodeEmission")
    emit.inputs["Color"].default_value = hex_to_linear_rgba(COLORS[color_key])
    emit.inputs["Strength"].default_value = 1.0
    links.new(emit.outputs["Emission"], out.inputs["Surface"])
    return mat


def add_flat_2d_camera(ortho_scale=2.8):
    """Strict straight-on 2D orthographic camera along +Y (zero 3D tilt)."""
    cam_data = bpy.data.cameras.new("Camera")
    cam_data.type = "ORTHO"
    cam_data.ortho_scale = ortho_scale
    cam_data.clip_start = 0.01
    cam_data.clip_end = 100.0
    cam_obj = bpy.data.objects.new("Camera", cam_data)
    bpy.context.scene.collection.objects.link(cam_obj)
    cam_obj.location = Vector((0.0, -5.0, 0.0))
    cam_obj.rotation_euler = Euler((math.pi / 2.0, 0.0, 0.0), "XYZ")
    bpy.context.scene.camera = cam_obj
    return cam_obj


def offset_polygon_2d(pts, delta):
    """Outward miter-clamped 2D polygon offset for crisp uniform ink outlines."""
    n = len(pts)
    # Ensure CCW winding
    area = 0.0
    for i in range(n):
        x1, z1 = pts[i]
        x2, z2 = pts[(i + 1) % n]
        area += x1 * z2 - x2 * z1
    if area < 0:
        pts = list(reversed(pts))

    out = []
    for i in range(n):
        p_prev = Vector(pts[(i - 1) % n])
        p_curr = Vector(pts[i])
        p_next = Vector(pts[(i + 1) % n])

        e1 = p_curr - p_prev
        e2 = p_next - p_curr
        if e1.length < 1e-6 or e2.length < 1e-6:
            out.append((p_curr.x, p_curr.y))
            continue
        e1.normalize()
        e2.normalize()
        # Outward normals for CCW polygon: (ey, -ex)
        n1 = Vector((e1.y, -e1.x))
        n2 = Vector((e2.y, -e2.x))
        bis = n1 + n2
        if bis.length < 1e-6:
            offset_vec = n1 * delta
        else:
            bis.normalize()
            denom = max(bis.dot(n1), 0.45)  # clamp sharp miters cleanly
            offset_vec = bis * (delta / denom)
        np = p_curr + offset_vec
        out.append((np.x, np.y))
    return out


def make_2d_mesh(name, pts_xz, y_layer, color_key, rotation_deg=0.0, center=(0.0, 0.0)):
    """Create a pure flat 2D face in the X-Z plane at depth y_layer."""
    bm = bmesh.new()
    verts = [bm.verts.new((x, 0.0, z)) for (x, z) in pts_xz]
    bm.faces.new(verts)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)

    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.location = Vector((center[0], y_layer, center[1]))
    obj.rotation_euler = Euler((0.0, math.radians(rotation_deg), 0.0), "XYZ")
    obj.data.materials.append(make_flat_mat(color_key))
    return obj


def add_outlined_2d(
    name,
    pts_xz,
    y_layer,
    color_key,
    outline=0.055,
    shadow_offset=None,
    rotation_deg=0.0,
    center=(0.0, 0.0),
):
    """Draw a flat 2D cel shape with crisp ink outline and optional 2D offset shadow."""
    if shadow_offset is not None:
        sx, sz = shadow_offset
        shadow_pts = offset_polygon_2d(pts_xz, outline) if outline > 0 else pts_xz
        make_2d_mesh(
            f"{name}_Shadow",
            shadow_pts,
            y_layer + 0.012,
            "ink",
            rotation_deg=rotation_deg,
            center=(center[0] + sx, center[1] + sz),
        )
    if outline > 0.0:
        out_pts = offset_polygon_2d(pts_xz, outline)
        make_2d_mesh(
            f"{name}_Ink",
            out_pts,
            y_layer + 0.005,
            "ink",
            rotation_deg=rotation_deg,
            center=center,
        )
    return make_2d_mesh(
        name,
        pts_xz,
        y_layer,
        color_key,
        rotation_deg=rotation_deg,
        center=center,
    )


def rounded_rect_pts(w, h, r, segs=14):
    r = min(r, w * 0.48, h * 0.48)
    pts = []
    corners = [
        (w / 2 - r, h / 2 - r, 0.0, math.pi / 2),
        (-w / 2 + r, h / 2 - r, math.pi / 2, math.pi),
        (-w / 2 + r, -h / 2 + r, math.pi, 3 * math.pi / 2),
        (w / 2 - r, -h / 2 + r, 3 * math.pi / 2, 2 * math.pi),
    ]
    for cx, cz, a0, a1 in corners:
        for i in range(segs + 1):
            a = a0 + (a1 - a0) * (i / segs)
            pts.append((cx + r * math.cos(a), cz + r * math.sin(a)))
    return pts


def circle_pts(r, segs=36):
    return [(r * math.cos(2 * math.pi * i / segs), r * math.sin(2 * math.pi * i / segs)) for i in range(segs)]


def tab_card_pts(w, h, r=0.12, tab_w=0.52, tab_h=0.20, tab_x=-0.34, segs=8):
    """Clean 2D browser tab card with rounded bottom/top corners and a smooth tab ear."""
    hw, hh = w / 2.0, h / 2.0
    margin = r + 0.08
    min_tx0 = -hw + margin
    max_tx1 = hw - margin
    tx0 = max(min_tx0, min(tab_x - tab_w / 2.0, max_tx1 - tab_w))
    tx1 = tx0 + tab_w
    tr = min(0.06, tab_h * 0.45)

    def arc(cx, cz, rad, a0, a1, n=segs):
        return [(cx + rad * math.cos(a0 + (a1 - a0) * i / n), cz + rad * math.sin(a0 + (a1 - a0) * i / n)) for i in range(n + 1)]

    pts = []
    # Top-right corner
    pts.extend(arc(hw - r, hh - r, r, 0.0, math.pi / 2))
    # Right side of tab ear
    pts.append((tx1 + 0.07, hh))
    pts.extend(arc(tx1 - tr, hh + tab_h - tr, tr, 0.0, math.pi / 2, 6))
    # Left side of tab ear
    pts.extend(arc(tx0 + tr, hh + tab_h - tr, tr, math.pi / 2, math.pi, 6))
    pts.append((tx0 - 0.07, hh))
    # Top-left corner (only if tab doesn't touch left edge)
    if tx0 - 0.07 > -hw + r:
        pts.extend(arc(-hw + r, hh - r, r, math.pi / 2, math.pi))
    else:
        pts.append((-hw, hh))
    # Bottom-left corner
    pts.extend(arc(-hw + r, -hh + r, r, math.pi, 3 * math.pi / 2))
    # Bottom-right corner
    pts.extend(arc(hw - r, -hh + r, r, 3 * math.pi / 2, 2 * math.pi))
    return pts


def ring_mesh(name, r_outer, r_inner, y_layer, color_key, segs=40, center=(0.0, 0.0)):
    bm = bmesh.new()
    outer_v = [bm.verts.new((r_outer * math.cos(2 * math.pi * i / segs), 0.0, r_outer * math.sin(2 * math.pi * i / segs))) for i in range(segs)]
    inner_v = [bm.verts.new((r_inner * math.cos(2 * math.pi * i / segs), 0.0, r_inner * math.sin(2 * math.pi * i / segs))) for i in range(segs)]
    for i in range(segs):
        j = (i + 1) % segs
        bm.faces.new((outer_v[i], outer_v[j], inner_v[j], inner_v[i]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.location = Vector((center[0], y_layer, center[1]))
    obj.data.materials.append(make_flat_mat(color_key))
    return obj


def render_to(filepath):
    bpy.context.scene.render.filepath = filepath
    bpy.ops.render.render(write_still=True)


# ---------------------------------------------------------------------------
# 1. MAIN APP ICON — Pure Flat 2D Cel-Shaded Aesthetic Emblem ("Tabloom")
# ---------------------------------------------------------------------------
def build_app_icon():
    reset_scene(res_x=1024, res_y=1024, samples=24)
    add_flat_2d_camera(ortho_scale=2.82)

    # Outer 2D Squircle Badge (Midnight Slate + crisp Plum-Indigo ink outline)
    badge = rounded_rect_pts(2.42, 2.42, 0.56, segs=20)
    add_outlined_2d("Badge", badge, y_layer=0.60, color_key="canvas", outline=0.075)

    # Subtle flat inner cel-border accent (Soft Plum Surface)
    inner = rounded_rect_pts(2.14, 2.14, 0.44, segs=18)
    make_2d_mesh("BadgeInner", inner, y_layer=0.56, color_key="canvas_hi")

    # Decorative subtle cel corner dots (studio craft touch)
    for idx, (dx, dz) in enumerate([(-0.82, 0.82), (0.82, -0.82)]):
        make_2d_mesh(f"CornerDot_{idx}", circle_pts(0.05, 16), y_layer=0.54, color_key="iris_lo", center=(dx, dz))

    # Back Tab Card — Soft Pastel Lavender (fanned top-right)
    tab_back = tab_card_pts(1.36, 0.88, r=0.14, tab_w=0.46, tab_h=0.19, tab_x=0.34)
    add_outlined_2d(
        "TabBack",
        tab_back,
        y_layer=0.42,
        color_key="lavender",
        outline=0.055,
        shadow_offset=(0.05, -0.05),
        center=(0.24, 0.34),
    )

    # Middle Tab Card — Electric Periwinkle Iris (centered)
    tab_mid = tab_card_pts(1.40, 0.90, r=0.14, tab_w=0.48, tab_h=0.20, tab_x=-0.02)
    add_outlined_2d(
        "TabMid",
        tab_mid,
        y_layer=0.28,
        color_key="iris",
        outline=0.055,
        shadow_offset=(0.05, -0.05),
        center=(0.0, 0.04),
    )

    # Front Tab Card — Warm Studio Cream (bottom-left hero card)
    tab_front = tab_card_pts(1.48, 0.96, r=0.15, tab_w=0.52, tab_h=0.21, tab_x=-0.38)
    add_outlined_2d(
        "TabFront",
        tab_front,
        y_layer=0.14,
        color_key="cream",
        outline=0.060,
        shadow_offset=(0.06, -0.06),
        center=(-0.18, -0.32),
    )

    # Subtle bottom cel-shadow strip inside Front Tab Card
    cel_band = rounded_rect_pts(1.36, 0.16, 0.06, segs=10)
    make_2d_mesh("FrontCelBand", cel_band, y_layer=0.12, color_key="cream_lo", center=(-0.18, -0.68))

    # Minimalist 2D window chrome dots on Front Tab header
    for idx, (col, dx) in enumerate([("sakura", -0.68), ("peach", -0.50), ("mint", -0.32)]):
        add_outlined_2d(
            f"Dot_{idx}",
            circle_pts(0.055, 20),
            y_layer=0.08,
            color_key=col,
            outline=0.025,
            center=(dx, -0.04),
        )

    # Sleek 2D woven "Loom" twin-thread bars inside Front Tab (Sakura Blush + Periwinkle + Mint)
    bar1 = rounded_rect_pts(0.88, 0.13, 0.065, segs=10)
    add_outlined_2d("LoomBar1", bar1, y_layer=0.07, color_key="sakura", outline=0.028, center=(-0.24, -0.30))

    bar2 = rounded_rect_pts(0.64, 0.13, 0.065, segs=10)
    add_outlined_2d("LoomBar2", bar2, y_layer=0.07, color_key="iris", outline=0.028, center=(-0.36, -0.52))

    # Smooth 4-point cel sparkle (superellipse |x|^0.55 + |z|^0.55 = r^0.55) — zero miter spikes
    spark_pts = []
    segs_sp = 48
    r_sp = 0.36
    exp = 2.8
    for i in range(segs_sp):
        a = 2.0 * math.pi * i / segs_sp
        ca, sa = math.cos(a), math.sin(a)
        x = math.copysign(abs(ca) ** exp, ca) * r_sp
        z = math.copysign(abs(sa) ** exp, sa) * r_sp
        spark_pts.append((x, z))
    add_outlined_2d(
        "Spark",
        spark_pts,
        y_layer=0.02,
        color_key="mint",
        outline=0.042,
        shadow_offset=(0.035, -0.035),
        center=(0.62, -0.56),
    )

    out_path = os.path.join(OUT_TAURI_ICONS_DIR, "icon.png")
    render_to(out_path)
    shutil.copy2(out_path, os.path.join(OUT_ICONS_DIR, "tabloom_logo.png"))
    return out_path


# ---------------------------------------------------------------------------
# 2. IN-APP STUDIO ICONS (14 cohesive flat 2D ink-outlined 256x256 PNGs)
# ---------------------------------------------------------------------------
def setup_icon_cam():
    reset_scene(res_x=256, res_y=256, samples=16)
    add_flat_2d_camera(ortho_scale=2.55)


def icon_deck():
    setup_icon_cam()
    t1 = tab_card_pts(1.38, 0.88, r=0.14, tab_w=0.46, tab_h=0.20, tab_x=0.32)
    add_outlined_2d("T1", t1, 0.25, "lavender", outline=0.075, center=(0.20, 0.22))
    t2 = tab_card_pts(1.44, 0.90, r=0.14, tab_w=0.48, tab_h=0.20, tab_x=-0.34)
    add_outlined_2d("T2", t2, 0.10, "iris", outline=0.075, shadow_offset=(0.05, -0.05), center=(-0.18, -0.22))
    line = rounded_rect_pts(0.84, 0.15, 0.07, 8)
    add_outlined_2d("Line", line, 0.02, "cream", outline=0.035, center=(-0.18, -0.32))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_deck.png"))


def icon_profiles():
    setup_icon_cam()
    back = tab_card_pts(1.56, 1.04, r=0.16, tab_w=0.58, tab_h=0.22, tab_x=-0.36)
    add_outlined_2d("FolderBack", back, 0.25, "lavender", outline=0.075, center=(0.0, 0.04))
    front = rounded_rect_pts(1.56, 0.82, 0.15, 12)
    add_outlined_2d("FolderFront", front, 0.12, "cream", outline=0.075, shadow_offset=(0.05, -0.05), center=(0.0, -0.14))
    pill = rounded_rect_pts(0.68, 0.16, 0.08, 8)
    add_outlined_2d("Pill", pill, 0.02, "sakura", outline=0.035, center=(0.0, -0.14))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_profiles.png"))


def icon_engine():
    setup_icon_cam()
    # Flat 2D 8-tooth precision studio gear
    pts = []
    teeth = 8
    r_out, r_in = 0.88, 0.66
    for i in range(teeth * 4):
        a = 2 * math.pi * i / (teeth * 4)
        rad = r_out if (i % 4 in (1, 2)) else r_in
        pts.append((rad * math.cos(a), rad * math.sin(a)))
    add_outlined_2d("Gear", pts, 0.20, "iris", outline=0.075, shadow_offset=(0.05, -0.05))
    add_outlined_2d("Hub", circle_pts(0.32, 24), 0.08, "peach", outline=0.065)
    make_2d_mesh("Hole", circle_pts(0.13, 18), 0.02, "ink")
    render_to(os.path.join(OUT_ICONS_DIR, "icon_engine.png"))


def icon_telemetry():
    setup_icon_cam()
    base = rounded_rect_pts(1.76, 1.38, 0.18, 12)
    add_outlined_2d("Frame", base, 0.25, "canvas_hi", outline=0.075, shadow_offset=(0.05, -0.05))
    for i, (x, h, col) in enumerate([(-0.46, 0.42, "mint"), (0.0, 0.72, "iris"), (0.46, 0.96, "sakura")]):
        bar = rounded_rect_pts(0.28, h, 0.07, 8)
        add_outlined_2d(f"Bar_{i}", bar, 0.10, col, outline=0.045, center=(x, -0.50 + h / 2.0))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_telemetry.png"))


def icon_logs():
    setup_icon_cam()
    sheet = rounded_rect_pts(1.38, 1.66, 0.18, 12)
    add_outlined_2d("Sheet", sheet, 0.25, "cream", outline=0.075, shadow_offset=(0.05, -0.05))
    for i, (z, w, col) in enumerate([(0.40, 0.88, "iris"), (0.04, 0.94, "mint"), (-0.32, 0.72, "sakura")]):
        ln = rounded_rect_pts(w, 0.15, 0.07, 8)
        add_outlined_2d(f"Ln_{i}", ln, 0.10, col, outline=0.038, center=(-0.48 + w / 2.0, z))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_logs.png"))


def icon_settings():
    setup_icon_cam()
    for i, (z, kx, col) in enumerate([(0.46, -0.30, "iris"), (0.0, 0.34, "sakura"), (-0.46, -0.10, "mint")]):
        track = rounded_rect_pts(1.56, 0.18, 0.09, 8)
        add_outlined_2d(f"Track_{i}", track, 0.22, "canvas_hi", outline=0.055, center=(0.0, z))
        add_outlined_2d(f"Knob_{i}", circle_pts(0.20, 22), 0.08, col, outline=0.055, center=(kx, z))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_settings.png"))


def icon_about():
    setup_icon_cam()
    add_outlined_2d("Disc", circle_pts(0.84, 36), 0.22, "iris", outline=0.075, shadow_offset=(0.05, -0.05))
    add_outlined_2d("Dot", circle_pts(0.13, 18), 0.08, "cream", outline=0.040, center=(0.0, 0.38))
    stem = rounded_rect_pts(0.22, 0.62, 0.09, 8)
    add_outlined_2d("Stem", stem, 0.08, "cream", outline=0.040, center=(0.0, -0.14))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_about.png"))


def icon_play():
    setup_icon_cam()
    tri = [(-0.56, 0.72), (-0.56, -0.72), (0.78, 0.0)]
    add_outlined_2d("Play", tri, 0.15, "mint", outline=0.085, shadow_offset=(0.05, -0.05))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_play.png"))


def icon_stop():
    setup_icon_cam()
    sq = rounded_rect_pts(1.34, 1.34, 0.24, 14)
    add_outlined_2d("Stop", sq, 0.15, "sakura", outline=0.085, shadow_offset=(0.05, -0.05))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_stop.png"))


def icon_pause():
    setup_icon_cam()
    for i, dx in enumerate([-0.36, 0.36]):
        b = rounded_rect_pts(0.42, 1.38, 0.12, 10)
        add_outlined_2d(f"P_{i}", b, 0.15, "peach", outline=0.080, shadow_offset=(0.05, -0.05), center=(dx, 0.0))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_pause.png"))


def icon_turbo():
    setup_icon_cam()
    bolt = [(0.12, 0.88), (-0.52, 0.04), (-0.02, 0.04), (-0.22, -0.88), (0.54, 0.12), (0.06, 0.12)]
    add_outlined_2d("Bolt", bolt, 0.15, "peach", outline=0.080, shadow_offset=(0.05, -0.05))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_turbo.png"))


def icon_cdp():
    setup_icon_cam()
    win = tab_card_pts(1.56, 0.98, r=0.14, tab_w=0.54, tab_h=0.22, tab_x=-0.34)
    add_outlined_2d("Win", win, 0.22, "iris", outline=0.075, shadow_offset=(0.05, -0.05), center=(0.0, 0.14))
    for i, (dx, col) in enumerate([(-0.48, "mint"), (0.0, "peach"), (0.48, "sakura")]):
        add_outlined_2d(f"Node_{i}", circle_pts(0.18, 20), 0.08, col, outline=0.055, center=(dx, -0.60))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_cdp.png"))


def icon_proxy():
    setup_icon_cam()
    shield = [(0.0, 0.86), (-0.70, 0.56), (-0.64, -0.14), (0.0, -0.84), (0.64, -0.14), (0.70, 0.56)]
    add_outlined_2d("Shield", shield, 0.22, "mint", outline=0.080, shadow_offset=(0.05, -0.05))
    add_outlined_2d("Core", circle_pts(0.24, 22), 0.08, "cream", outline=0.055, center=(0.0, 0.06))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_proxy.png"))


def icon_platform():
    setup_icon_cam()
    mon = rounded_rect_pts(1.36, 0.96, 0.14, 12)
    add_outlined_2d("Mon", mon, 0.24, "iris", outline=0.075, shadow_offset=(0.05, -0.05), center=(-0.22, 0.16))
    stand = rounded_rect_pts(0.56, 0.14, 0.06, 8)
    add_outlined_2d("Stand", stand, 0.24, "lavender", outline=0.050, center=(-0.22, -0.44))
    ph = rounded_rect_pts(0.58, 1.02, 0.12, 10)
    add_outlined_2d("Phone", ph, 0.10, "mint", outline=0.070, shadow_offset=(0.04, -0.04), center=(0.54, -0.18))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_platform.png"))


def generate_platform_icon_sizes(master_png):
    """Derive all Tauri desktop, Windows .ico, and Android mipmap icon sizes from master PNG."""
    from PIL import Image

    img = Image.open(master_png).convert("RGBA")

    desktop_sizes = {
        "32x32.png": 32,
        "128x128.png": 128,
        "128x128@2x.png": 256,
        "Square30x30Logo.png": 30,
        "Square44x44Logo.png": 44,
        "Square71x71Logo.png": 71,
        "Square89x89Logo.png": 89,
        "Square107x107Logo.png": 107,
        "Square142x142Logo.png": 142,
        "Square150x150Logo.png": 150,
        "Square284x284Logo.png": 284,
        "Square310x310Logo.png": 310,
        "StoreLogo.png": 50,
    }
    for fname, sz in desktop_sizes.items():
        img.resize((sz, sz), Image.Resampling.LANCZOS).save(os.path.join(OUT_TAURI_ICONS_DIR, fname))

    img.save(
        os.path.join(OUT_TAURI_ICONS_DIR, "icon.ico"),
        format="ICO",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )

    android_mipmaps = {
        "mipmap-mdpi": 48,
        "mipmap-hdpi": 72,
        "mipmap-xhdpi": 96,
        "mipmap-xxhdpi": 144,
        "mipmap-xxxhdpi": 192,
    }
    for folder, sz in android_mipmaps.items():
        d = os.path.join(OUT_TAURI_ICONS_DIR, "android", folder)
        os.makedirs(d, exist_ok=True)
        resized = img.resize((sz, sz), Image.Resampling.LANCZOS)
        resized.save(os.path.join(d, "ic_launcher.png"))
        resized.save(os.path.join(d, "ic_launcher_round.png"))
        resized.save(os.path.join(d, "ic_launcher_foreground.png"))


def build_contact_sheet():
    from PIL import Image, ImageDraw

    icon_names = [
        "tabloom_logo.png",
        "icon_deck.png",
        "icon_profiles.png",
        "icon_engine.png",
        "icon_telemetry.png",
        "icon_logs.png",
        "icon_settings.png",
        "icon_about.png",
        "icon_play.png",
        "icon_stop.png",
        "icon_pause.png",
        "icon_turbo.png",
        "icon_cdp.png",
        "icon_proxy.png",
        "icon_platform.png",
    ]
    cols, rows = 5, 3
    cell = 200
    pad = 24
    sheet = Image.new("RGBA", (cols * cell + pad * 2, rows * cell + pad * 2 + 40), (24, 22, 43, 255))
    draw = ImageDraw.Draw(sheet)
    draw.text((pad, 14), "Tabloom v2 - Flat 2D Aesthetic Studio Icons (Headless Blender)", fill=(250, 246, 240, 255))

    for idx, fname in enumerate(icon_names):
        r, c = divmod(idx, cols)
        x = pad + c * cell
        y = pad + 36 + r * cell
        draw.rounded_rectangle([x + 8, y + 8, x + cell - 8, y + cell - 8], radius=16, fill=(35, 33, 61, 255), outline=(124, 140, 255, 110), width=2)
        im = Image.open(os.path.join(OUT_ICONS_DIR, fname)).convert("RGBA").resize((132, 132), Image.Resampling.LANCZOS)
        sheet.alpha_composite(im, (x + (cell - 132) // 2, y + 18))
        label = fname.replace("icon_", "").replace(".png", "")
        draw.text((x + 18, y + cell - 30), label, fill=(221, 208, 255, 255))

    out = os.path.join(OUT_PREVIEW_DIR, "icons_contact_sheet.png")
    sheet.save(out)
    return out


def main():
    master = build_app_icon()
    for fn in [
        icon_deck,
        icon_profiles,
        icon_engine,
        icon_telemetry,
        icon_logs,
        icon_settings,
        icon_about,
        icon_play,
        icon_stop,
        icon_pause,
        icon_turbo,
        icon_cdp,
        icon_proxy,
        icon_platform,
    ]:
        fn()
    generate_platform_icon_sizes(master)
    sheet = build_contact_sheet()
    print(f"Rendered master icon: {master}")
    print(f"Rendered contact sheet: {sheet}")


if __name__ == "__main__":
    main()
