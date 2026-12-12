"""Headless Blender generator for Tabloom v2 — Studio-Grade Flat 2D Cel-Outlined Assets.

Architecture:
  - Strict straight-on 2D orthographic camera (zero 3D perspective/tilt).
  - Native Blender 2D Cubic Bezier & high-res smooth splines (resolution_u = 48).
  - Mathematically uniform, kink-free 2D ink outlines via Blender Curve `bevel_depth`
    (exact Minkowski sum Shape ⊕ Disk(stroke_w)) behind each filled 2D curve —
    eliminating all polygon miter spikes, concave kinks, and uneven stroke widths.
  - Curated aesthetic palette: Midnight Iris & Sakura Cream.

Run headlessly:
  blender --background --python scripts/blender/render_icons.py
"""

import math
import os
import shutil
import bpy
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
COLORS = {
    "ink": "#18162B",           # Deep plum-indigo outline & crisp graphic shadow
    "canvas": "#23213D",        # Midnight slate badge base
    "canvas_hi": "#2E2B4F",     # Subtle concentric inner frame
    "iris": "#7C8CFF",          # Primary electric periwinkle
    "iris_lo": "#5C6BE0",       # Deeper periwinkle accent
    "lavender": "#B69BFF",      # Soft pastel lavender
    "sakura": "#FF8FA3",        # Tasteful warm rose-blush accent
    "mint": "#6EE7C8",          # Soft seafoam mint
    "peach": "#FFC48C",         # Soft pastel apricot
    "cream": "#FAF6F0",         # Warm studio paper cream
}


def hex_to_linear_rgba(hex_str):
    h = hex_str.lstrip("#")
    r, g, b = [int(h[i : i + 2], 16) / 255.0 for i in (0, 2, 4)]

    def srgb_to_lin(c):
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4

    return (srgb_to_lin(r), srgb_to_lin(g), srgb_to_lin(b), 1.0)


def reset_scene(res_x=256, res_y=256, samples=32):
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
    """Strict straight-on 2D orthographic camera looking along +Y (zero 3D tilt)."""
    cam_data = bpy.data.cameras.new("Camera")
    cam_data.type = "ORTHO"
    cam_data.ortho_scale = ortho_scale
    cam_data.clip_start = 0.01
    cam_data.clip_end = 100.0
    cam_obj = bpy.data.objects.new("Camera", cam_data)
    bpy.context.scene.collection.objects.link(cam_obj)
    cam_obj.location = Vector((0.0, -10.0, 0.0))
    cam_obj.rotation_euler = Euler((math.pi / 2.0, 0.0, 0.0), "XYZ")
    bpy.context.scene.camera = cam_obj
    return cam_obj


# ---------------------------------------------------------------------------
# SMOOTH 2D BEZIER & POLY-SPLINE ENGINE WITH EXACT UNIFORM BEVEL_DEPTH OUTLINES
# ---------------------------------------------------------------------------
def _create_curve_obj(name, pts_2d, y_layer, color_key, bevel_depth=0.0, center=(0.0, 0.0), bezier_spec=None):
    """Create a 2D filled Blender Curve in the X-Z plane (rotated from local X-Y).

    When `bevel_depth > 0`, Blender sweeps an exact circular tube of radius `bevel_depth`
    around the curve boundary + fills the interior, creating a mathematically uniform,
    round-joined 2D outline with zero kinks or miter spikes on any shape.
    """
    cdata = bpy.data.curves.new(name=f"{name}_Curve", type="CURVE")
    cdata.dimensions = "2D"
    cdata.fill_mode = "BOTH"
    cdata.resolution_u = 48
    if bevel_depth > 0.0:
        cdata.bevel_depth = bevel_depth
        cdata.bevel_resolution = 10
        cdata.use_fill_caps = True

    if bezier_spec is not None:
        spline = cdata.splines.new("BEZIER")
        spline.bezier_points.add(len(bezier_spec) - 1)
        for i, (co, hl, hr) in enumerate(bezier_spec):
            bp = spline.bezier_points[i]
            bp.co = (co[0], co[1], 0.0)
            bp.handle_left_type = "FREE"
            bp.handle_right_type = "FREE"
            bp.handle_left = (hl[0], hl[1], 0.0)
            bp.handle_right = (hr[0], hr[1], 0.0)
        spline.use_cyclic_u = True
    else:
        spline = cdata.splines.new("POLY")
        spline.points.add(len(pts_2d) - 1)
        for i, (x, z) in enumerate(pts_2d):
            spline.points[i].co = (x, z, 0.0, 1.0)
        spline.use_cyclic_u = True

    obj = bpy.data.objects.new(name, cdata)
    bpy.context.scene.collection.objects.link(obj)
    # Local X-Y plane rotated +90 deg around X -> world X-Z plane facing -Y camera
    obj.rotation_euler = Euler((math.pi / 2.0, 0.0, 0.0), "XYZ")
    obj.location = Vector((center[0], y_layer, center[1]))
    obj.data.materials.append(make_flat_mat(color_key))
    return obj


def add_2d_shape(
    name,
    pts_2d=None,
    y_layer=0.0,
    color_key="iris",
    stroke=0.055,
    shadow=None,
    center=(0.0, 0.0),
    bezier_spec=None,
):
    """Render a razor-smooth flat 2D shape with exact uniform ink outline & optional 2D shadow."""
    # Because bevel_depth extends by `stroke` in +Y and -Y, place outline at y_layer + stroke + 0.02
    # so the front flat fill at y_layer ALWAYS cleanly occludes the inner half of the stroke tube.
    if shadow is not None:
        sx, sz = shadow
        _create_curve_obj(
            f"{name}_Shadow",
            pts_2d,
            y_layer=y_layer + stroke + 0.06,
            color_key="ink",
            bevel_depth=stroke,
            center=(center[0] + sx, center[1] + sz),
            bezier_spec=bezier_spec,
        )
    if stroke > 0.0:
        _create_curve_obj(
            f"{name}_Ink",
            pts_2d,
            y_layer=y_layer + stroke + 0.015,
            color_key="ink",
            bevel_depth=stroke,
            center=center,
            bezier_spec=bezier_spec,
        )
    return _create_curve_obj(
        name,
        pts_2d,
        y_layer=y_layer,
        color_key=color_key,
        bevel_depth=0.0,
        center=center,
        bezier_spec=bezier_spec,
    )


# ---------------------------------------------------------------------------
# SMOOTH GEOMETRY PRIMITIVES (G1/G2 CONTINUOUS — ZERO JAGGED CORNERS)
# ---------------------------------------------------------------------------
def squircle_pts(half_size=1.2, power=4.4, segs=128):
    """Smooth G2-continuous Apple/studio squircle."""
    pts = []
    inv_p = 2.0 / power
    for i in range(segs):
        a = 2.0 * math.pi * i / segs
        ca, sa = math.cos(a), math.sin(a)
        x = math.copysign(abs(ca) ** inv_p, ca) * half_size
        z = math.copysign(abs(sa) ** inv_p, sa) * half_size
        pts.append((x, z))
    return pts


def rounded_rect_pts(w, h, r, segs=24):
    r = min(r, w * 0.49, h * 0.49)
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


def circle_pts(r, segs=64):
    return [(r * math.cos(2 * math.pi * i / segs), r * math.sin(2 * math.pi * i / segs)) for i in range(segs)]


def smooth_polygon_pts(vertices, fillet_r=0.08, segs=12):
    """Round every corner of an arbitrary 2D polygon with tangent circular arcs."""
    n = len(vertices)
    out = []
    for i in range(n):
        p_prev = Vector(vertices[(i - 1) % n])
        p_curr = Vector(vertices[i])
        p_next = Vector(vertices[(i + 1) % n])

        v1 = p_prev - p_curr
        v2 = p_next - p_curr
        len1, len2 = v1.length, v2.length
        if len1 < 1e-6 or len2 < 1e-6:
            out.append((p_curr.x, p_curr.y))
            continue
        u1 = v1 / len1
        u2 = v2 / len2
        dot = max(-0.999, min(0.999, u1.dot(u2)))
        half_angle = math.acos(dot) / 2.0
        tan_ha = math.tan(half_angle)
        if tan_ha < 1e-4:
            out.append((p_curr.x, p_curr.y))
            continue
        max_dist = min(len1, len2) * 0.45
        dist = min(fillet_r / tan_ha, max_dist)
        actual_r = dist * tan_ha

        t1 = p_curr + u1 * dist
        t2 = p_curr + u2 * dist
        bis = (u1 + u2)
        if bis.length < 1e-6:
            out.append((p_curr.x, p_curr.y))
            continue
        bis.normalize()
        center = p_curr + bis * (actual_r / math.sin(half_angle))

        a1 = math.atan2(t1.y - center.y, t1.x - center.x)
        a2 = math.atan2(t2.y - center.y, t2.x - center.x)
        # Shortest angular sweep from a1 to a2
        da = (a2 - a1 + math.pi) % (2 * math.pi) - math.pi
        for s in range(segs + 1):
            a = a1 + da * (s / segs)
            out.append((center.x + actual_r * math.cos(a), center.y + actual_r * math.sin(a)))
    return out


def smooth_tab_card_pts(w, h, r=0.14, tab_w=0.52, tab_h=0.22, tab_x=-0.34):
    """Browser tab card where EVERY corner — including concave tab-ear bases — is smoothly filleted."""
    hw, hh = w / 2.0, h / 2.0
    margin = r + 0.10
    tx0 = max(-hw + margin, min(tab_x - tab_w / 2.0, hw - margin - tab_w))
    tx1 = tx0 + tab_w
    slope = 0.06
    raw = [
        (hw, -hh),
        (hw, hh),
        (tx1 + slope, hh),
        (tx1, hh + tab_h),
        (tx0, hh + tab_h),
        (tx0 - slope, hh),
        (-hw, hh),
        (-hw, -hh),
    ]
    # Use smooth tangent fillets on all 8 vertices (outer corners AND concave ear transitions)
    return smooth_polygon_pts(raw, fillet_r=min(r, tab_h * 0.42), segs=14)


def smooth_sparkle_pts(r=0.34, tip_r=0.045, waist=0.115):
    """4-point cel sparkle with smoothly rounded tips (G1-continuous, zero acute miter spikes)."""
    pts = []
    # 4 outer tips at 90 deg intervals, each rounded with a semicircle of radius tip_r,
    # connected by smooth concave quadratic arcs through the 4 diagonal waist points.
    angles = [math.pi / 2, 0.0, -math.pi / 2, math.pi]
    for idx in range(4):
        a = angles[idx]
        a_next = angles[(idx + 1) % 4]
        # Tip arc center sits slightly inward from r
        tcx = (r - tip_r) * math.cos(a)
        tcz = (r - tip_r) * math.sin(a)
        # Sweep 120 deg smoothly around the rounded tip (clockwise: a+60deg -> a-60deg)
        for s in range(11):
            ang = a + math.radians(65) - math.radians(130) * (s / 10.0)
            pts.append((tcx + tip_r * math.cos(ang), tcz + tip_r * math.sin(ang)))
        # Concave quadratic Bezier from end of this tip to start of next tip, pulled toward waist
        p0 = Vector(pts[-1])
        next_tcx = (r - tip_r) * math.cos(a_next)
        next_tcz = (r - tip_r) * math.sin(a_next)
        next_start_ang = a_next + math.radians(65)
        p2 = Vector((next_tcx + tip_r * math.cos(next_start_ang), next_tcz + tip_r * math.sin(next_start_ang)))
        mid_a = a - math.pi / 4.0
        p1 = Vector((waist * math.cos(mid_a), waist * math.sin(mid_a)))
        for s in range(1, 12):
            t = s / 12.0
            q = (1 - t) ** 2 * p0 + 2 * (1 - t) * t * p1 + t ** 2 * p2
            pts.append((q.x, q.y))
    return pts


def render_to(filepath):
    bpy.context.scene.render.filepath = filepath
    bpy.ops.render.render(write_still=True)


# ---------------------------------------------------------------------------
# 1. MAIN APP ICON — Pure Flat 2D Studio-Grade Emblem ("Tabloom")
# ---------------------------------------------------------------------------
def build_app_icon():
    reset_scene(res_x=1024, res_y=1024, samples=32)
    add_flat_2d_camera(ortho_scale=2.84)

    # 1. Outer G2-Smooth Squircle Badge (Midnight Slate + uniform Deep Plum-Indigo outline)
    add_2d_shape("Badge", squircle_pts(1.22, power=4.4), y_layer=2.40, color_key="canvas", stroke=0.065)

    # 2. Concentric Inner Frame (subtle tonal depth, zero clutter)
    add_2d_shape("BadgeInner", squircle_pts(1.06, power=4.4), y_layer=2.20, color_key="canvas_hi", stroke=0.0)

    # 3. Back Tab Card — Soft Lavender
    tab_back = smooth_tab_card_pts(1.36, 0.88, r=0.14, tab_w=0.46, tab_h=0.20, tab_x=0.30)
    add_2d_shape("TabBack", tab_back, y_layer=1.60, color_key="lavender", stroke=0.052, shadow=(0.045, -0.045), center=(0.24, 0.34))

    # 4. Middle Tab Card — Periwinkle Iris
    tab_mid = smooth_tab_card_pts(1.40, 0.90, r=0.14, tab_w=0.48, tab_h=0.20, tab_x=0.0)
    add_2d_shape("TabMid", tab_mid, y_layer=1.00, color_key="iris", stroke=0.052, shadow=(0.045, -0.045), center=(0.02, 0.02))

    # 5. Front Hero Tab Card — Warm Studio Cream
    tab_front = smooth_tab_card_pts(1.48, 0.96, r=0.15, tab_w=0.52, tab_h=0.21, tab_x=-0.34)
    add_2d_shape("TabFront", tab_front, y_layer=0.40, color_key="cream", stroke=0.056, shadow=(0.05, -0.05), center=(-0.18, -0.32))

    # 6. Minimalist Window Dots on Front Tab (Sakura, Peach, Mint)
    for idx, (col, dx) in enumerate([("sakura", -0.66), ("peach", -0.48), ("mint", -0.30)]):
        add_2d_shape(f"Dot_{idx}", circle_pts(0.056), y_layer=0.22, color_key=col, stroke=0.024, center=(dx, -0.04))

    # 7. Clean Woven Loom Bars inside Front Tab (Sakura Blush + Periwinkle Iris)
    add_2d_shape("LoomBar1", rounded_rect_pts(0.92, 0.14, 0.07), y_layer=0.22, color_key="sakura", stroke=0.026, center=(-0.22, -0.30))
    add_2d_shape("LoomBar2", rounded_rect_pts(0.66, 0.14, 0.07), y_layer=0.22, color_key="iris", stroke=0.026, center=(-0.35, -0.54))

    # 8. Silky Round-Tipped 4-Point Sparkle Accent (Mint Mist) — zero miter needles
    add_2d_shape(
        "Spark",
        pts_2d=smooth_sparkle_pts(r=0.34, tip_r=0.048, waist=0.11),
        y_layer=0.02,
        color_key="mint",
        stroke=0.045,
        shadow=(0.032, -0.032),
        center=(0.62, -0.56),
    )

    out_path = os.path.join(OUT_TAURI_ICONS_DIR, "icon.png")
    render_to(out_path)
    shutil.copy2(out_path, os.path.join(OUT_ICONS_DIR, "tabloom_logo.png"))
    return out_path


# ---------------------------------------------------------------------------
# 2. IN-APP STUDIO ICONS (14 razor-smooth flat 2D ink-outlined 256x256 PNGs)
# ---------------------------------------------------------------------------
def setup_icon_cam():
    reset_scene(res_x=256, res_y=256, samples=24)
    add_flat_2d_camera(ortho_scale=2.55)


def icon_deck():
    setup_icon_cam()
    t1 = smooth_tab_card_pts(1.36, 0.86, r=0.14, tab_w=0.46, tab_h=0.20, tab_x=0.28)
    add_2d_shape("T1", t1, 1.00, "lavender", stroke=0.068, center=(0.20, 0.22))
    t2 = smooth_tab_card_pts(1.42, 0.90, r=0.14, tab_w=0.48, tab_h=0.20, tab_x=-0.30)
    add_2d_shape("T2", t2, 0.40, "iris", stroke=0.068, shadow=(0.04, -0.04), center=(-0.18, -0.22))
    add_2d_shape("Line", rounded_rect_pts(0.82, 0.15, 0.075), 0.15, "cream", stroke=0.032, center=(-0.18, -0.32))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_deck.png"))


def icon_profiles():
    setup_icon_cam()
    back = smooth_tab_card_pts(1.56, 1.04, r=0.16, tab_w=0.56, tab_h=0.22, tab_x=-0.34)
    add_2d_shape("FolderBack", back, 1.00, "lavender", stroke=0.068, center=(0.0, 0.04))
    add_2d_shape("FolderFront", rounded_rect_pts(1.56, 0.82, 0.16), 0.45, "cream", stroke=0.068, shadow=(0.04, -0.04), center=(0.0, -0.14))
    add_2d_shape("Pill", rounded_rect_pts(0.68, 0.16, 0.08), 0.18, "sakura", stroke=0.032, center=(0.0, -0.14))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_profiles.png"))


def icon_engine():
    setup_icon_cam()
    # Smoothly filleted 8-tooth precision studio gear
    raw = []
    teeth = 8
    r_out, r_in = 0.88, 0.65
    for i in range(teeth * 4):
        a = 2 * math.pi * i / (teeth * 4)
        rad = r_out if (i % 4 in (1, 2)) else r_in
        raw.append((rad * math.cos(a), rad * math.sin(a)))
    gear_pts = smooth_polygon_pts(raw, fillet_r=0.05, segs=8)
    add_2d_shape("Gear", gear_pts, 0.80, "iris", stroke=0.068, shadow=(0.04, -0.04))
    add_2d_shape("Hub", circle_pts(0.34), 0.35, "peach", stroke=0.055)
    add_2d_shape("Hole", circle_pts(0.14), 0.10, "ink", stroke=0.0)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_engine.png"))


def icon_telemetry():
    setup_icon_cam()
    add_2d_shape("Frame", rounded_rect_pts(1.76, 1.38, 0.22), 0.90, "canvas_hi", stroke=0.068, shadow=(0.04, -0.04))
    for i, (x, h, col) in enumerate([(-0.46, 0.42, "mint"), (0.0, 0.72, "iris"), (0.46, 0.96, "sakura")]):
        add_2d_shape(f"Bar_{i}", rounded_rect_pts(0.28, h, 0.08), 0.30, col, stroke=0.042, center=(x, -0.50 + h / 2.0))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_telemetry.png"))


def icon_logs():
    setup_icon_cam()
    add_2d_shape("Sheet", rounded_rect_pts(1.38, 1.66, 0.22), 0.90, "cream", stroke=0.068, shadow=(0.04, -0.04))
    for i, (z, w, col) in enumerate([(0.40, 0.86, "iris"), (0.04, 0.92, "mint"), (-0.32, 0.70, "sakura")]):
        add_2d_shape(f"Ln_{i}", rounded_rect_pts(w, 0.16, 0.08), 0.30, col, stroke=0.036, center=(-0.47 + w / 2.0, z))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_logs.png"))


def icon_settings():
    setup_icon_cam()
    for i, (z, kx, col) in enumerate([(0.46, -0.30, "iris"), (0.0, 0.34, "sakura"), (-0.46, -0.10, "mint")]):
        add_2d_shape(f"Track_{i}", rounded_rect_pts(1.56, 0.18, 0.09), 0.80, "canvas_hi", stroke=0.050, center=(0.0, z))
        add_2d_shape(f"Knob_{i}", circle_pts(0.20), 0.30, col, stroke=0.052, center=(kx, z))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_settings.png"))


def icon_about():
    setup_icon_cam()
    add_2d_shape("Disc", circle_pts(0.84), 0.80, "iris", stroke=0.068, shadow=(0.04, -0.04))
    add_2d_shape("Dot", circle_pts(0.13), 0.30, "cream", stroke=0.038, center=(0.0, 0.38))
    add_2d_shape("Stem", rounded_rect_pts(0.22, 0.62, 0.11), 0.30, "cream", stroke=0.038, center=(0.0, -0.14))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_about.png"))


def icon_play():
    setup_icon_cam()
    tri = smooth_polygon_pts([(-0.54, 0.72), (-0.54, -0.72), (0.76, 0.0)], fillet_r=0.14, segs=16)
    add_2d_shape("Play", tri, 0.50, "mint", stroke=0.072, shadow=(0.04, -0.04))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_play.png"))


def icon_stop():
    setup_icon_cam()
    add_2d_shape("Stop", rounded_rect_pts(1.34, 1.34, 0.28), 0.50, "sakura", stroke=0.072, shadow=(0.04, -0.04))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_stop.png"))


def icon_pause():
    setup_icon_cam()
    for i, dx in enumerate([-0.36, 0.36]):
        add_2d_shape(f"P_{i}", rounded_rect_pts(0.42, 1.38, 0.15), 0.50, "peach", stroke=0.070, shadow=(0.04, -0.04), center=(dx, 0.0))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_pause.png"))


def icon_turbo():
    setup_icon_cam()
    bolt = smooth_polygon_pts(
        [(0.12, 0.86), (-0.52, 0.04), (-0.02, 0.04), (-0.20, -0.86), (0.54, 0.12), (0.06, 0.12)],
        fillet_r=0.06,
        segs=10,
    )
    add_2d_shape("Bolt", bolt, 0.50, "peach", stroke=0.068, shadow=(0.04, -0.04))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_turbo.png"))


def icon_cdp():
    setup_icon_cam()
    win = smooth_tab_card_pts(1.56, 0.98, r=0.14, tab_w=0.52, tab_h=0.22, tab_x=-0.30)
    add_2d_shape("Win", win, 0.80, "iris", stroke=0.068, shadow=(0.04, -0.04), center=(0.0, 0.16))
    for i, (dx, col) in enumerate([(-0.48, "mint"), (0.0, "peach"), (0.48, "sakura")]):
        add_2d_shape(f"Node_{i}", circle_pts(0.18), 0.30, col, stroke=0.052, center=(dx, -0.60))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_cdp.png"))


def icon_proxy():
    setup_icon_cam()
    shield = smooth_polygon_pts(
        [(0.0, 0.86), (-0.70, 0.56), (-0.64, -0.14), (0.0, -0.84), (0.64, -0.14), (0.70, 0.56)],
        fillet_r=0.12,
        segs=12,
    )
    add_2d_shape("Shield", shield, 0.80, "mint", stroke=0.070, shadow=(0.04, -0.04))
    add_2d_shape("Core", circle_pts(0.24), 0.30, "cream", stroke=0.052, center=(0.0, 0.06))
    render_to(os.path.join(OUT_ICONS_DIR, "icon_proxy.png"))


def icon_platform():
    setup_icon_cam()
    add_2d_shape("Mon", rounded_rect_pts(1.36, 0.96, 0.16), 0.90, "iris", stroke=0.068, shadow=(0.04, -0.04), center=(-0.22, 0.16))
    add_2d_shape("Stand", rounded_rect_pts(0.56, 0.14, 0.07), 0.90, "lavender", stroke=0.048, center=(-0.22, -0.44))
    add_2d_shape("Phone", rounded_rect_pts(0.58, 1.02, 0.14), 0.35, "mint", stroke=0.064, shadow=(0.035, -0.035), center=(0.54, -0.18))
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
    draw.text((pad, 14), "Tabloom v2 - Smooth Bezier Flat 2D Studio Icons (Headless Blender)", fill=(250, 246, 240, 255))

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
