"""Headless Blender generator for Tabloom v2 Cel-Shaded Studio Instrument assets.

Generates:
  - Main app icon (1024x1024 RGBA PNG) + Tauri/Android icon sizes
  - 14 cohesive 2D-looking cel-shaded + bold-ink-outlined in-app studio icons (256x256 RGBA PNG)
  - A visual contact sheet for QA inspection

Run headlessly:
  blender --background --python scripts/blender/render_icons.py
"""

import math
import os
import sys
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

# Unified Cel-Shaded Studio Instrument Palette (sRGB hex)
INK_HEX = "#111622"

PALETTE = {
    "chassis": ("#2C3A57", "#1D273D", "#41547A"),       # base, shadow, highlight
    "cyan": ("#38BDF8", "#0284C7", "#BAE6FD"),          # primary electric cyan
    "teal": ("#2DD4BF", "#0D9488", "#99F6E4"),          # studio teal
    "coral": ("#FB7185", "#E11D48", "#FECDD3"),         # crimson/coral accent
    "amber": ("#FBBF24", "#D97706", "#FDE68A"),         # studio amber LED
    "emerald": ("#34D399", "#059669", "#A7F3D0"),       # active/go green
    "paper": ("#F1F5F9", "#CBD5E1", "#FFFFFF"),         # crisp studio ivory
    "slate": ("#64748B", "#475569", "#94A3B8"),         # instrument metal
    "violet": ("#A78BFA", "#7C3AED", "#DDD6FE"),        # accent purple
    "navy_deep": ("#1E293B", "#0F172A", "#334155"),     # dark panel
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
    scene.cycles.max_bounces = 2
    scene.cycles.transparent_max_bounces = 8

    scene.render.resolution_x = res_x
    scene.render.resolution_y = res_y
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "8"

    # Standard view transform preserves exact sRGB cel colors without filmic desaturation
    scene.view_settings.view_transform = "Standard"
    scene.view_settings.look = "None"
    scene.view_settings.exposure = 0.0
    scene.view_settings.gamma = 1.0
    return scene


def make_ink_material(name="Mat_Ink", hex_color=INK_HEX):
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    nodes.clear()

    out = nodes.new("ShaderNodeOutputMaterial")
    geom = nodes.new("ShaderNodeNewGeometry")
    trans = nodes.new("ShaderNodeBsdfTransparent")
    emit = nodes.new("ShaderNodeEmission")
    emit.inputs["Color"].default_value = hex_to_linear_rgba(hex_color)
    emit.inputs["Strength"].default_value = 1.0

    # Solidify with flip_normals renders only backfaces as a clean crisp silhouette outline
    mix = nodes.new("ShaderNodeMixShader")
    links.new(geom.outputs["Backfacing"], mix.inputs["Fac"])
    links.new(emit.outputs["Emission"], mix.inputs[1])
    links.new(trans.outputs["BSDF"], mix.inputs[2])
    links.new(mix.outputs["Shader"], out.inputs["Surface"])
    return mat


def make_solid_ink_material(name="Mat_SolidInk", hex_color=INK_HEX):
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    nodes.clear()
    out = nodes.new("ShaderNodeOutputMaterial")
    emit = nodes.new("ShaderNodeEmission")
    emit.inputs["Color"].default_value = hex_to_linear_rgba(hex_color)
    emit.inputs["Strength"].default_value = 1.0
    links.new(emit.outputs["Emission"], out.inputs["Surface"])
    return mat


def make_cel_material(key, light_dir=(-0.45, -0.75, 0.48)):
    name = f"Mat_Cel_{key}"
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    base_hex, shadow_hex, hi_hex = PALETTE[key]
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    nodes.clear()

    out = nodes.new("ShaderNodeOutputMaterial")
    geom = nodes.new("ShaderNodeNewGeometry")

    # Dot(Normal, NormalizedLightDir) -> [-1, 1] -> MapRange [0, 1] -> Constant 3-band ColorRamp -> Emission
    ld = Vector(light_dir).normalized()
    dot = nodes.new("ShaderNodeVectorMath")
    dot.operation = "DOT_PRODUCT"
    dot.inputs[1].default_value = (ld.x, ld.y, ld.z)

    map_r = nodes.new("ShaderNodeMapRange")
    map_r.inputs["From Min"].default_value = -1.0
    map_r.inputs["From Max"].default_value = 1.0
    map_r.inputs["To Min"].default_value = 0.0
    map_r.inputs["To Max"].default_value = 1.0

    ramp = nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.interpolation = "CONSTANT"
    elems = ramp.color_ramp.elements
    elems[0].position = 0.0
    elems[0].color = hex_to_linear_rgba(shadow_hex)
    elems[1].position = 0.56
    elems[1].color = hex_to_linear_rgba(base_hex)
    e2 = ramp.color_ramp.elements.new(0.91)
    e2.color = hex_to_linear_rgba(hi_hex)

    emit = nodes.new("ShaderNodeEmission")
    emit.inputs["Strength"].default_value = 1.0

    links.new(geom.outputs["Normal"], dot.inputs[0])
    links.new(dot.outputs["Value"], map_r.inputs["Value"])
    links.new(map_r.outputs["Result"], ramp.inputs["Fac"])
    links.new(ramp.outputs["Color"], emit.inputs["Color"])
    links.new(emit.outputs["Emission"], out.inputs["Surface"])
    return mat


def apply_cel_and_outline(obj, palette_key, outline_thickness=0.055, bevel_width=0.0, bevel_segments=2):
    """Apply cel material + optional bevel + inverted-hull ink outline."""
    bpy.context.view_layer.objects.active = obj
    obj.data.materials.clear()
    obj.data.materials.append(make_cel_material(palette_key))
    obj.data.materials.append(make_ink_material())

    if bevel_width > 0.0:
        bev = obj.modifiers.new(name="Bevel", type="BEVEL")
        bev.width = bevel_width
        bev.segments = bevel_segments
        bev.limit_method = "ANGLE"
        bev.angle_limit = math.radians(30)

    if outline_thickness > 0.0:
        sol = obj.modifiers.new(name="Outline", type="SOLIDIFY")
        sol.thickness = outline_thickness
        sol.offset = 1.0
        sol.use_flip_normals = True
        sol.material_offset = 1
        sol.use_even_offset = False
        sol.use_quality_normals = True
    return obj


def add_ortho_camera(location=(0.0, -6.0, 0.0), target=(0.0, 0.0, 0.0), ortho_scale=3.2):
    cam_data = bpy.data.cameras.new("Camera")
    cam_data.type = "ORTHO"
    cam_data.ortho_scale = ortho_scale
    cam_data.clip_start = 0.01
    cam_data.clip_end = 100.0
    cam_obj = bpy.data.objects.new("Camera", cam_data)
    bpy.context.scene.collection.objects.link(cam_obj)
    cam_obj.location = Vector(location)
    direction = Vector(target) - Vector(location)
    cam_obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    bpy.context.scene.camera = cam_obj
    return cam_obj


def make_rounded_box(name, size=(1.0, 0.2, 1.0), radius=0.14, location=(0, 0, 0), rotation=(0, 0, 0)):
    """Create a clean 2D-front rounded slab (width X, depth Y, height Z)."""
    w, d, h = size
    r = min(radius, w * 0.45, h * 0.45)
    segs = 14
    pts = []
    corners = [
        (w / 2 - r, h / 2 - r, 0, math.pi / 2),
        (-w / 2 + r, h / 2 - r, math.pi / 2, math.pi),
        (-w / 2 + r, -h / 2 + r, math.pi, 3 * math.pi / 2),
        (w / 2 - r, -h / 2 + r, 3 * math.pi / 2, 2 * math.pi),
    ]
    for cx, cz, a0, a1 in corners:
        for i in range(segs + 1):
            a = a0 + (a1 - a0) * (i / segs)
            pts.append((cx + r * math.cos(a), cz + r * math.sin(a)))

    return extrude_2d_polygon(name, pts, depth=d, location=location, rotation=rotation)


def extrude_2d_polygon(name, pts_xz, depth=0.18, location=(0, 0, 0), rotation=(0, 0, 0)):
    """Extrude a 2D polygon defined in the X-Z plane along Y."""
    bm = bmesh.new()
    verts_front = [bm.verts.new((x, -depth / 2.0, z)) for (x, z) in pts_xz]
    bm.faces.new(verts_front)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    res = bmesh.ops.extrude_face_region(bm, geom=bm.faces[:])
    extruded_verts = [g for g in res["geom"] if isinstance(g, bmesh.types.BMVert)]
    bmesh.ops.translate(bm, verts=extruded_verts, vec=(0.0, depth, 0.0))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)

    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.location = Vector(location)
    obj.rotation_euler = Euler(rotation, "XYZ")
    return obj


def make_tab_card(name, w=1.4, h=0.95, d=0.16, tab_w=0.48, tab_h=0.22, tab_x_offset=-0.38, location=(0, 0, 0), rotation=(0, 0, 0)):
    """Browser tab card silhouette with an angled top tab ear."""
    hw, hh = w / 2.0, h / 2.0
    tx0 = tab_x_offset - tab_w / 2.0
    tx1 = tab_x_offset + tab_w / 2.0
    pts = [
        (-hw, -hh),
        (hw, -hh),
        (hw, hh),
        (tx1 + 0.08, hh),
        (tx1, hh + tab_h),
        (tx0, hh + tab_h),
        (tx0 - 0.08, hh),
        (-hw, hh),
    ]
    return extrude_2d_polygon(name, pts, depth=d, location=location, rotation=rotation)


def make_cylinder_y(name, radius=0.4, depth=0.18, segments=32, location=(0, 0, 0), rotation=(0, 0, 0)):
    bpy.ops.mesh.primitive_cylinder_add(
        vertices=segments,
        radius=radius,
        depth=depth,
        location=location,
        rotation=(math.pi / 2 + rotation[0], rotation[1], rotation[2]),
    )
    obj = bpy.context.active_object
    obj.name = name
    return obj


def make_ring_xz(name, r_outer=0.7, r_inner=0.45, depth=0.18, segs=32, location=(0, 0, 0), rotation=(0, 0, 0)):
    bm = bmesh.new()
    outer_f, inner_f = [], []
    outer_b, inner_b = [], []
    for i in range(segs):
        a = 2.0 * math.pi * i / segs
        ca, sa = math.cos(a), math.sin(a)
        outer_f.append(bm.verts.new((r_outer * ca, -depth / 2, r_outer * sa)))
        inner_f.append(bm.verts.new((r_inner * ca, -depth / 2, r_inner * sa)))
        outer_b.append(bm.verts.new((r_outer * ca, depth / 2, r_outer * sa)))
        inner_b.append(bm.verts.new((r_inner * ca, depth / 2, r_inner * sa)))
    for i in range(segs):
        j = (i + 1) % segs
        bm.faces.new((outer_f[i], outer_f[j], inner_f[j], inner_f[i]))
        bm.faces.new((inner_b[i], inner_b[j], outer_b[j], outer_b[i]))
        bm.faces.new((outer_f[i], outer_b[i], outer_b[j], outer_f[j]))
        bm.faces.new((inner_f[j], inner_b[j], inner_b[i], inner_f[i]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.location = Vector(location)
    obj.rotation_euler = Euler(rotation, "XYZ")
    return obj


def make_bolt(name, scale=1.0, depth=0.18, location=(0, 0, 0), rotation=(0, 0, 0)):
    pts = [
        (0.10, 0.85),
        (-0.48, 0.05),
        (-0.02, 0.05),
        (-0.22, -0.85),
        (0.52, 0.14),
        (0.06, 0.14),
    ]
    pts = [(x * scale, z * scale) for x, z in pts]
    return extrude_2d_polygon(name, pts, depth=depth, location=location, rotation=rotation)


def render_to(filepath):
    bpy.context.scene.render.filepath = filepath
    bpy.ops.render.render(write_still=True)


# ---------------------------------------------------------------------------
# 1. MAIN APP ICON ("Tabloom" — Layered Woven Tabs + Speed Shuttle Bolt)
# ---------------------------------------------------------------------------
def build_app_icon():
    reset_scene(res_x=1024, res_y=1024, samples=24)
    # Slight isometric studio tilt for dynamic 2D-cel hardware badge depth
    add_ortho_camera(location=(0.55, -6.5, 0.45), target=(0.0, 0.0, 0.0), ortho_scale=3.05)

    # Outer Studio Instrument Chassis Plate
    plate = make_rounded_box("ChassisPlate", size=(2.48, 0.28, 2.48), radius=0.46, location=(0.0, 0.35, 0.0))
    apply_cel_and_outline(plate, "chassis", outline_thickness=0.065, bevel_width=0.04)

    # Subtle recessed inner bezel frame
    inner = make_rounded_box("InnerBezel", size=(2.10, 0.08, 2.10), radius=0.34, location=(0.0, 0.18, 0.0))
    apply_cel_and_outline(inner, "navy_deep", outline_thickness=0.035, bevel_width=0.02)

    # Back Tab Card (Coral)
    tab3 = make_tab_card("Tab_Back", w=1.42, h=0.92, d=0.12, tab_w=0.46, tab_h=0.22, tab_x_offset=0.36,
                         location=(0.24, 0.04, 0.34), rotation=(0, 0, 0))
    apply_cel_and_outline(tab3, "coral", outline_thickness=0.048, bevel_width=0.015)

    # Middle Tab Card (Cyan)
    tab2 = make_tab_card("Tab_Mid", w=1.46, h=0.94, d=0.13, tab_w=0.48, tab_h=0.22, tab_x_offset=-0.02,
                         location=(0.0, -0.14, 0.02), rotation=(0, 0, 0))
    apply_cel_and_outline(tab2, "cyan", outline_thickness=0.050, bevel_width=0.015)

    # Front Tab Card (Paper Ivory)
    tab1 = make_tab_card("Tab_Front", w=1.50, h=0.96, d=0.14, tab_w=0.50, tab_h=0.23, tab_x_offset=-0.38,
                         location=(-0.22, -0.34, -0.32), rotation=(0, 0, 0))
    apply_cel_and_outline(tab1, "paper", outline_thickness=0.052, bevel_width=0.015)

    # Three studio LED dots on front tab card
    for idx, (col, dx) in enumerate([("coral", -0.74), ("amber", -0.56), ("emerald", -0.38)]):
        dot = make_cylinder_y(f"LED_{idx}", radius=0.065, depth=0.06, segments=20, location=(dx, -0.43, -0.02))
        apply_cel_and_outline(dot, col, outline_thickness=0.026)

    # Dynamic Amber Speed-Loom Bolt weaving across the front right
    bolt = make_bolt("SpeedBolt", scale=0.68, depth=0.14, location=(0.48, -0.54, -0.20), rotation=(0, 0, math.radians(-8)))
    apply_cel_and_outline(bolt, "amber", outline_thickness=0.048, bevel_width=0.01)

    # Small Teal accent bar on front tab
    bar = make_rounded_box("TabBar", size=(0.76, 0.06, 0.14), radius=0.05, location=(-0.38, -0.43, -0.42))
    apply_cel_and_outline(bar, "teal", outline_thickness=0.028)

    out_path = os.path.join(OUT_TAURI_ICONS_DIR, "icon.png")
    render_to(out_path)
    # Also copy into frontend assets for About / Header
    import shutil
    shutil.copy2(out_path, os.path.join(OUT_ICONS_DIR, "tabloom_logo.png"))
    return out_path


# ---------------------------------------------------------------------------
# 2. IN-APP STUDIO INSTRUMENT ICONS (14 cohesive 256x256 cel-outlined icons)
# ---------------------------------------------------------------------------
def setup_icon_cam():
    reset_scene(res_x=256, res_y=256, samples=16)
    add_ortho_camera(location=(0.35, -6.0, 0.30), target=(0.0, 0.0, 0.0), ortho_scale=2.65)


def icon_deck():
    setup_icon_cam()
    t1 = make_tab_card("T1", w=1.45, h=0.92, d=0.16, tab_w=0.48, tab_h=0.22, tab_x_offset=0.32, location=(0.20, 0.14, 0.24))
    apply_cel_and_outline(t1, "teal", outline_thickness=0.065)
    t2 = make_tab_card("T2", w=1.50, h=0.94, d=0.18, tab_w=0.50, tab_h=0.23, tab_x_offset=-0.34, location=(-0.18, -0.14, -0.22))
    apply_cel_and_outline(t2, "cyan", outline_thickness=0.065)
    b = make_rounded_box("Line", size=(0.90, 0.08, 0.16), radius=0.05, location=(-0.18, -0.26, -0.28))
    apply_cel_and_outline(b, "paper", outline_thickness=0.038)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_deck.png"))


def icon_profiles():
    setup_icon_cam()
    # Studio cartridge / multi-queue folder
    back = make_tab_card("CartBack", w=1.75, h=1.22, d=0.16, tab_w=0.68, tab_h=0.24, tab_x_offset=-0.42, location=(0.0, 0.10, -0.05))
    apply_cel_and_outline(back, "violet", outline_thickness=0.065)
    front = make_rounded_box("CartFront", size=(1.55, 0.16, 0.82), radius=0.12, location=(0.0, -0.12, -0.22))
    apply_cel_and_outline(front, "paper", outline_thickness=0.060)
    for idx, dz in enumerate([0.0, -0.26]):
        row = make_rounded_box(f"Row{idx}", size=(1.02, 0.08, 0.13), radius=0.04, location=(0.0, -0.23, -0.10 + dz))
        apply_cel_and_outline(row, "cyan" if idx == 0 else "amber", outline_thickness=0.034)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_profiles.png"))


def icon_engine():
    setup_icon_cam()
    # Precision gear ring + teeth + amber core
    ring = make_ring_xz("GearRing", r_outer=0.78, r_inner=0.38, depth=0.22, segs=32)
    apply_cel_and_outline(ring, "slate", outline_thickness=0.060)
    for i in range(8):
        a = i * math.pi / 4.0
        tx, tz = 0.84 * math.cos(a), 0.84 * math.sin(a)
        tooth = make_rounded_box(f"Tooth{i}", size=(0.28, 0.20, 0.28), radius=0.05, location=(tx, 0.0, tz), rotation=(0, -a, 0))
        apply_cel_and_outline(tooth, "slate", outline_thickness=0.050)
    core = make_cylinder_y("Core", radius=0.30, depth=0.28, segments=24, location=(0, -0.05, 0))
    apply_cel_and_outline(core, "amber", outline_thickness=0.052)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_engine.png"))


def icon_telemetry():
    setup_icon_cam()
    # Studio analog gauge + 3 LED level bars
    frame = make_rounded_box("Frame", size=(1.88, 0.20, 1.54), radius=0.24, location=(0, 0.12, 0))
    apply_cel_and_outline(frame, "chassis", outline_thickness=0.065)
    bars = [(-0.48, 0.42, "emerald"), (0.0, 0.78, "cyan"), (0.48, 1.05, "coral")]
    for idx, (bx, bh, col) in enumerate(bars):
        bar = make_rounded_box(f"Bar{idx}", size=(0.30, 0.18, bh), radius=0.06, location=(bx, -0.10, -0.52 + bh / 2))
        apply_cel_and_outline(bar, col, outline_thickness=0.048)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_telemetry.png"))


def icon_logs():
    setup_icon_cam()
    card = make_rounded_box("LogCard", size=(1.76, 0.20, 1.88), radius=0.20, location=(0, 0.12, 0))
    apply_cel_and_outline(card, "paper", outline_thickness=0.065)
    rows = [(0.50, 1.15, "cyan"), (0.14, 0.90, "emerald"), (-0.22, 1.10, "amber"), (-0.58, 0.72, "coral")]
    for idx, (rz, rw, col) in enumerate(rows):
        r = make_rounded_box(f"LogRow{idx}", size=(rw, 0.12, 0.18), radius=0.06, location=(-0.60 + rw / 2, -0.08, rz))
        apply_cel_and_outline(r, col, outline_thickness=0.042)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_logs.png"))


def icon_settings():
    setup_icon_cam()
    # Two horizontal studio fader rails + knobs
    for idx, (rz, kx, col) in enumerate([(0.42, -0.34, "cyan"), (-0.42, 0.36, "coral")]):
        rail = make_rounded_box(f"Rail{idx}", size=(1.72, 0.16, 0.22), radius=0.09, location=(0, 0.08, rz))
        apply_cel_and_outline(rail, "slate", outline_thickness=0.055)
        knob = make_rounded_box(f"Knob{idx}", size=(0.48, 0.26, 0.56), radius=0.12, location=(kx, -0.12, rz))
        apply_cel_and_outline(knob, col, outline_thickness=0.058)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_settings.png"))


def icon_about():
    setup_icon_cam()
    badge = make_cylinder_y("Badge", radius=0.92, depth=0.22, segments=32, location=(0, 0.10, 0))
    apply_cel_and_outline(badge, "cyan", outline_thickness=0.068)
    dot = make_cylinder_y("Dot", radius=0.16, depth=0.18, segments=20, location=(0, -0.12, 0.44))
    apply_cel_and_outline(dot, "paper", outline_thickness=0.048)
    stem = make_rounded_box("Stem", size=(0.28, 0.18, 0.72), radius=0.08, location=(0, -0.12, -0.18))
    apply_cel_and_outline(stem, "paper", outline_thickness=0.048)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_about.png"))


def icon_play():
    setup_icon_cam()
    pts = [(-0.62, -0.78), (0.82, 0.0), (-0.62, 0.78)]
    tri = extrude_2d_polygon("PlayTri", pts, depth=0.26, location=(0, 0, 0))
    apply_cel_and_outline(tri, "emerald", outline_thickness=0.072, bevel_width=0.04)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_play.png"))


def icon_stop():
    setup_icon_cam()
    sq = make_rounded_box("StopSq", size=(1.50, 0.26, 1.50), radius=0.24, location=(0, 0, 0))
    apply_cel_and_outline(sq, "coral", outline_thickness=0.072, bevel_width=0.03)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_stop.png"))


def icon_pause():
    setup_icon_cam()
    for idx, dx in enumerate([-0.42, 0.42]):
        bar = make_rounded_box(f"Pause{idx}", size=(0.50, 0.26, 1.54), radius=0.14, location=(dx, 0, 0))
        apply_cel_and_outline(bar, "amber", outline_thickness=0.070)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_pause.png"))


def icon_turbo():
    setup_icon_cam()
    b1 = make_bolt("Bolt1", scale=1.08, depth=0.22, location=(-0.18, -0.05, 0.0))
    apply_cel_and_outline(b1, "amber", outline_thickness=0.068)
    b2 = make_bolt("Bolt2", scale=0.72, depth=0.18, location=(0.56, 0.14, -0.18))
    apply_cel_and_outline(b2, "cyan", outline_thickness=0.058)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_turbo.png"))


def icon_cdp():
    setup_icon_cam()
    # Browser hub + 3 orbiting context nodes
    win = make_tab_card("HubWin", w=1.28, h=0.86, d=0.20, tab_w=0.45, tab_h=0.20, tab_x_offset=-0.28, location=(0, -0.05, 0.05))
    apply_cel_and_outline(win, "cyan", outline_thickness=0.062)
    nodes_pos = [(-0.78, -0.68, "emerald"), (0.0, -0.78, "amber"), (0.78, -0.68, "coral")]
    for idx, (nx, nz, col) in enumerate(nodes_pos):
        nd = make_cylinder_y(f"Node{idx}", radius=0.22, depth=0.18, segments=24, location=(nx, -0.14, nz))
        apply_cel_and_outline(nd, col, outline_thickness=0.050)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_cdp.png"))


def icon_proxy():
    setup_icon_cam()
    # Shield silhouette with inner relay circle
    pts = [
        (0.0, 0.94),
        (0.78, 0.60),
        (0.72, -0.18),
        (0.0, -0.94),
        (-0.72, -0.18),
        (-0.78, 0.60),
    ]
    shield = extrude_2d_polygon("Shield", pts, depth=0.22)
    apply_cel_and_outline(shield, "teal", outline_thickness=0.070, bevel_width=0.03)
    ring = make_ring_xz("RelayRing", r_outer=0.38, r_inner=0.18, depth=0.14, segs=24, location=(0, -0.16, 0.04))
    apply_cel_and_outline(ring, "paper", outline_thickness=0.044)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_proxy.png"))


def icon_platform():
    setup_icon_cam()
    # Desktop monitor + overlapping mobile phone
    mon = make_rounded_box("Monitor", size=(1.54, 0.18, 1.06), radius=0.14, location=(-0.18, 0.12, 0.24))
    apply_cel_and_outline(mon, "chassis", outline_thickness=0.062)
    scr = make_rounded_box("MonScreen", size=(1.22, 0.06, 0.74), radius=0.06, location=(-0.18, 0.0, 0.24))
    apply_cel_and_outline(scr, "cyan", outline_thickness=0.032)
    stand = make_rounded_box("Stand", size=(0.64, 0.14, 0.16), radius=0.05, location=(-0.18, 0.14, -0.44))
    apply_cel_and_outline(stand, "slate", outline_thickness=0.048)

    phone = make_rounded_box("Phone", size=(0.74, 0.20, 1.24), radius=0.14, location=(0.56, -0.22, -0.22))
    apply_cel_and_outline(phone, "paper", outline_thickness=0.058)
    pscr = make_rounded_box("PhoneScreen", size=(0.54, 0.06, 0.88), radius=0.05, location=(0.56, -0.34, -0.18))
    apply_cel_and_outline(pscr, "emerald", outline_thickness=0.028)
    render_to(os.path.join(OUT_ICONS_DIR, "icon_platform.png"))


def generate_tauri_and_android_sizes(master_png_path):
    """Downscale the 1024x1024 Blender master icon into Tauri desktop + Android mipmap icons."""
    from PIL import Image

    img = Image.open(master_png_path).convert("RGBA")
    # Standard Tauri desktop PNGs
    for fname, sz in [
        ("32x32.png", 32),
        ("128x128.png", 128),
        ("128x128@2x.png", 256),
        ("Square30x30Logo.png", 30),
        ("Square44x44Logo.png", 44),
        ("Square71x71Logo.png", 71),
        ("Square89x89Logo.png", 89),
        ("Square107x107Logo.png", 107),
        ("Square142x142Logo.png", 142),
        ("Square150x150Logo.png", 150),
        ("Square284x284Logo.png", 284),
        ("Square310x310Logo.png", 310),
        ("StoreLogo.png", 50),
    ]:
        img.resize((sz, sz), Image.LANCZOS).save(os.path.join(OUT_TAURI_ICONS_DIR, fname))

    # Windows .ico (multi-size)
    img.save(
        os.path.join(OUT_TAURI_ICONS_DIR, "icon.ico"),
        format="ICO",
        sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )

    # Android adaptive icon mipmaps
    android_dir = os.path.join(OUT_TAURI_ICONS_DIR, "android")
    for density, sz in [
        ("mipmap-mdpi", 48),
        ("mipmap-hdpi", 72),
        ("mipmap-xhdpi", 96),
        ("mipmap-xxhdpi", 144),
        ("mipmap-xxxhdpi", 192),
    ]:
        ddir = os.path.join(android_dir, density)
        os.makedirs(ddir, exist_ok=True)
        resized = img.resize((sz, sz), Image.LANCZOS)
        resized.save(os.path.join(ddir, "ic_launcher.png"))
        resized.save(os.path.join(ddir, "ic_launcher_round.png"))
        resized.save(os.path.join(ddir, "ic_launcher_foreground.png"))

    # Contact sheet for visual QA
    icon_files = sorted(f for f in os.listdir(OUT_ICONS_DIR) if f.startswith("icon_") and f.endswith(".png"))
    cols = 5
    rows = math.ceil(len(icon_files) / cols)
    cell = 180
    sheet = Image.new("RGBA", (cols * cell, rows * cell), (46, 56, 76, 255))
    for i, fname in enumerate(icon_files):
        ic = Image.open(os.path.join(OUT_ICONS_DIR, fname)).convert("RGBA").resize((148, 148), Image.LANCZOS)
        r, c = divmod(i, cols)
        sheet.alpha_composite(ic, (c * cell + 16, r * cell + 16))
    sheet.save(os.path.join(OUT_PREVIEW_DIR, "icons_contact_sheet.png"))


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
    generate_tauri_and_android_sizes(master)
    print("Successfully rendered all Tabloom v2 Blender cel-shaded icons!")


if __name__ == "__main__":
    main()
