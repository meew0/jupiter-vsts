"""Renders the scanner illustrations for the GUI.

    blender -b --factory-startup -P assets/render/scanners.py -- [name ...]

Writes assets/scanner_<name>.png and prints where the isocentre and the scanner axes ended up
in the picture, which the GUI needs to draw the slice plane over it. Each picture is rendered to a
scene-linear float file in the temporary directory and developed from it (develop(), at the end).

The scanner stands either in the void (the default: an endless polished floor under a gradient
sky, seen from a close, wide camera just above the table) or, with SCANNER_ENV=suite, in a full-size magnet room.

Environment, for iterating: SCANNER_DRAFT=1 (quick 48-sample preview), SCANNER_EV (exposure),
SCANNER_OUT (where to write the pictures), for the void SCANNER_CAM="x y z  x y z  lens" (one
camera for all: position, aim, lens) and SCANNER_SKY / _HAZE_ANGLE / _V_KEY / _V_KICK / _V_RIM, for the suite
SCANNER_LAMP_W / _FILL / _RIM / _BEAUTY / _BACK / _CTRL / _BAY / _UPLIGHT (light levels),
SCANNER_BLOOM / _SHARP / _GRAIN / _VIGNETTE / _TOE (development), SCANNER_KEEP_EXR=<dir> with
SCANNER_REUSE=1 (keep the float renders and develop them again without rendering),
SCANNER_TEXTURES (the texture library) and SCANNER_LOCAL_TEXTURES (maps unpacked from it, by
default the git-ignored textures/ next to this file); a map found in neither falls back to a
procedural stand-in.

Conventions: X to the right, Y away from the camera (the bore axis), Z up, metres. Every detail part is
positioned from the surface it sits on (flat fascia, flat side, turret top), never by eye.
"""
import bpy, bmesh, math, sys, os, json, tempfile, struct, zlib
import numpy as np
from mathutils import Vector, Matrix
from bpy_extras.object_utils import world_to_camera_view

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
W, H = 744, 640
DRAFT = bool(os.environ.get("SCANNER_DRAFT"))   # quick look while iterating
# Rendering at 1:1 with more samples and a narrow pixel filter is a little crisper than rendering
# larger and scaling down, for the same time.
SUPER = int(os.environ.get("SCANNER_SUPER", 100))
SAMPLES = int(os.environ.get("SCANNER_SAMPLES", 48 if DRAFT else 260))
NOISE = float(os.environ.get("SCANNER_NOISE", 0.015))   # adaptive sampling threshold
FILTER = float(os.environ.get("SCANNER_FILTER", 1.1))
TEAL = (0.0, 0.31, 0.345, 1)
M = {}
FOOT = []            # corners of the table's base plate, to check they stay out of the caption area


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    s = bpy.context.scene
    s.render.engine = "CYCLES"
    s.cycles.device = "CPU"
    s.cycles.samples = SAMPLES
    s.cycles.use_denoising = True
    s.cycles.denoiser = "OPENIMAGEDENOISE"
    s.cycles.denoising_input_passes = "RGB_ALBEDO_NORMAL"
    s.cycles.denoising_prefilter = "ACCURATE"
    s.cycles.filter_width = FILTER
    # Glossy covers and floor under very bright panels: short paths, clamped indirect light and
    # no caustics keep the fireflies out; adaptive sampling spends the samples where the noise is.
    s.cycles.max_bounces, s.cycles.diffuse_bounces, s.cycles.glossy_bounces = 8, 5, 4
    s.cycles.transmission_bounces, s.cycles.transparent_max_bounces = 6, 8
    s.cycles.sample_clamp_indirect = 4.0
    s.cycles.blur_glossy = 0.5
    s.cycles.caustics_reflective = s.cycles.caustics_refractive = False
    s.cycles.use_adaptive_sampling = True
    s.cycles.adaptive_threshold = 0.03 if DRAFT else NOISE
    s.cycles.adaptive_min_samples = 24 if DRAFT else 64
    s.render.resolution_x, s.render.resolution_y = W, H
    s.render.resolution_percentage = SUPER
    s.render.film_transparent = False
    # The render is kept as scene-linear float; exposure, tone curve and the camera's own
    # contributions (glare, sharpening, grain) are applied to it in develop().
    s.render.image_settings.file_format = "OPEN_EXR"
    s.render.image_settings.color_mode = "RGB"
    s.render.image_settings.color_depth = "32"
    s.view_settings.view_transform = "Standard"
    s.view_settings.look = "None"
    # The room is closed: no light from the world.
    w = bpy.data.worlds.new("w")
    s.world = w
    w.use_nodes = True
    bg = w.node_tree.nodes["Background"]
    bg.inputs[0].default_value = (0, 0, 0, 1)
    bg.inputs[1].default_value = float(os.environ.get("SCANNER_WORLD", 0.0))
    M.clear()
    M.update(
        # Covers: moulded, lacquered plastic. Neutral whites; the room gives them their colour.
        white=cover_mat("white", (0.785, 0.785, 0.785, 1), 0.28, 0.5, 0.10),
        white2=cover_mat("white2", (0.74, 0.74, 0.745, 1), 0.36, 0.25, 0.15),       # satin covers: front ring
        shell2=cover_mat("shell2", (0.67, 0.68, 0.695, 1), 0.36, 0.25, 0.15),       # lower covers, bases
        satin=mat("satin", (0.62, 0.65, 0.68, 1), rough=0.45),
        pipe=mat("pipe", (0.72, 0.73, 0.74, 1), rough=0.5),
        lining=mat("lining", (0.66, 0.69, 0.72, 1), rough=0.5),
        bore=mat("bore", (0.40, 0.42, 0.45, 1), rough=0.55),                 # liner of the head magnet: the hole must read
        coil=mat("coil", (0.42, 0.42, 0.41, 1), rough=0.4),
        pad=pad_mat(),
        bolster=mat("bolster", (0.20, 0.22, 0.26, 1), rough=0.55),
        strap=mat("strap", (0.50, 0.52, 0.54, 1), rough=0.7),
        dark=mat("dark", (0.04, 0.045, 0.055, 1), rough=0.3),
        blanket=blanket_mat(),
        toe=mat("toe", (0.06, 0.065, 0.07, 1), rough=0.55),
        metal=mat("metal", (0.62, 0.65, 0.68, 1), rough=0.3, metal=1.0),
        gun=mat("gun", (0.20, 0.21, 0.23, 1), rough=0.38, metal=0.6),
        brass=mat("brass", (0.62, 0.53, 0.38, 1), rough=0.38, metal=1.0),
        accent=mat("accent", TEAL, rough=0.45, spec=0.1),
        glow=mat("glow", (1, 1, 1, 1), emit=(1.0, 0.97, 0.92, 1), strength=2),
        screen=mat("screen", (0.02, 0.05, 0.07, 1), rough=0.15, emit=(0.05, 0.16, 0.2, 1), strength=0.5),
        ui=mat("ui", (0.2, 0.6, 0.7, 1), emit=(0.35, 0.8, 0.9, 1), strength=1.1),
        green=mat("green", (0, 1, 0, 1), emit=(0.2, 1.0, 0.4, 1), strength=1.8),
        amber=mat("amber", (1, 0.5, 0, 1), emit=(1.0, 0.55, 0.1, 1), strength=1.8),
        key=mat("key", (0.35, 0.38, 0.41, 1), rough=0.5),
        hose=mat("hose", (0.35, 0.36, 0.38, 1), rough=0.45, metal=0.6),
        monitor=mat("monitor", (0.1, 0.2, 0.25, 1), emit=(0.45, 0.62, 0.72, 1), strength=0.55),
    )
    return s


def mat(name, color, rough=0.3, metal=0.0, coat=0.0, emit=None, strength=0.0, spec=None):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    if spec is not None and "Specular IOR Level" in b.inputs:
        b.inputs["Specular IOR Level"].default_value = spec
    b.inputs["Base Color"].default_value = color
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    for key in ("Coat Weight", "Coat"):
        if key in b.inputs:
            b.inputs[key].default_value = coat
            break
    if emit:
        for key in ("Emission Color", "Emission"):
            if key in b.inputs:
                b.inputs[key].default_value = emit
                break
        b.inputs["Emission Strength"].default_value = strength
    return m


def cover_mat(name, colour, rough, coat, coat_rough):
    """Cover plastic: a clear lacquer over a satin body, its sheen a little uneven so that the
    reflections of the ceiling panels are not CAD-perfect."""
    m = mat(name, colour, rough=rough, coat=coat)
    nt = m.node_tree
    b = nt.nodes["Principled BSDF"]
    if "Coat Roughness" in b.inputs:
        b.inputs["Coat Roughness"].default_value = coat_rough
    geo = nt.nodes.new("ShaderNodeNewGeometry")
    nz = nt.nodes.new("ShaderNodeTexNoise")
    nz.inputs["Scale"].default_value = 3.0
    nz.inputs["Detail"].default_value = 3.0
    mr = nt.nodes.new("ShaderNodeMapRange")
    mr.inputs[1].default_value, mr.inputs[2].default_value = 0.25, 0.75
    mr.inputs[3].default_value, mr.inputs[4].default_value = rough - 0.045, rough + 0.045
    nt.links.new(geo.outputs["Position"], nz.inputs["Vector"])
    nt.links.new(nz.outputs[0], mr.inputs[0])
    nt.links.new(mr.outputs[0], b.inputs["Roughness"])
    return m


def blanket_mat():
    """Cotton cellular blanket, pale blue-white."""
    m = mat("blanket", (0.70, 0.75, 0.78, 1), rough=0.95)
    nt = m.node_tree
    b = nt.nodes["Principled BSDF"]
    geo = nt.nodes.new("ShaderNodeNewGeometry")
    nz = nt.nodes.new("ShaderNodeTexNoise")
    nz.inputs["Scale"].default_value = 14.0
    nz.inputs["Detail"].default_value = 3.0
    bp = nt.nodes.new("ShaderNodeBump")
    bp.inputs["Strength"].default_value = 0.5
    bp.inputs["Distance"].default_value = 0.02
    nt.links.new(geo.outputs["Position"], nz.inputs["Vector"])
    nt.links.new(nz.outputs[0], bp.inputs["Height"])
    nt.links.new(bp.outputs[0], b.inputs["Normal"])
    if "Sheen Weight" in b.inputs:
        b.inputs["Sheen Weight"].default_value = 0.3
    return m


def pad_mat():
    """Mattress: dark vinyl upholstery with a soft sheen and a slight unevenness."""
    m = mat("pad", (0.075, 0.08, 0.095, 1), rough=0.4)
    nt = m.node_tree
    b = nt.nodes["Principled BSDF"]
    geo = nt.nodes.new("ShaderNodeNewGeometry")
    nz = nt.nodes.new("ShaderNodeTexNoise")
    nz.inputs["Scale"].default_value = 25.0
    nz.inputs["Detail"].default_value = 2.0
    mr = nt.nodes.new("ShaderNodeMapRange")
    mr.inputs[3].default_value, mr.inputs[4].default_value = 0.32, 0.48
    bp = nt.nodes.new("ShaderNodeBump")
    bp.inputs["Strength"].default_value = 0.05
    bp.inputs["Distance"].default_value = 0.02
    nt.links.new(geo.outputs["Position"], nz.inputs["Vector"])
    nt.links.new(nz.outputs[0], mr.inputs[0])
    nt.links.new(mr.outputs[0], b.inputs["Roughness"])
    nt.links.new(nz.outputs[0], bp.inputs["Height"])
    nt.links.new(bp.outputs[0], b.inputs["Normal"])
    return m


def finish(obj, material, angle=32, wn=True):
    """Apply the modifiers and shade smooth with sharp creases. `wn=False` for lofted and turned
    shells, whose own normals are already right."""
    if isinstance(material, str):
        material = M[material]
    dg = bpy.context.evaluated_depsgraph_get()
    mesh = bpy.data.meshes.new_from_object(obj.evaluated_get(dg))
    obj.modifiers.clear()
    obj.data = mesh
    bm = bmesh.new()
    bm.from_mesh(mesh)
    for f in bm.faces:
        f.smooth = True
    lim = math.radians(angle)
    for e in bm.edges:
        e.smooth = not (len(e.link_faces) == 2 and e.calc_face_angle(0) > lim)
    bm.to_mesh(mesh)
    bm.free()
    mesh.materials.clear()
    mesh.materials.append(material)
    if not wn:
        return obj
    # Keep big flat faces flat next to their rounded edges.
    wn = obj.modifiers.new("wn", "WEIGHTED_NORMAL")
    wn.keep_sharp = True
    wn.weight = 100
    return obj


def box(size, loc, bevel=0.0, seg=8):
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc)
    o = bpy.context.object
    o.scale = size
    bpy.ops.object.transform_apply(scale=True)
    if bevel:
        m = o.modifiers.new("b", "BEVEL")
        m.width = bevel
        m.segments = seg
        m.limit_method = "ANGLE"
    return o


def cyl(r, depth, loc, axis="Y", r2=None, verts=128, scale=None):
    """Cylinder or cone about `axis`; `scale` squashes it about its own centre."""
    if r2 is None:
        bpy.ops.mesh.primitive_cylinder_add(radius=r, depth=depth, vertices=verts)
    else:
        bpy.ops.mesh.primitive_cone_add(radius1=r, radius2=r2, depth=depth, vertices=verts)
    o = bpy.context.object
    if axis == "Y":
        o.rotation_euler = (math.radians(90), 0, 0)
    elif axis == "X":
        o.rotation_euler = (0, math.radians(90), 0)
    bpy.ops.object.transform_apply(rotation=True)
    if scale:
        o.scale = scale
        bpy.ops.object.transform_apply(scale=True)
    o.location = loc
    bpy.ops.object.transform_apply(location=True)
    return o


def cut(target, cutter):
    m = target.modifiers.new("c", "BOOLEAN")
    m.operation = "DIFFERENCE"
    m.object = cutter
    m.solver = "EXACT"
    cutter.hide_render = True
    cutter.hide_viewport = True
    return target


def torus(R, r, loc, axis="Y", scale=None):
    rot = (math.radians(90), 0, 0) if axis == "Y" else (0, 0, 0)
    bpy.ops.mesh.primitive_torus_add(major_radius=R, minor_radius=r, major_segments=128, minor_segments=16, rotation=rot)
    o = bpy.context.object
    bpy.ops.object.transform_apply(rotation=True)
    if scale:
        o.scale = scale
        bpy.ops.object.transform_apply(scale=True)
    o.location = loc
    bpy.ops.object.transform_apply(location=True)
    return o


def ring(r_out, r_in, depth, loc, axis="Y"):
    """A flat annulus or a length of tube, as a real mesh."""
    o = cyl(r_out, depth, loc, axis=axis)
    cut(o, cyl(r_in, depth + 0.2, loc, axis=axis))
    return o


def frame_cutter(size, loc, t=(0.012, 0.03, 0.012)):
    """A rectangular outline (for cutting a hatch seam); `size` has one thin axis. The seam is
    wider along Y because the side it is cut into is seen at a shallow angle."""
    inner = [v - 2 * w if v > 0.05 else v + 0.1 for v, w in zip(size, t)]
    o = box(size, loc)
    cut(o, box(inner, loc))
    finish(o, "white")
    return o


def tube(points, radius, material):
    """A hose through a few control points."""
    cu = bpy.data.curves.new("hose", "CURVE")
    cu.dimensions = "3D"
    cu.bevel_depth = radius
    cu.bevel_resolution = 6
    cu.use_fill_caps = True
    sp = cu.splines.new("NURBS")
    sp.points.add(len(points) - 1)
    for p, co in zip(sp.points, points):
        p.co = (*co, 1)
    sp.use_endpoint_u = True
    sp.order_u = 3
    sp.resolution_u = 16
    o = bpy.data.objects.new("hose", cu)
    bpy.context.collection.objects.link(o)
    cu.materials.append(M[material])
    return o


def turn_y(o, pivot, angle):
    """Turn a part about a line through `pivot` parallel to the bore axis (parts keep their origin at the world origin)."""
    o.matrix_world = Matrix.Translation(pivot) @ Matrix.Rotation(angle, 4, "Y") @ Matrix.Translation(-Vector(pivot)) @ o.matrix_world
    return o


def place(objs, loc, rot_z, tilt=0.0):
    """Move parts built around the origin (facing -Y) to `loc`, turned about the vertical; `tilt`
    leans the top towards the viewer first, for surfaces that are not upright."""
    t = Matrix.Translation(loc) @ Matrix.Rotation(rot_z, 4, "Z") @ Matrix.Rotation(tilt, 4, "X")
    for o in objs:
        o.matrix_world = t @ o.matrix_world
    return objs


def follow(objs, fn):
    """Push parts built on the plane of a fascia forward onto its crown: y -= fn(x, z)."""
    for o in objs:
        o.data.transform(o.matrix_world)
        o.matrix_world = Matrix.Identity(4)
        for v in o.data.vertices:
            v.co.y -= fn(v.co.x, v.co.z)
    return objs


def fillet(pts, radii, n=8, closed=False):
    """Round the corners of a 2D polyline; `radii` is one radius per point (0 keeps it sharp)."""
    pts = [Vector(p) for p in pts]
    m = len(pts)
    out = []
    for i in range(m):
        rad = radii[i]
        if not rad or (not closed and i in (0, m - 1)):
            out.append(tuple(pts[i]))
            continue
        p0, p1, p2 = pts[(i - 1) % m], pts[i], pts[(i + 1) % m]
        a, b = (p0 - p1).normalized(), (p2 - p1).normalized()
        ang = a.angle(b)
        c = p1 + (a + b).normalized() * (rad / math.sin(ang / 2))
        v0, v1 = p1 + a * (rad / math.tan(ang / 2)) - c, p1 + b * (rad / math.tan(ang / 2)) - c
        a0 = math.atan2(v0.y, v0.x)
        d = (math.atan2(v1.y, v1.x) - a0 + math.pi) % math.tau - math.pi
        out += [(c.x + rad * math.cos(a0 + d * k / n), c.y + rad * math.sin(a0 + d * k / n)) for k in range(n + 1)]
    return out


def new_obj(bm, name):
    bmesh.ops.remove_doubles(bm, verts=bm.verts[:], dist=1e-6)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    o = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(o)
    return o


def lathe(profile, axis, centre, steps=128):
    """Closed profile [(radius, height)] turned about `axis` ('Y' or 'Z') through `centre`."""
    bm = bmesh.new()
    cx, cy, cz = centre
    cols = []
    for k in range(steps):
        a = math.tau * k / steps
        ca, sa = math.cos(a), math.sin(a)
        col = []
        for rho, h in profile:
            if rho < 1e-6 and cols:
                col.append(cols[0][len(col)])
                continue
            p = (cx + rho * ca, cy + h, cz + rho * sa) if axis == "Y" else (cx + rho * ca, cy + rho * sa, cz + h)
            col.append(bm.verts.new(p))
        cols.append(col)
    m = len(profile)
    for k in range(steps):
        a, b = cols[k], cols[(k + 1) % steps]
        for i in range(m):
            f = []
            for v in (a[i], a[(i + 1) % m], b[(i + 1) % m], b[i]):
                if v not in f:
                    f.append(v)
            if len(f) > 2:
                bm.faces.new(f)
    return new_obj(bm, "lathe")


def loft(rings):
    """Skin a list of closed rings (same point count each) and cap both ends with a fan."""
    bm = bmesh.new()
    vs = [[bm.verts.new(p) for p in ring] for ring in rings]
    n = len(rings[0])
    for a, b in zip(vs, vs[1:]):
        for i in range(n):
            bm.faces.new((a[i], a[(i + 1) % n], b[(i + 1) % n], b[i]))
    for ring, vr in ((rings[0], vs[0]), (rings[-1], vs[-1])):
        c = bm.verts.new(sum((Vector(p) for p in ring), Vector()) / n)
        for i in range(n):
            bm.faces.new((c, vr[i], vr[(i + 1) % n]))
    return new_obj(bm, "loft")


def prism(profile, x0, x1, bevel=0.0, seg=4):
    """A (y, z) profile extruded along X."""
    bm = bmesh.new()
    face = bm.faces.new([bm.verts.new((x0, y, z)) for y, z in profile])
    ext = bmesh.ops.extrude_face_region(bm, geom=[face])
    bmesh.ops.translate(bm, vec=(x1 - x0, 0, 0), verts=[v for v in ext["geom"] if isinstance(v, bmesh.types.BMVert)])
    o = new_obj(bm, "prism")
    if bevel:
        m = o.modifiers.new("b", "BEVEL")
        m.width, m.segments, m.limit_method = bevel, seg, "ANGLE"
    return o


def taper_box(bot, top, z0, z1, xy, bevel=0.0, seg=4):
    """A box from z0 to z1 whose footprint goes from `bot` (x, y) to `top`."""
    o = box((1, 1, z1 - z0), (0, 0, 0))
    for v in o.data.vertices:
        sx, sy = top if v.co.z > 0 else bot
        v.co.x, v.co.y, v.co.z = v.co.x * sx + xy[0], v.co.y * sy + xy[1], v.co.z + (z0 + z1) / 2
    if bevel:
        m = o.modifiers.new("b", "BEVEL")
        m.width, m.segments, m.limit_method = bevel, seg, "ANGLE"
    return o


def pipe(points, radius, material):
    """A round pipe along a polyline (dense points where it bends)."""
    cu = bpy.data.curves.new("pipe", "CURVE")
    cu.dimensions = "3D"
    cu.bevel_depth = radius
    cu.bevel_resolution = 12
    cu.use_fill_caps = True
    sp = cu.splines.new("POLY")
    sp.points.add(len(points) - 1)
    for p, co in zip(sp.points, points):
        p.co = (*co, 1)
    o = bpy.data.objects.new("pipe", cu)
    bpy.context.collection.objects.link(o)
    cu.materials.append(M[material])
    return o


# ---------------------------------------------------------------------------------------------
# The magnet room, lights, camera
#
# One room for all five scanners: 5.4 m wide, 7.2 m long, a 2.75 m suspended ceiling on a 600 mm
# grid, with a raised bay over the magnet for the cold head and the quench pipe. The magnet stands
# towards the right-hand wall (the one with the control-room window), leaving the wide side for the
# table and the trolley. Wall-mounted parts are built at the origin facing -Y with their back on
# the plane y = 0 and then stood against a wall with `on_wall`.


def nodes(m):
    nt = m.node_tree
    return nt, nt.nodes["Principled BSDF"], nt.nodes.new, nt.links.new


def tex(rel):
    """An image from the texture library, or None when it is not there (procedural fallback)."""
    for root in (LOCAL_TEXTURES, TEXTURES):
        path = os.path.join(root, rel)
        if os.path.isfile(path):
            return bpy.data.images.load(path, check_existing=True)
    if rel not in MISSING:
        MISSING.append(rel)
        print("NOTE texture not found, using the procedural fallback:", rel)
    return None


def tex_node(m, rel, scale, colour=False, vector=None):
    """Box-projected image texture in world space, `scale` repeats per metre (one number or one
    per axis); `vector` replaces the scaled position."""
    img = tex(rel)
    if img is None:
        return None
    nt, b, new, link = nodes(m)
    t = new("ShaderNodeTexImage")
    t.image = img
    t.projection = "BOX"
    t.projection_blend = 0.2
    if not colour:
        img.colorspace_settings.name = "Non-Color"
    if vector is None:
        geo = new("ShaderNodeNewGeometry")
        mp = new("ShaderNodeMapping")
        mp.inputs["Scale"].default_value = (scale,) * 3 if isinstance(scale, (int, float)) else scale
        link(geo.outputs["Position"], mp.inputs[0])
        vector = mp.outputs[0]
    link(vector, t.inputs[0])
    return t


def bump_from(m, rel, scale, strength, noise_scale=None):
    """Fine surface relief from a normal map of the library, or from noise when it is missing."""
    nt, b, new, link = nodes(m)
    t = tex_node(m, rel, scale)
    if t is not None:
        nm = new("ShaderNodeNormalMap")
        nm.inputs["Strength"].default_value = strength
        link(t.outputs[0], nm.inputs["Color"])
        link(nm.outputs[0], b.inputs["Normal"])
    elif noise_scale:
        nz = new("ShaderNodeTexNoise")
        nz.inputs["Scale"].default_value = noise_scale
        bp = new("ShaderNodeBump")
        bp.inputs["Strength"].default_value = strength * 0.3
        bp.inputs["Distance"].default_value = 0.002
        link(nz.outputs[0], bp.inputs["Height"])
        link(bp.outputs[0], b.inputs["Normal"])


def math_node(m, op, x, y=None, z=None, clamp=False):
    """A Math node whose inputs are sockets or numbers; returns its output socket."""
    nt = m.node_tree
    n = nt.nodes.new("ShaderNodeMath")
    n.operation = op
    n.use_clamp = clamp
    for k, v in enumerate((x, y, z)):
        if v is None:
            continue
        if isinstance(v, (int, float)):
            n.inputs[k].default_value = v
        else:
            nt.links.new(v, n.inputs[k])
    return n.outputs[0]


def flat_tex(m, rel, scale, angle=0.0, offset=(0.0, 0.0)):
    """A greyscale map of the library laid flat on the floor in world space (`scale` repeats per
    metre, turned by `angle`), or None when the file is missing."""
    img = tex(rel)
    if img is None:
        return None
    nt, b, new, link = nodes(m)
    img.colorspace_settings.name = "Non-Color"
    geo = new("ShaderNodeNewGeometry")
    mp = new("ShaderNodeMapping")
    mp.inputs["Scale"].default_value = (scale, scale, scale)
    mp.inputs["Rotation"].default_value = (0, 0, angle)
    mp.inputs["Location"].default_value = (offset[0], offset[1], 0)
    t = new("ShaderNodeTexImage")
    t.image = img
    link(geo.outputs["Position"], mp.inputs[0])
    link(mp.outputs[0], t.inputs[0])
    return t.outputs[0]


def vinyl(name, base, seams=True):
    """Polished sheet vinyl: two close tones in a chip pattern at two sizes, a faint cloudiness,
    a wax film over a duller body whose sheen is broken by smudges, mop arcs and scuffs (maps
    from the library, or noise), a slightly worn lane beside the table, and heat-welded seams
    along the room."""
    m = mat(name, base, rough=0.4)
    nt, b, new, link = nodes(m)
    geo = new("ShaderNodeNewGeometry")
    pos = geo.outputs["Position"]

    def noise(scale, detail, vec=None):
        n = new("ShaderNodeTexNoise")
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        link(vec or pos, n.inputs["Vector"])
        return n.outputs[0]

    def remap(x, lo, hi, a=0.0, c=1.0):
        n = new("ShaderNodeMapRange")
        n.inputs[1].default_value, n.inputs[2].default_value = a, c
        n.inputs[3].default_value, n.inputs[4].default_value = lo, hi
        link(x, n.inputs[0])
        return n.outputs[0]

    def scale_colour(col, fac):
        n = new("ShaderNodeVectorMath")
        n.operation = "SCALE"
        link(col, n.inputs[0])
        link(fac, n.inputs["Scale"])
        return n.outputs[0]

    cr = new("ShaderNodeValToRGB")
    cr.color_ramp.elements[0].position, cr.color_ramp.elements[1].position = 0.42, 0.62
    cr.color_ramp.elements[0].color = tuple(c * 0.90 for c in base[:3]) + (1,)
    cr.color_ramp.elements[1].color = tuple(min(c * 1.05, 1) for c in base[:3]) + (1,)
    link(noise(260, 1.0), cr.inputs[0])
    cloud = noise(0.9, 3.0)
    fleck = remap(noise(70, 1.0), 0.955, 1.045, 0.3, 0.7)          # 1.5 cm flecks: tooth at half size
    sep = new("ShaderNodeSeparateXYZ")
    link(pos, sep.inputs[0])
    # The lane people and trolleys use, between the door and the side of the table.
    lane = math_node(m, "ABSOLUTE", math_node(m, "SUBTRACT", sep.outputs[0], WEAR_X))
    lane = math_node(m, "MULTIPLY", remap(lane, 1.0, 0.0, 0.25, 0.95), remap(noise(1.3, 3.0), 0.0, 1.0, 0.3, 0.7), clamp=True)
    # Imperfections of the polish.
    sm, wi, sc = flat_tex(m, SMUDGES, 0.31, 0.3), flat_tex(m, WIPING, 0.43, 1.2, (0.3, 0.6)), flat_tex(m, SCUFFS, 0.27, 2.0, (0.4, 0.1))
    if sm is not None and wi is not None:
        dull = math_node(m, "ADD", math_node(m, "MULTIPLY", sm, 5.0), math_node(m, "MULTIPLY", wi, 2.5), clamp=True)
    else:
        mp = new("ShaderNodeMapping")
        mp.inputs["Scale"].default_value = (1.0, 6.0, 1.0)
        mp.inputs["Rotation"].default_value = (0, 0, 0.5)
        link(pos, mp.inputs[0])
        dull = remap(noise(1.2, 6.0, mp.outputs[0]), 0.0, 1.0, 0.52, 0.75)
    tone_ = math_node(m, "MULTIPLY", remap(cloud, 0.955, 1.045), fleck)
    tone_ = math_node(m, "MULTIPLY", tone_, math_node(m, "MULTIPLY_ADD", lane, 0.03, 1.0))
    tone_ = math_node(m, "MULTIPLY", tone_, math_node(m, "MULTIPLY_ADD", dull, 0.02, 1.0))
    rough = math_node(m, "ADD", remap(cloud, FLOOR_ROUGH - 0.04, FLOOR_ROUGH + 0.08), math_node(m, "MULTIPLY", dull, 0.14))
    rough = math_node(m, "ADD", rough, math_node(m, "MULTIPLY", lane, 0.05))
    if sc is not None:
        tone_ = math_node(m, "MULTIPLY", tone_, math_node(m, "MULTIPLY_ADD", sc, -0.05, 1.0))
        rough = math_node(m, "ADD", rough, math_node(m, "MULTIPLY", sc, 0.10))
    out = scale_colour(cr.outputs[0], tone_)
    if seams:
        hit = None
        for sx in SEAMS:
            d = math_node(m, "LESS_THAN", math_node(m, "ABSOLUTE", math_node(m, "SUBTRACT", sep.outputs[0], sx)), 0.002)
            hit = d if hit is None else math_node(m, "MAXIMUM", hit, d)
        sm_ = new("ShaderNodeMix")
        sm_.data_type = "RGBA"
        sm_.inputs[7].default_value = tuple(c * 0.86 for c in base[:3]) + (1,)
        link(hit, sm_.inputs[0])
        link(out, sm_.inputs[6])
        out = sm_.outputs[2]
    link(out, b.inputs["Base Color"])
    link(rough, b.inputs["Roughness"])
    if "Coat Weight" in b.inputs:
        b.inputs["Coat Weight"].default_value = FLOOR_COAT
        b.inputs["Coat Roughness"].default_value = FLOOR_COAT_ROUGH
    return m


def paint(name, colour, rough=0.55):
    """Wall paint: an eggshell finish with the faint orange-peel of a rollered wall, large soft
    clouds where the roller overlapped, and a slightly greyer band above the skirting and above
    the rail, where hands and trolleys touch."""
    m = mat(name, colour, rough=rough)
    nt, b, new, link = nodes(m)
    geo = new("ShaderNodeNewGeometry")
    pos = geo.outputs["Position"]

    def noise(scale, detail):
        n = new("ShaderNodeTexNoise")
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = detail
        link(pos, n.inputs["Vector"])
        return n.outputs[0]

    def remap(x, lo, hi, a=0.0, c=1.0):
        n = new("ShaderNodeMapRange")
        n.inputs[1].default_value, n.inputs[2].default_value = a, c
        n.inputs[3].default_value, n.inputs[4].default_value = lo, hi
        link(x, n.inputs[0])
        return n.outputs[0]

    cloud = noise(0.5, 2.0)
    sep = new("ShaderNodeSeparateXYZ")
    link(pos, sep.inputs[0])
    z = sep.outputs[2]
    low = remap(z, 1.0, 0.0, 0.11, 0.45)
    mid = math_node(m, "MULTIPLY", remap(z, 0.7, 0.0, RAIL_Z + 0.075, RAIL_Z + 0.32), math_node(m, "GREATER_THAN", z, RAIL_Z + 0.07))
    grime = math_node(m, "MULTIPLY", math_node(m, "MAXIMUM", low, mid), remap(noise(2.2, 4.0), 0.0, 1.0, 0.3, 0.7))
    fac = math_node(m, "MULTIPLY", remap(cloud, 1 - WALL_CLOUD, 1 + WALL_CLOUD, 0.3, 0.7), math_node(m, "MULTIPLY_ADD", grime, -WALL_GRIME, 1.0))
    sc = new("ShaderNodeVectorMath")
    sc.operation = "SCALE"
    sc.inputs[0].default_value = colour[:3]
    link(fac, sc.inputs["Scale"])
    link(sc.outputs[0], b.inputs["Base Color"])
    link(math_node(m, "ADD", remap(cloud, rough - 0.10, rough + 0.07, 0.3, 0.7), math_node(m, "MULTIPLY", grime, 0.08)), b.inputs["Roughness"])
    bump_from(m, STUCCO_NRM, 1.6, 0.12, noise_scale=300)
    return m


def tile_material():
    """Mineral-fibre ceiling tile: matt, fissured, each tile a little different in tone and with
    its own piece of the pattern."""
    m = mat("tile", CEIL, rough=0.9)
    nt, b, new, link = nodes(m)
    geo = new("ShaderNodeNewGeometry")
    cell = new("ShaderNodeVectorMath")
    cell.operation = "MULTIPLY_ADD"
    cell.inputs[1].default_value = (1 / GRID, 1 / GRID, 0)
    cell.inputs[2].default_value = (-0.5, -0.5, 0)
    fl = new("ShaderNodeVectorMath")
    fl.operation = "FLOOR"
    wn = new("ShaderNodeTexWhiteNoise")
    wn.noise_dimensions = "3D"
    mr = new("ShaderNodeMapRange")
    mr.inputs[3].default_value, mr.inputs[4].default_value = 0.93, 1.0
    link(geo.outputs["Position"], cell.inputs[0])
    link(cell.outputs[0], fl.inputs[0])
    link(fl.outputs[0], wn.inputs["Vector"])
    link(wn.outputs["Value"], mr.inputs[0])
    # Each tile takes its texture from somewhere else, so that none continues its neighbour's.
    off = new("ShaderNodeVectorMath")
    off.operation = "SCALE"
    off.inputs["Scale"].default_value = 7.0
    link(wn.outputs["Color"], off.inputs[0])
    vec = new("ShaderNodeVectorMath")
    vec.operation = "MULTIPLY_ADD"
    vec.inputs[1].default_value = (0.75, 0.75, 0.75)
    link(geo.outputs["Position"], vec.inputs[0])
    link(off.outputs[0], vec.inputs[2])
    tone_ = mr.outputs[0]
    d = tex_node(m, STUCCO_DISP, 1.3, vector=vec.outputs[0])
    if d is not None:
        holes = new("ShaderNodeMapRange")
        holes.inputs[1].default_value, holes.inputs[2].default_value = 0.50, 0.25
        holes.inputs[3].default_value, holes.inputs[4].default_value = 1.0, 1.0 - TILE_HOLES
        link(d.outputs[0], holes.inputs[0])
        holes = holes.outputs[0]
    else:
        nz = new("ShaderNodeTexNoise")
        nz.inputs["Scale"].default_value = 160
        nz.inputs["Detail"].default_value = 1.0
        link(vec.outputs[0], nz.inputs["Vector"])
        holes = new("ShaderNodeMapRange")
        holes.inputs[1].default_value, holes.inputs[2].default_value = 0.36, 0.26
        holes.inputs[3].default_value, holes.inputs[4].default_value = 1.0, 1.0 - TILE_HOLES
        link(nz.outputs[0], holes.inputs[0])
        holes = holes.outputs[0]
    tone_ = math_node(m, "MULTIPLY", tone_, holes)
    mul = new("ShaderNodeVectorMath")
    mul.operation = "SCALE"
    mul.inputs[0].default_value = CEIL[:3]
    link(tone_, mul.inputs["Scale"])
    out = mul.outputs[0]
    t = tex_node(m, STUCCO_COL, 1.3, colour=True, vector=vec.outputs[0])
    if t is not None:
        # Only the texture's variation is used, around the tile colour.
        gain = new("ShaderNodeMix")
        gain.data_type, gain.blend_type = "RGBA", "OVERLAY"
        gain.inputs[0].default_value = 0.6
        link(out, gain.inputs[6])
        link(t.outputs[0], gain.inputs[7])
        out = gain.outputs[2]
    link(out, b.inputs["Base Color"])
    bump_from(m, STUCCO_NRM, 1.3, 0.8, noise_scale=500)
    return m


def wood_material():
    """The door leaf: a flush door in a cool light grey satin paint, like the frame it hangs in.
    (The material keeps its old name; it used to be a wood-look laminate.)"""
    return mat("wood", (0.74, 0.78, 0.80, 1), rough=0.36, coat=0.15)


def rail_material():
    """Impact rail: satin plastic with the dark rubs trolleys leave on it."""
    m = mat("rail", RAIL, rough=0.45)
    nt, b, new, link = nodes(m)
    t = tex_node(m, SCUFFS, 0.9)
    if t is not None:
        mix = new("ShaderNodeMix")
        mix.data_type = "RGBA"
        mix.inputs[6].default_value = RAIL
        mix.inputs[7].default_value = tuple(c * 0.55 for c in RAIL[:3]) + (1,)
        link(math_node(m, "MULTIPLY", t.outputs[0], 0.6, clamp=True), mix.inputs[0])
        link(mix.outputs[2], b.inputs["Base Color"])
    return m


def on_wall(objs, wall, u):
    """Stand parts built facing -Y on y = 0 against a wall: 'back' (u is x) or 'right' (u is y;
    the parts' own +x then points towards the front of the room)."""
    if wall == "back":
        return place(objs, (u, YB, 0), 0.0)
    return place(objs, (XR, u, 0), -math.pi / 2)


def skirting(length, material):
    """Coved skirting: the floor sheet turned 100 mm up the wall over a cove former, with a
    capping strip."""
    r = 0.038
    prof = [(0, 0), (-r - 0.012, 0)]
    prof += [(-r - 0.006 + r * math.sin(a), r + 0.002 - r * math.cos(a)) for a in (math.pi / 2 * k / 8 for k in range(9))]
    prof += [(-0.006, 0.10), (0, 0.10)]
    return [finish(prism(prof, -length / 2, length / 2), material, wn=False),
            finish(box((length, 0.009, 0.012), (0, -0.0045, 0.106), bevel=0.003, seg=2), "trim")]


def rail(length):
    """Wall-protection rail: a 150 mm impact band on a shadow gap."""
    p = [finish(box((length, 0.022, 0.15), (0, -0.017, RAIL_Z), bevel=0.009, seg=4), "rail"),
         finish(box((length - 0.02, 0.01, 0.11), (0, -0.005, RAIL_Z)), "trim")]
    # The band comes in 3 m lengths, butted under a joint cap.
    k = 1
    while k * 3.0 < length - 0.5:
        p.append(finish(box((0.012, 0.025, 0.154), (-length / 2 + k * 3.0, -0.0175, RAIL_Z), bevel=0.003, seg=2), "trim"))
        k += 1
    return p


def door(width=1.0, height=2.08):
    """A flush door in a steel frame: pale wood-look leaf with a shadow gap round it, hinges, an
    overhead closer, a rubber threshold, kick plate, D-pull, a narrow vision panel and the magnet
    warning notice."""
    f = 0.07
    fr = box((width + 2 * f, 0.05, height + f), (0, -0.015, (height + f) / 2), bevel=0.006, seg=3)
    cut(fr, box((width, 0.4, 2 * height), (0, 0, 0)))
    p = [finish(fr, "frame")]
    p.append(finish(box((width, 0.012, height), (0, 0.004, height / 2)), "grille"))          # the dark of the rebate
    p.append(finish(box((width - 0.014, 0.03, height - 0.012), (0, -0.005, height / 2 + 0.004), bevel=0.003, seg=2), "wood"))
    p.append(finish(box((width, 0.07, 0.006), (0, -0.03, 0.003)), "grille"))                 # threshold
    p.append(finish(box((width - 0.04, 0.004, 0.22), (0, -0.021, 0.135)), "kick"))
    hx = -width / 2 + 0.09
    p.append(finish(box((0.06, 0.004, 0.30), (hx, -0.021, 1.08), bevel=0.001, seg=1), "kick"))
    p.append(finish(box((0.022, 0.022, 0.24), (hx, -0.062, 1.08), bevel=0.01, seg=4), "plate"))
    for dz in (-0.10, 0.10):
        p.append(finish(box((0.018, 0.045, 0.018), (hx, -0.042, 1.08 + dz), bevel=0.006, seg=3), "plate"))
    p.append(finish(box((0.14, 0.004, 0.62), (hx + 0.16, -0.021, 1.52), bevel=0.001, seg=1), "frame"))
    p.append(finish(box((0.10, 0.004, 0.58), (hx + 0.16, -0.022, 1.52)), "smoked"))
    for z in (0.24, 1.04, 1.84):                                                              # hinge knuckles
        p.append(finish(cyl(0.009, 0.10, (width / 2 + 0.002, -0.046, z), axis="Z", verts=16), "plate"))
    # Overhead closer: body on the leaf, arm to the head of the frame.
    p.append(finish(box((0.24, 0.045, 0.06), (width / 2 - 0.19, -0.043, height - 0.07), bevel=0.008, seg=3), "cover"))
    p.append(finish(box((0.34, 0.01, 0.014), (width / 2 - 0.30, -0.055, height + 0.012)), "plate"))
    p.append(finish(box((0.014, 0.01, 0.07), (width / 2 - 0.14, -0.055, height - 0.02)), "plate"))
    return p + place(warning_sign(), (0.02, -0.021, 1.5), 0.0)


def warning_sign(w=0.30, h=0.40):
    """The notice on every magnet-room door: yellow warning triangle, red band, lines of type and
    a row of prohibition symbols."""
    p = [finish(box((w, 0.003, h), (0, -0.0015, 0), bevel=0.001, seg=1), "plate_w"),
         finish(box((w - 0.02, 0.002, 0.065), (0, -0.0035, -0.02)), "red")]
    tri = cyl(0.075, 0.002, (0, -0.0035, h / 2 - 0.095), verts=3)
    p.append(finish(tri, "warn"))
    p.append(finish(cyl(0.040, 0.002, (0, -0.0045, h / 2 - 0.098), verts=3), "grille"))
    p.append(finish(cyl(0.028, 0.002, (0, -0.0055, h / 2 - 0.099), verts=3), "warn"))
    for k, f in enumerate((0.78, 0.62, 0.70)):
        p.append(finish(box((w * f, 0.002, 0.012), (-w * (0.84 - f) / 2, -0.0035, -0.075 - 0.024 * k)), "key"))
    for k in range(3):
        p.append(finish(ring(0.024, 0.017, 0.002, ((k - 1) * 0.085, -0.0035, -h / 2 + 0.042)), "red"))
        p.append(finish(box((0.018, 0.002, 0.012), ((k - 1) * 0.085, -0.003, -h / 2 + 0.042)), "grille"))
    return p


def sign(w, h, z, band="warn"):
    """A small notice: white plate with a coloured band and two lines of 'type'."""
    return [finish(box((w, 0.004, h), (0, -0.002, z), bevel=0.001, seg=1), "plate_w"),
            finish(box((w * 0.84, 0.002, h * 0.34), (0, -0.0045, z + h * 0.26)), band),
            finish(box((w * 0.7, 0.002, h * 0.07), (0, -0.0045, z - h * 0.12)), "key"),
            finish(box((w * 0.5, 0.002, h * 0.07), (0, -0.0045, z - h * 0.28)), "key")]


def gas_outlets(z=1.45):
    """Medical gas terminal units: three outlets on a screwed plate that stands off the wall on a
    shadow gap, each with its coloured ring and a two-tone label."""
    p = [finish(box((0.45, 0.004, 0.14), (0, -0.002, z)), "grille"),
         finish(box((0.46, 0.010, 0.15), (0, -0.009, z), bevel=0.004, seg=2), "plate_w")]
    for sx in (-1, 1):
        for sz in (-1, 1):
            p.append(finish(cyl(0.006, 0.003, (sx * 0.212, -0.0145, z + sz * 0.058), verts=12), "plate"))
    for k, ring_ in enumerate(("plate_w", "dark", "gasy")):
        x = (k - 1) * 0.14
        p.append(finish(cyl(0.042, 0.016, (x, -0.022, z - 0.012), verts=32), ring_))
        p.append(finish(cyl(0.028, 0.02, (x, -0.026, z - 0.012), verts=32), "plate"))
        p.append(finish(cyl(0.012, 0.006, (x, -0.037, z - 0.012), verts=16), "dark"))
        p.append(finish(box((0.07, 0.002, 0.016), (x, -0.0145, z + 0.052)), "key"))
        p.append(finish(box((0.022, 0.002, 0.016), (x - 0.024, -0.015, z + 0.052)), ring_ if k else "boxgrey"))
    return p


def estop(z=1.35):
    """Emergency stop: a red mushroom button on a grey surface box fed by mini-trunking from the
    ceiling, with its notice beside it."""
    p = [finish(box((0.096, 0.004, 0.116), (0, -0.002, z)), "grille"),
         finish(box((0.09, 0.05, 0.11), (0, -0.027, z), bevel=0.008, seg=3), "boxgrey"),
         finish(cyl(0.032, 0.006, (0, -0.055, z), verts=32), "warn"),
         finish(cyl(0.024, 0.03, (0, -0.067, z), verts=32), "red"),
         finish(cyl(0.033, 0.012, (0, -0.086, z), verts=32), "red"),
         finish(box((0.025, 0.016, CEIL_Z - z - 0.055), (0, -0.008, (CEIL_Z + z + 0.055) / 2), bevel=0.003, seg=2), "plate_w")]
    return p + place(sign(0.11, 0.075, z + 0.02, band="red"), (-0.13, 0, 0), 0.0)


def clock(z=2.2, r=0.15):
    """A plain battery wall clock (they are plastic and MR-conditional), at ten past ten."""
    p = [finish(cyl(r, 0.03, (0, -0.015, z), verts=64), "boxgrey"),
         finish(cyl(r - 0.014, 0.006, (0, -0.031, z), verts=64), "plate_w")]
    for ang, ln, w in ((math.radians(60), r * 0.5, 0.012), (math.radians(-60), r * 0.72, 0.008)):
        c = (math.sin(ang) * ln / 2, -0.036, z + math.cos(ang) * ln / 2)
        p.append(turn_y(finish(box((w, 0.003, ln), c), "dark"), c, ang))
    p.append(finish(cyl(0.008, 0.006, (0, -0.037, z), verts=16), "dark"))
    return p


def window(width=1.6, z0=1.02, z1=2.0):
    """Frame, sill and glazing of the control-room window (the opening itself is cut in the wall):
    an RF window, tinted glass over a fine copper mesh, which veils what is behind it."""
    h, zc_ = z1 - z0, (z0 + z1) / 2
    fr = box((width + 0.12, 0.05, h + 0.12), (0, -0.01, zc_), bevel=0.006, seg=3)
    cut(fr, box((width, 0.4, h), (0, 0, zc_)))
    p = [finish(fr, "frame"),
         finish(box((width + 0.16, 0.07, 0.03), (0, -0.035, z0 - 0.06 - 0.015), bevel=0.006, seg=2), "frame")]
    g = finish(box((width + 0.02, 0.012, h + 0.02), (0, 0.03, zc_)), "glass")
    g.visible_shadow = False
    bpy.ops.mesh.primitive_plane_add(size=1, location=(0, 0.045, zc_), rotation=(math.pi / 2, 0, 0))
    mesh = bpy.context.object
    mesh.scale = (width + 0.02, h + 0.02, 1)
    bpy.ops.object.transform_apply(scale=True, rotation=True)
    mesh.data.materials.append(M["rfmesh"])
    mesh.visible_shadow = False
    return p + [g, mesh]


def mesh_material():
    """The copper mesh of an RF window, far too fine to see as wires: part of the light passes,
    the rest is scattered by a dull brown veil."""
    m = bpy.data.materials.new("rfmesh")
    m.use_nodes = True
    nt = m.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    mix = nt.nodes.new("ShaderNodeMixShader")
    tr = nt.nodes.new("ShaderNodeBsdfTransparent")
    df = nt.nodes.new("ShaderNodeBsdfDiffuse")
    df.inputs["Color"].default_value = (0.25, 0.22, 0.18, 1)
    mix.inputs[0].default_value = MESH
    nt.links.new(tr.outputs[0], mix.inputs[1])
    nt.links.new(df.outputs[0], mix.inputs[2])
    nt.links.new(mix.outputs[0], out.inputs["Surface"])
    return m


def control_room(yc, width, z0, z1):
    """What is seen through the window: a dim room with a desk along the glass, two screens seen
    from behind, a chair, and on the wall the camera looks at a display with an image viewer on
    it, shelves of binders and boxes, a notice board, and the pool of a downlight."""
    x0, x1 = XR + WALL_T, XR + WALL_T + 2.8
    y0, y1 = yc - width / 2 - 1.2, yc + width / 2 + 1.2
    shell = box((x1 - x0 + 0.2, y1 - y0 + 0.2, 2.9), ((x0 + x1) / 2, (y0 + y1) / 2, 1.35))
    cut(shell, box((x1 - x0, y1 - y0, 2.6), ((x0 + x1) / 2, (y0 + y1) / 2, 1.3)))
    cut(shell, box((0.6, width + 0.2, z1 - z0 + 0.2), (x0, yc, (z0 + z1) / 2)))
    finish(shell, "ctrl_wall")
    finish(box((0.75, width + 1.6, 0.04), (x0 + 0.375, yc, 0.76), bevel=0.01, seg=2), "ctrl_desk")
    for dy, w, h in ((0.38, 0.56, 0.34), (-0.26, 0.56, 0.34)):
        finish(box((0.03, w, h), (x0 + 0.42, yc + dy, 0.78 + 0.12 + h / 2), bevel=0.008, seg=2), "dark")
        finish(box((0.004, w - 0.03, h - 0.03), (x0 + 0.437, yc + dy, 0.78 + 0.12 + h / 2)), "monitor")
        finish(box((0.05, 0.06, 0.13), (x0 + 0.40, yc + dy, 0.78 + 0.065)), "gun")
        finish(box((0.18, 0.24, 0.012), (x0 + 0.40, yc + dy, 0.786), bevel=0.004, seg=2), "gun")
    # The operator's chair, pushed back from the desk.
    finish(box((0.07, 0.46, 0.52), (x0 + 1.25, yc - 0.05, 1.08), bevel=0.03, seg=4), "bolster")
    finish(box((0.03, 0.05, 0.4), (x0 + 1.29, yc - 0.05, 0.75)), "gun")
    ys = y1 - 0.005
    # Wall display: a dark screen with an image viewer and a narrow list.
    finish(box((0.66, 0.04, 0.40), (x0 + 1.05, ys - 0.02, 1.58), bevel=0.008, seg=2), "dark")
    finish(box((0.61, 0.004, 0.35), (x0 + 1.05, ys - 0.042, 1.58)), "ctrl_screen")
    finish(box((0.27, 0.003, 0.27), (x0 + 0.93, ys - 0.045, 1.585)), "ctrl_img")
    finish(box((0.15, 0.003, 0.15), (x0 + 0.93, ys - 0.047, 1.585), bevel=0.06, seg=4), "ctrl_img2")
    for k in range(6):
        finish(box((0.16 if k % 3 else 0.11, 0.003, 0.014), (x0 + 1.21 - (0 if k % 3 else 0.025), ys - 0.045, 1.70 - 0.045 * k)), "ctrl_img")
    # Shelves: binders in dull colours, a few boxes above them.
    finish(box((0.8, 0.24, 0.025), (x0 + 2.0, ys - 0.12, 1.42), bevel=0.004, seg=2), "ctrl_desk")
    for k, (m_, h) in enumerate((("binder", 0.30), ("plate_w", 0.30), ("boxgrey", 0.28), ("binder", 0.30), ("plate_w", 0.26),
                                 ("binder2", 0.30), ("boxgrey", 0.30), ("plate_w", 0.29))):
        finish(box((0.06, 0.2, h), (x0 + 1.66 + 0.068 * k, ys - 0.12, 1.435 + h / 2), bevel=0.004, seg=2), m_)
    finish(box((0.8, 0.24, 0.025), (x0 + 2.0, ys - 0.12, 1.86), bevel=0.004, seg=2), "ctrl_desk")
    for xb, wb, hb, m_ in ((1.72, 0.22, 0.16, "ctrl_desk"), (1.98, 0.26, 0.11, "plate_w"), (2.25, 0.18, 0.20, "boxgrey")):
        finish(box((wb, 0.2, hb), (x0 + xb, ys - 0.12, 1.875 + hb / 2), bevel=0.004, seg=2), m_)
    finish(box((0.5, 0.01, 0.36), (x0 + 0.95, ys - 0.006, 2.08)), "ctrl_board")
    for k, (dx, dz, w_, h_) in enumerate(((-0.14, 0.05, 0.15, 0.2), (0.05, 0.07, 0.15, 0.2), (0.07, -0.1, 0.12, 0.09))):
        finish(box((w_, 0.003, h_), (x0 + 0.95 + dx, ys - 0.012, 2.08 + dz)), "plate_w")
    finish(box((0.01, 0.16, 0.7), (x1 - 0.006, yc - 0.75, 1.5)), "ctrl_glow")
    bpy.ops.object.light_add(type="AREA", location=(x0 + 1.5, yc, 2.55))
    l = bpy.context.object
    l.data.size = 1.0
    l.data.energy = CTRL
    l.data.color = (1.0, 0.95, 0.88)
    # A downlight close to the wall with the display: a scallop of light on its upper part.
    bpy.ops.object.light_add(type="SPOT", location=(x0 + 1.5, ys - 0.45, 2.58))
    l = bpy.context.object
    l.data.energy = CTRL * 2.0
    l.data.spot_size = math.radians(100)
    l.data.spot_blend = 0.6
    l.data.shadow_soft_size = 0.05
    l.data.color = (1.0, 0.93, 0.84)


def ceiling(tile, tbar):
    """Suspended ceiling: lay-in tiles on an exposed white grid, open over the magnet where a
    raised, painted bay takes the cold head and the quench pipe."""
    c = COFFER
    zt = CEIL_Z + 0.012                                # tiles sit a little above the face of the grid
    for x0, x1, y0, y1 in ((XL, -c, YF, YB), (c, XR, YF, YB), (-c, c, YF, -c), (-c, c, c, YB)):
        o = box((x1 - x0, y1 - y0, 0.02), ((x0 + x1) / 2, (y0 + y1) / 2, zt + 0.01))
        o.data.materials.append(tile)
    k = math.ceil((XL - GRID / 2) / GRID)
    while GRID / 2 + k * GRID < XR - 0.01:
        x = GRID / 2 + k * GRID
        if x > XL + 0.01:
            for y0, y1 in ((YF, YB),) if abs(x) > c + 0.01 else ((YF, -c), (c, YB)):
                box((0.024, y1 - y0, 0.014), (x, (y0 + y1) / 2, CEIL_Z + 0.007)).data.materials.append(tbar)
        k += 1
    k = math.ceil((YF - GRID / 2) / GRID)
    while GRID / 2 + k * GRID < YB - 0.01:
        y = GRID / 2 + k * GRID
        if y > YF + 0.01:
            for x0, x1 in ((XL, XR),) if abs(y) > c + 0.01 else ((XL, -c), (c, XR)):
                box((x1 - x0, 0.024, 0.014), ((x0 + x1) / 2, y, CEIL_Z + 0.007)).data.materials.append(tbar)
        k += 1
    # Wall angle round the room, and the trim of the bay.
    for x0, x1, y0, y1 in ((XL, XR, YB - 0.022, YB), (XR - 0.022, XR, YF, YB), (XL, XL + 0.022, YF, YB), (XL, XR, YF, YF + 0.022)):
        box((x1 - x0, y1 - y0, 0.014), ((x0 + x1) / 2, (y0 + y1) / 2, CEIL_Z + 0.007)).data.materials.append(tbar)
    z0 = CEIL_Z + 0.03
    bay = box((2 * c + 0.2, 2 * c + 0.2, COFFER_Z + 0.1 - z0), (0, 0, (COFFER_Z + 0.1 + z0) / 2))
    cut(bay, box((2 * c, 2 * c, COFFER_Z - z0 + 0.1), (0, 0, (COFFER_Z + z0) / 2 - 0.05)))
    finish(bay, "bay", wn=False)
    for sx, sy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
        box((0.03 if sx else 2 * c + 0.05, 0.03 if sy else 2 * c + 0.05, 0.04),
            (sx * (c + 0.012), sy * (c + 0.012), CEIL_Z + 0.02)).data.materials.append(tbar)
    # A cable tray crossing the bay behind the quench pipe.
    finish(box((2 * c, 0.24, 0.012), (0, 0.63, COFFER_Z - 0.26)), "tray")
    for sy in (-1, 1):
        finish(box((2 * c, 0.008, 0.05), (0, 0.63 + sy * 0.12, COFFER_Z - 0.24)), "tray")
    for dy in (-0.06, 0.0, 0.05):
        finish(cyl(0.014, 2 * c, (0, 0.63 + dy, COFFER_Z - 0.24), axis="X", verts=12), "grille" if dy else "boxgrey")
    # Tiles never lie quite flat: two of them sag a few millimetres at one edge.
    for (i, j), ang in zip(SAGGING, (0.007, -0.006)):
        x, y = cell(i, j)
        o = box((GRID - 0.027, GRID - 0.027, 0.006), (x, y, zt - 0.0035))
        o.rotation_euler = (ang, 0, 0) if ang > 0 else (0, ang, 0)
        o.data.materials.append(tile)
    # What else hangs in a real ceiling: sprinkler heads, a smoke detector, a dome camera.
    for i, j in SPRINKLERS:
        x, y = cell(i, j)
        finish(cyl(0.034, 0.005, (x, y, CEIL_Z + 0.0095), axis="Z", verts=32), "plate")
        finish(cyl(0.008, 0.04, (x, y, CEIL_Z - 0.012), axis="Z", verts=12), "plate")
        finish(cyl(0.017, 0.003, (x, y, CEIL_Z - 0.033), axis="Z", verts=24), "plate")
    x, y = cell(*SMOKE)
    finish(cyl(0.056, 0.022, (x, y, CEIL_Z + 0.001), axis="Z", verts=48), "plate_w")
    finish(cyl(0.040, 0.02, (x, y, CEIL_Z - 0.018), axis="Z", verts=48, r2=0.032), "plate_w")
    x, y = cell(*CAMERA)
    finish(cyl(0.062, 0.02, (x, y, CEIL_Z + 0.002), axis="Z", verts=48), "plate_w")
    bpy.ops.mesh.primitive_uv_sphere_add(radius=0.046, location=(x, y, CEIL_Z - 0.006), segments=32, ring_count=16)
    finish(bpy.context.object, "smoked")


def opal_material():
    """Diffuser of an LED panel: far brighter than anything it lights, a little less so towards
    its edges. Its light on the room comes from the area light under it; the mesh is what the
    camera sees and what the polished surfaces mirror."""
    m = mat("opal", (1, 1, 1, 1), emit=LAMP + (1,), strength=PANEL_GLOW)
    nt, b, new, link = nodes(m)
    lp = new("ShaderNodeLightPath")
    uv = new("ShaderNodeTexCoord")
    sep = new("ShaderNodeSeparateXYZ")
    link(uv.outputs["UV"], sep.inputs[0])
    edge = None
    for k in (0, 1):
        d = math_node(m, "SUBTRACT", 0.5, math_node(m, "ABSOLUTE", math_node(m, "SUBTRACT", sep.outputs[k], 0.5)))
        edge = d if edge is None else math_node(m, "MINIMUM", edge, d)
    mr = new("ShaderNodeMapRange")
    mr.interpolation_type = "SMOOTHSTEP"
    mr.inputs[1].default_value, mr.inputs[2].default_value = 0.0, 0.09
    mr.inputs[3].default_value, mr.inputs[4].default_value = 0.72, 1.0
    link(edge, mr.inputs[0])
    lvl = new("ShaderNodeMix")
    lvl.inputs[2].default_value, lvl.inputs[3].default_value = PANEL_REFL, PANEL_GLOW
    link(lp.outputs["Is Camera Ray"], lvl.inputs[0])
    link(math_node(m, "MULTIPLY", lvl.outputs[0], mr.outputs[0]), b.inputs["Emission Strength"])
    return m


def cell(i, j):
    """Centre of ceiling tile (i, j); tile (0, 0) is over the isocentre."""
    return (i * GRID, j * GRID)


def luminaire(i, j, power):
    """A recessed 600 mm LED panel: white frame, opal diffuser, and the light it gives."""
    x, y = cell(i, j)
    fr = box((GRID - 0.03, GRID - 0.03, 0.012), (x, y, CEIL_Z + 0.004))
    cut(fr, box((GRID - 0.09, GRID - 0.09, 0.1), (x, y, CEIL_Z)))
    finish(fr, "frame")
    # The diffuser sits 10 mm up in its frame, so the frame draws a thin shadow line round it.
    bpy.ops.mesh.primitive_plane_add(size=GRID - 0.085, location=(x, y, CEIL_Z + 0.0095), rotation=(math.pi, 0, 0))
    bpy.context.object.data.materials.append(M["opal"])
    bpy.context.object.visible_shadow = False
    bpy.context.object.visible_diffuse = False
    bpy.ops.object.light_add(type="AREA", location=(x, y, CEIL_Z - 0.004))
    l = bpy.context.object
    l.data.size = GRID - 0.09
    l.data.energy = power
    l.data.color = LAMP
    l.data.spread = math.radians(150)
    l.visible_camera = False
    l.visible_glossy = False
    return l


def diffuser(i, j):
    """Supply-air diffuser in one tile: four concentric square louvres."""
    x, y = cell(i, j)
    finish(box((GRID - 0.03, GRID - 0.03, 0.01), (x, y, CEIL_Z + 0.004)), "frame")
    for k, s in enumerate((0.50, 0.38, 0.26, 0.14)):
        fr = box((s, s, 0.02), (x, y, CEIL_Z - 0.004 - 0.004 * k), bevel=0.004, seg=2)
        cut(fr, box((s - 0.05, s - 0.05, 0.1), (x, y, CEIL_Z)))
        finish(fr, "frame")
    finish(box((0.50, 0.50, 0.004), (x, y, CEIL_Z + 0.001)), "grille")


def return_grille(i, j):
    """Extract grille in one tile: an egg-crate face in a white frame."""
    x, y = cell(i, j)
    fr = box((GRID - 0.03, GRID - 0.03, 0.012), (x, y, CEIL_Z + 0.004))
    cut(fr, box((GRID - 0.11, GRID - 0.11, 0.1), (x, y, CEIL_Z)))
    finish(fr, "frame")
    finish(box((GRID - 0.10, GRID - 0.10, 0.004), (x, y, CEIL_Z + 0.009)), "grille")
    for k in range(-4, 5):
        finish(box((0.006, GRID - 0.11, 0.01), (x + k * 0.054, y, CEIL_Z + 0.005)), "frame")
        finish(box((GRID - 0.11, 0.006, 0.01), (x, y + k * 0.054, CEIL_Z + 0.005)), "frame")


def studio(s, cam_pos, look, lens, iso, iso_px, through=False):
    # Everything built so far is the scanner: the rim and beauty lights are linked to it alone.
    scanner = bpy.data.collections.new("scanner")
    for o in bpy.data.objects:
        if not o.hide_render:
            scanner.objects.link(o)
    M.update(
        trim=mat("trim", (0.50, 0.53, 0.56, 1), rough=0.5),
        rail=rail_material(),
        kick=mat("kick", (0.62, 0.64, 0.66, 1), rough=0.45, metal=1.0),
        tray=mat("tray", (0.55, 0.57, 0.58, 1), rough=0.5, metal=0.8),
        rfmesh=mesh_material(),
        binder=mat("binder", (0.20, 0.30, 0.32, 1), rough=0.5),
        binder2=mat("binder2", (0.30, 0.24, 0.20, 1), rough=0.5),
        ctrl_img=mat("ctrl_img", (0.3, 0.3, 0.3, 1), emit=(0.42, 0.45, 0.48, 1), strength=0.9),
        ctrl_img2=mat("ctrl_img2", (0.3, 0.3, 0.3, 1), emit=(0.75, 0.77, 0.78, 1), strength=1.0),
        stool=mat("stool", (0.42, 0.45, 0.48, 1), rough=0.5),
        gel=mat("gel", (0.45, 0.62, 0.70, 1), rough=0.2),
        cable=mat("cable", (0.05, 0.05, 0.055, 1), rough=0.5),
        frame=mat("frame", (0.74, 0.75, 0.76, 1), rough=0.4),
        plate=mat("plate", (0.66, 0.68, 0.70, 1), rough=0.32, metal=1.0),
        plate_w=mat("plate_w", (0.76, 0.77, 0.78, 1), rough=0.45),
        boxgrey=mat("boxgrey", (0.45, 0.47, 0.50, 1), rough=0.5),
        cover=mat("cover", (0.70, 0.72, 0.74, 1), rough=0.45),
        warn=mat("warn", (0.74, 0.55, 0.12, 1), rough=0.5),
        gasy=mat("gasy", (0.60, 0.56, 0.40, 1), rough=0.5),
        red=mat("red", (0.50, 0.06, 0.05, 1), rough=0.4),
        grille=mat("grille", (0.10, 0.11, 0.12, 1), rough=0.7),
        smoked=mat("smoked", (0.05, 0.07, 0.08, 1), rough=0.08),
        bay=mat("bay", (0.60, 0.61, 0.62, 1), rough=0.8),
        opal=opal_material(),
        ctrl_wall=mat("ctrl_wall", (0.50, 0.54, 0.56, 1), rough=0.8),
        ctrl_desk=mat("ctrl_desk", (0.62, 0.60, 0.56, 1), rough=0.5),
        ctrl_board=mat("ctrl_board", (0.30, 0.42, 0.46, 1), rough=0.8),
        ctrl_screen=mat("ctrl_screen", (0.02, 0.03, 0.04, 1), rough=0.2, emit=(0.10, 0.14, 0.18, 1), strength=0.8),
        ctrl_glow=mat("ctrl_glow", (1, 1, 1, 1), emit=(1.0, 0.93, 0.82, 1), strength=1.2),
        wood=wood_material(),
    )
    glass = mat("glass", GLASS, rough=0.0)
    b = glass.node_tree.nodes["Principled BSDF"]
    for key in ("Transmission Weight", "Transmission"):
        if key in b.inputs:
            b.inputs[key].default_value = 1.0
            break
    b.inputs["IOR"].default_value = 1.5
    M["glass"] = glass

    # Shell: floor, four walls with thickness, ceiling.
    floor = vinyl("floor", FLOOR)
    bpy.ops.mesh.primitive_plane_add(size=1, location=((XL + XR) / 2, (YF + YB) / 2, 0))
    bpy.context.object.scale = (XR - XL + 1, YB - YF + 1, 1)
    bpy.context.object.data.materials.append(floor)
    white = paint("wall", WALL)
    feature = paint("feature", FEATURE)
    hgt = COFFER_Z + 0.2
    back = box((XR - XL + 2 * WALL_T, WALL_T, hgt), ((XL + XR) / 2, YB + WALL_T / 2, hgt / 2))
    back.data.materials.append(feature)
    for x in (XL - WALL_T / 2,):
        box((WALL_T, YB - YF, hgt), (x, (YF + YB) / 2, hgt / 2)).data.materials.append(white)
    box((XR - XL + 2 * WALL_T, WALL_T, hgt), ((XL + XR) / 2, YF - WALL_T / 2, hgt / 2)).data.materials.append(white)
    wy, ww, wz0, wz1 = WIN
    right = box((WALL_T, YB - YF, hgt), (XR + WALL_T / 2, (YF + YB) / 2, hgt / 2))
    cut(right, box((1.0, ww, wz1 - wz0), (XR, wy, (wz0 + wz1) / 2)))
    finish(right, white, wn=False)
    box((XR - XL + 1, YB - YF + 1, 0.05), ((XL + XR) / 2, (YF + YB) / 2, hgt)).data.materials.append(white)
    ceiling(tile_material(), mat("tbar", (0.76, 0.76, 0.745, 1), rough=0.5))
    for i, j in LAMPS:
        luminaire(i, j, LAMP_W * (LAMP_DIM if (i, j) in DIMMED else 1.0))
    for i, j in DIFFUSERS:
        diffuser(i, j)
    for i, j in RETURNS:
        return_grille(i, j)

    # Skirting and wall protection on the two walls in view; the door interrupts both.
    skirt = vinyl("skirt", tuple(c * 0.74 for c in FLOOR[:3]) + (1,), seams=False)
    dx0, dx1 = DOOR_X - 0.57, DOOR_X + 0.57
    for x0, x1 in ((XL, dx0), (dx1, XR)):
        on_wall(skirting(x1 - x0, skirt) + rail(x1 - x0 - 0.02), "back", (x0 + x1) / 2)
    on_wall(skirting(YB - YF, skirt) + rail(YB - YF - 0.02), "right", (YF + YB) / 2)
    on_wall(door(), "back", DOOR_X)
    on_wall(clock(z=2.45, r=0.13), "back", DOOR_X)
    on_wall(window(ww, wz0, wz1), "right", wy)
    control_room(wy, ww, wz0, wz1)
    on_wall(estop(), "right", wy - ww / 2 - 0.32)
    on_wall(gas_outlets(), "right", wy - ww / 2 - 0.85)
    # Signs of use, all on the door side of the room: a light switch and a hand-gel dispenser by
    # the door frame, a double socket with a coiled lead under them, a step stool by the wall.
    sx_ = DOOR_X + 0.57 + 0.17
    on_wall([finish(box((0.086, 0.008, 0.086), (0, -0.004, 1.15), bevel=0.003, seg=2), "plate_w"),
             finish(box((0.03, 0.006, 0.045), (0, -0.011, 1.15), bevel=0.002, seg=2), "frame")], "back", sx_)
    on_wall([finish(box((0.105, 0.085, 0.20), (0, -0.0425, 1.32), bevel=0.012, seg=3), "plate_w"),
             finish(box((0.075, 0.07, 0.07), (0, -0.04, 1.185), bevel=0.01, seg=3), "gel"),
             finish(box((0.07, 0.02, 0.03), (0, -0.09, 1.25), bevel=0.006, seg=2), "boxgrey")], "back", sx_ + 0.21)
    on_wall([finish(box((0.15, 0.01, 0.086), (0, -0.005, 0.32), bevel=0.003, seg=2), "plate_w"),
             finish(box((0.036, 0.03, 0.036), (0.036, -0.02, 0.32), bevel=0.006, seg=2), "plate_w"),
             tube([(0.036, -0.035, 0.32), (0.036, -0.10, 0.30), (0.04, -0.12, 0.10), (0.06, -0.16, 0.012), (0.16, -0.22, 0.012)], 0.006, "cable")]
            + [finish(torus(0.11 + 0.012 * k, 0.007, (0.24, -0.24, 0.008 + 0.012 * k), axis="Z"), "cable") for k in range(3)], "back", sx_ + 0.2)
    stool_ = [finish(box((0.42, 0.26, 0.03), (0, -0.16, 0.235), bevel=0.012, seg=3), "stool"),
              finish(box((0.42, 0.24, 0.03), (0, -0.40, 0.445), bevel=0.012, seg=3), "stool")]
    for sx in (-1, 1):
        stool_.append(finish(box((0.025, 0.025, 0.22), (sx * 0.19, -0.05, 0.11)), "plate_w"))
        stool_.append(finish(box((0.025, 0.025, 0.43), (sx * 0.19, -0.29, 0.215)), "plate_w"))
        stool_.append(finish(box((0.025, 0.025, 0.43), (sx * 0.19, -0.50, 0.215)), "plate_w"))
        stool_.append(finish(box((0.02, 0.48, 0.02), (sx * 0.19, -0.275, 0.06)), "plate_w"))
    place(stool_, (STOOL[0], YB - STOOL[1], 0), math.pi)
    # A service light up in the bay, so that it reads as a recess and not as a dark panel.
    bpy.ops.object.light_add(type="AREA", location=(0.55, -0.55, CEIL_Z + 0.1), rotation=(math.pi, 0, 0))
    bpy.context.object.data.size = 0.5
    bpy.context.object.data.energy = BAY
    bpy.context.object.visible_camera = False

    bpy.ops.object.camera_add(location=cam_pos)
    cam = bpy.context.object
    cam.data.lens = lens
    cam.rotation_euler = (Vector(look) - Vector(cam_pos)).to_track_quat("-Z", "Y").to_euler()
    cam.data.clip_start = 0.05
    s.camera = cam
    assert XL + 0.15 < cam_pos[0] < XR - 0.15 and YF + 0.15 < cam_pos[1], "the camera stands inside the room"

    def project(p):
        bpy.context.view_layer.update()
        v = world_to_camera_view(s, cam, Vector(p))
        return v.x * W, (1 - v.y) * H

    # Pin the isocentre to its place in the picture with a lens shift (keeps verticals as aimed).
    x0, y0 = project(iso)
    cam.data.shift_x, cam.data.shift_y = 0.1, 0.1
    x1, y1 = project(iso)
    cam.data.shift_x = 0.1 * (iso_px[0] - x0) / (x1 - x0)
    cam.data.shift_y = 0.1 * (iso_px[1] - y0) / (y1 - y0)

    def light(pos, size, power, col, aim, size_y=None):
        bpy.ops.object.light_add(type="AREA", location=pos)
        l = bpy.context.object
        l.data.size = size
        if size_y:
            l.data.shape = "RECTANGLE"
            l.data.size_y = size_y
        l.data.energy = power
        l.data.color = col
        l.rotation_euler = (Vector(aim) - Vector(pos)).to_track_quat("-Z", "Y").to_euler()
        l.visible_camera = False
        return l

    ix, iy, iz = iso
    # The room is lit by its ceiling panels. The helpers are weak and none is visible: a soft cool
    # fill from the wall behind the photographer, a rim strip and a frontal light that reach the
    # scanner only, and the upward bounce on the ceiling tiles (below).
    if FILL:
        light((cam_pos[0] + 0.3, YF + 0.15, 1.9), 2.6, FILL, (0.90, 0.95, 1.0), (ix, iy, iz + 0.2), size_y=1.6)
    rim = light((0.3, YB - 0.1, CEIL_Z - 0.12), 4.0, RIM, (1, 1, 1), (0.3, iy, iz + 0.9), size_y=0.2)
    rim.data.spread = math.radians(95)
    rim.light_linking.receiver_collection = scanner
    if BEAUTY:
        bl = light((-2.6, -4.6, 2.4), 2.2, BEAUTY, (1, 0.99, 0.97), (ix, iy - 1.0, iz + 0.1))
        bl.light_linking.receiver_collection = scanner
    if UPLIGHT:
        # What a lighter floor and the furniture of a working room would bounce up: a broad, weak
        # upward light that reaches the suspended ceiling only (not the bay), so that the tiles
        # are nearly as light as the walls, as in every photograph of such a room.
        up = bpy.data.collections.new("ceiling")
        for o in bpy.data.objects:
            if o.type == "MESH" and not o.hide_render:
                zs = [(o.matrix_world @ Vector(c)).z for c in o.bound_box]
                if min(zs) > CEIL_Z - 0.06 and max(zs) < CEIL_Z + 0.06:
                    up.objects.link(o)
        ul = light(((XL + XR) / 2, (YF + YB) / 2, 1.0), XR - XL - 0.6, UPLIGHT, (1.0, 0.99, 0.97), ((XL + XR) / 2, (YF + YB) / 2, 3.0), size_y=YB - YF - 0.6)
        ul.light_linking.receiver_collection = up
        ul.visible_glossy = False
        ul.data.use_shadow = False
    if through:
        # The patch of wall seen through the bore, lit from behind the magnet so the far opening
        # reads as an opening.
        c = Vector(cam_pos)
        d = Vector(iso) - c
        hit = c + d * ((YB - c.y) / d.y)
        bl = light((hit.x - 0.3, YB - 0.7, hit.z + 0.7), 0.5, BACK, (1, 1, 1), tuple(hit))
        bl.data.spread = math.radians(70)
    return cam


# ---------------------------------------------------------------------------------------------
# The void: no room at all
#
# The alternative to the magnet room. The scanner stands alone on a polished floor without an end,
# which dissolves into haze long before the horizon, under a sky that is only a gradient. Nothing
# stands beside it for scale: the size is told by the camera, which is close and wide and stands
# just above the table, well below the top of the magnet. The quench pipe has no ceiling to go to and
# simply rises out of the picture.


def smooth(m, x, lo, hi):
    """Smoothstep of socket x between lo and hi (sockets or numbers); returns the output socket."""
    nt = m.node_tree
    n = nt.nodes.new("ShaderNodeMapRange")
    n.interpolation_type = "SMOOTHSTEP"
    for k, v in ((0, x), (1, lo), (2, hi)):
        if isinstance(v, (int, float)):
            n.inputs[k].default_value = v
        else:
            nt.links.new(v, n.inputs[k])
    return n.outputs[0]


def void(s, cam_pos, look, lens, iso):
    scanner = bpy.data.collections.new("scanner")
    for o in bpy.data.objects:
        if not o.hide_render:
            scanner.objects.link(o)

    # Sky: the haze colour at the horizon, deepening upwards.
    nt = s.world.node_tree
    new, link = nt.nodes.new, nt.links.new
    tc = new("ShaderNodeTexCoord")
    sep = new("ShaderNodeSeparateXYZ")
    link(tc.outputs["Generated"], sep.inputs[0])
    mr = new("ShaderNodeMapRange")
    mr.inputs["From Min"].default_value, mr.inputs["From Max"].default_value = 0.0, ZENITH_AT
    link(sep.outputs["Z"], mr.inputs["Value"])
    pw = new("ShaderNodeMath")
    pw.operation = "POWER"
    link(mr.outputs[0], pw.inputs[0])
    pw.inputs[1].default_value = SKY_CURVE
    mix = new("ShaderNodeMix")
    mix.data_type = "RGBA"
    link(pw.outputs[0], mix.inputs[0])
    mix.inputs[6].default_value, mix.inputs[7].default_value = HAZE, ZENITH
    bg = nt.nodes["Background"]
    link(mix.outputs[2], bg.inputs[0])
    bg.inputs[1].default_value = SKY

    # Floor: dark polished ground that mirrors the magnet and, further out, turns into the haze.
    m = mat("ground", GROUND, rough=GROUND_ROUGH, coat=GROUND_COAT, spec=GROUND_SPEC)
    nt, b, new, link = nodes(m)
    if "Coat Roughness" in b.inputs:
        b.inputs["Coat Roughness"].default_value = GROUND_COAT_ROUGH
    geo = new("ShaderNodeNewGeometry")
    ln = new("ShaderNodeVectorMath")
    ln.operation = "LENGTH"
    link(geo.outputs["Position"], ln.inputs[0])
    dist = ln.outputs["Value"]
    # The haze. From a camera this low the floor is so foreshortened that fog by distance alone
    # would be a hard line under the horizon, so it also thickens with the flatness of the view:
    # full where the floor is seen edge-on, gone HAZE_ANGLE (a sine) below the horizon.
    fog = math_node(m, "SUBTRACT", 1.0, math_node(m, "EXPONENT", math_node(m, "MULTIPLY", math_node(m, "POWER", math_node(m, "DIVIDE", dist, HAZE_DIST), 2.0), -1.0)))
    inc = new("ShaderNodeSeparateXYZ")
    link(geo.outputs["Incoming"], inc.inputs[0])
    flat = math_node(m, "SUBTRACT", 1.0, smooth(m, inc.outputs["Z"], 0.0, HAZE_ANGLE))
    fog = math_node(m, "MAXIMUM", fog, flat)
    em = new("ShaderNodeEmission")
    em.inputs["Color"].default_value = HAZE
    em.inputs["Strength"].default_value = SKY
    ms = new("ShaderNodeMixShader")
    link(fog, ms.inputs[0])
    link(b.outputs[0], ms.inputs[1])
    link(em.outputs[0], ms.inputs[2])
    link(ms.outputs[0], nt.nodes["Material Output"].inputs["Surface"])
    bpy.ops.mesh.primitive_circle_add(vertices=96, radius=6000, fill_type="NGON", location=(0, 0, 0))
    bpy.context.object.data.materials.append(m)

    bpy.ops.object.camera_add(location=cam_pos)
    cam = bpy.context.object
    cam.data.lens = lens
    cam.rotation_euler = (Vector(look) - Vector(cam_pos)).to_track_quat("-Z", "Y").to_euler()
    cam.data.clip_start, cam.data.clip_end = 0.05, 20000
    s.camera = cam

    def light(pos, size, power, col, aim, size_y=None):
        bpy.ops.object.light_add(type="AREA", location=pos)
        l = bpy.context.object
        l.data.size = size
        if size_y:
            l.data.shape = "RECTANGLE"
            l.data.size_y = size_y
        l.data.energy = power
        l.data.color = col
        l.rotation_euler = (Vector(aim) - Vector(pos)).to_track_quat("-Z", "Y").to_euler()
        l.visible_camera = False
        return l

    ix, iy, iz = iso
    c = Vector(cam_pos)
    # A large soft key from above the camera's left shoulder, which also lays the shadow on the
    # floor; a cool kicker from the far right for the side and the table; a rim from behind and
    # above, for the scanner only, that draws its top edge against the sky.
    light((c.x - 3.0, c.y - 1.0, 6.5), 6.0, V_KEY, (1.0, 0.985, 0.96), (ix, iy - 0.5, iz))
    k = light((6.0, c.y + 1.0, 2.6), 4.0, V_KICK, (0.86, 0.94, 1.0), (ix, iy - 0.8, iz))
    k.light_linking.receiver_collection = scanner
    r = light((1.5, 6.0, 6.0), 5.0, V_RIM, (0.92, 0.97, 1.0), (ix, iy, iz + 1.0), size_y=1.5)
    r.light_linking.receiver_collection = scanner
    return cam


ENV = os.environ.get("SCANNER_ENV", "void")              # "void", or "suite" for the magnet room
assert ENV in ("void", "suite")
HAZE, ZENITH, GROUND = (0.80, 0.87, 0.89, 1), (0.13, 0.22, 0.26, 1), (0.06, 0.08, 0.09, 1)
SKY, ZENITH_AT, SKY_CURVE, HAZE_DIST, HAZE_ANGLE = 0.9, 0.8, 1.3, 60.0, 0.3
GROUND_ROUGH, GROUND_COAT, GROUND_COAT_ROUGH, GROUND_SPEC = 0.17, 0.28, 0.11, 0.4
V_KEY, V_KICK, V_RIM = 1300.0, 400.0, 700.0
for _k in ("SKY", "ZENITH_AT", "SKY_CURVE", "HAZE_DIST", "HAZE_ANGLE", "GROUND_ROUGH", "GROUND_COAT", "GROUND_COAT_ROUGH", "GROUND_SPEC", "V_KEY", "V_KICK", "V_RIM"):
    if os.environ.get("SCANNER_" + _k):
        globals()[_k] = float(os.environ["SCANNER_" + _k])


TEXTURES = os.environ.get("SCANNER_TEXTURES", "")       # a Poliigon texture library, if there is one
# Maps unpacked from the library's archives (licensed, git-ignored) are looked for here first.
LOCAL_TEXTURES = os.environ.get("SCANNER_LOCAL_TEXTURES", os.path.join(os.path.dirname(os.path.abspath(__file__)), "textures"))
SMUDGES = "FloorSmudgesLight 001/FloorSmudgesLight001_OVERLAY_VAR1_2K.jpg"     # floor: dull patches in the polish
WIPING = "WipingResidueLight 001/WipingResidueLight001_OVERLAY_2K.jpg"         # floor: mop arcs
SCUFFS = "ScuffsMedium 001/ScuffsMedium001_OVERLAY_2K.jpg"                     # floor: scuff marks
STUCCO_NRM = "Stucco04/3K/Stucco04_NRM_3K.jpg"          # fine relief: ceiling tiles, wall paint
STUCCO_COL = "Stucco04/3K/Stucco04_COL_VAR1_3K.jpg"     # tonal variation of the ceiling tiles
STUCCO_DISP = "Stucco04/3K/Stucco04_DISP_3K.jpg"        # its pits, as the fissures of the tiles
WOOD_COL = "WoodFine03/6K/WoodFine03_COL_VAR1_6K.jpg"   # veneer of the door leaf
WOOD_GLOSS = "WoodFine03/6K/WoodFine03_GLOSS_6K.jpg"
WOOD_NRM = "WoodFine03/6K/WoodFine03_NRM_6K.jpg"
MISSING = []
XL, XR, YF, YB = -3.3, 2.1, -5.4, 2.1                   # the room, in plan (the magnet is at the origin)
CEIL_Z, COFFER, COFFER_Z, GRID, WALL_T = 2.75, 0.9, 3.35, 0.6, 0.12
RAIL_Z = 0.88
PIPE_TOP = COFFER_Z if ENV == "suite" else 60.0         # where the quench pipe ends: in the ceiling bay, or far out of the picture
# Welded seams of the 2 m floor sheets, along the room. Only these two positions keep clear of the
# caption areas from all five cameras, so the sheet on the window side is laid as one wide piece.
SEAMS = (-3.0, -1.0)
FLOOR, FLOOR_ROUGH, FLOOR_COAT, FLOOR_COAT_ROUGH, WEAR_X = (0.27, 0.31, 0.34, 1), 0.14, 0.25, 0.10, -1.05
WALL, FEATURE, CEIL = (0.70, 0.70, 0.695, 1), (0.50, 0.59, 0.60, 1), (0.87, 0.87, 0.86, 1)
RAIL, WOOD, WOOD_MIX = (0.62, 0.66, 0.68, 1), (0.72, 0.68, 0.62, 1), 0.5
WIN = (0.25, 1.5, 1.02, 2.0)                            # control-room window: centre y, width, sill, head
DOOR_X = -1.2
LAMPS = [(i, j) for i in (-3, 2) for j in (-7, -5, -3, -1, 1)] + [(0, -6), (0, -3), (-5, -2), (-5, 2)]
DIFFUSERS, RETURNS = [(-2, 2), (-1, -4)], [(-4, 0)]
DIMMED, LAMP_DIM = [(2, -7), (2, -5)], 0.6              # the two panels nearest the camera on the window side
SPRINKLERS, SMOKE, CAMERA, SAGGING = [(-2, -2), (1, -4), (-4, -5), (1, 2)], (-2, 0), (-3, 2), [(-2, -3), (1, -2)]
WALL_CLOUD, WALL_GRIME, TILE_HOLES, MESH = 0.03, 0.04, 0.5, 0.2
GLASS = (0.42, 0.48, 0.47, 1)
STOOL = (-0.25, 0.62)                                   # step stool: x, and how far its front stands from the back wall
# PANEL_GLOW is what the camera sees of a lit panel, PANEL_REFL what the floor and the covers
# mirror of it (scene-linear; a white wall is about 0.6).
LAMP, LAMP_W, PANEL_GLOW, PANEL_REFL = (1.0, 0.985, 0.96), 19.0, 16.0, 16.0
FILL, RIM, BACK, BEAUTY, CTRL, BAY, UPLIGHT = 4, 12, 2, 2, 20, 2, 85
for _k in ("FILL", "RIM", "BACK", "BEAUTY", "CTRL", "BAY", "UPLIGHT", "LAMP_W", "PANEL_GLOW", "PANEL_REFL", "FLOOR_ROUGH", "FLOOR_COAT", "FLOOR_COAT_ROUGH", "WOOD_MIX",
           "LAMP_DIM", "WALL_CLOUD", "WALL_GRIME", "TILE_HOLES", "MESH"):      # overrides while tuning
    if os.environ.get("SCANNER_" + _k):
        globals()[_k] = float(os.environ["SCANNER_" + _k])


# ---------------------------------------------------------------------------------------------
# Shared parts


def head_coil(y, z_base, r):
    """A head coil on the cradle: a solid lower shell and a cage of four bars over it."""
    cz = z_base + 0.02 + r * 0.8
    finish(taper_box((2 * r + 0.07, 0.34), (2 * r + 0.02, 0.30), z_base - 0.005, z_base + 0.065, (0, y), bevel=0.012), "coil")
    shell = ring(r, r - 0.026, 0.30, (0, y, cz))
    cut(shell, box((1, 1, 1), (0, y, cz + 0.5 + 0.01)))
    finish(shell, "coil")
    for dy in (-0.135, 0.135):
        finish(torus(r - 0.018, 0.02, (0, y + dy, cz)), "coil")
    for deg in (18, 62, 118, 162):
        a = math.radians(deg)
        c = ((r - 0.014) * math.cos(a), y, cz + (r - 0.014) * math.sin(a))
        finish(turn_y(box((0.05, 0.28, 0.026), c, bevel=0.011, seg=4), c, math.pi / 2 - a), "coil")


def table(top, y_front, y_dock, y_back, frame_w, cradle_w, coil_r, coil_y, col_y=None, dock_low=0.30, sink=0.16):
    """Patient table. A thin white frame on a grey chassis runs from the foot end to the magnet
    (y_dock), where it widens downwards into a fairing that meets the magnet front; one tapered
    telescoping column carries it. The thin cradle with the mattress slides on top to y_back."""
    zf = top - 0.03                                   # top of the fixed frame
    fl = y_dock - y_front
    finish(box((frame_w, fl, 0.045), (0, y_front + fl / 2, zf - 0.0225), bevel=0.014, seg=5), "white")
    zb = zf - 0.085                                   # underside of the chassis
    finish(box((frame_w - 0.06, fl - 0.05, 0.05), (0, y_front + fl / 2 + 0.005, zb + 0.025), bevel=0.008, seg=3), "satin")
    for sx in (-1, 1):
        finish(box((0.03, fl - 0.12, 0.03), (sx * (frame_w / 2 - 0.022), y_front + fl / 2, zf + 0.008), bevel=0.011, seg=4), "white")
    # Foot end: a recessed grip between two bumpers.
    finish(box((frame_w - 0.26, 0.012, 0.018), (0, y_front + 0.004, zf - 0.0225)), "key")
    for sx in (-1, 1):
        finish(box((0.05, 0.02, 0.03), (sx * (frame_w / 2 - 0.07), y_front - 0.004, zf - 0.0225), bevel=0.008, seg=3), "satin")
    # Cradle and mattress.
    y0 = y_front + 0.1
    finish(box((cradle_w, y_back - y0, 0.03), (0, (y0 + y_back) / 2, top - 0.015), bevel=0.012, seg=4), "white")
    m0, m1 = y0 + 0.04, coil_y - 0.19
    seg = (m1 - m0) / 3
    for i in range(3):
        finish(box((cradle_w - 0.05, seg - 0.012, 0.04), (0, m0 + seg * (i + 0.5), top + 0.019), bevel=0.016, seg=5), "pad")
    # Knee bolster and a strap, for scale.
    finish(cyl(0.085, cradle_w - 0.09, (0, m0 + seg * 0.95, top - 0.005), axis="X", verts=48), "bolster")
    for sx in (-1, 1):
        finish(cyl(0.085, 0.004, (sx * (cradle_w - 0.09) / 2, m0 + seg * 0.95, top - 0.005), axis="X", verts=48), "pad")
    sy = m0 + seg * 1.95
    finish(box((cradle_w - 0.03, 0.055, 0.008), (0, sy, top + 0.039), bevel=0.003, seg=2), "strap")
    for sx in (-1, 1):
        finish(box((0.008, 0.055, 0.05), (sx * (cradle_w / 2 - 0.021), sy, top + 0.018)), "strap")
    finish(box((0.05, 0.065, 0.012), (cradle_w * 0.2, sy, top + 0.043), bevel=0.004, seg=2), "gun")
    head_coil(coil_y, top, coil_r)
    # A folded blanket left on the foot end.
    for k, (dx, dy, w_, d_) in enumerate(((0.0, 0.0, 0.10, 0.30), (0.006, -0.008, 0.11, 0.29), (-0.004, 0.006, 0.115, 0.285))):
        o = box((cradle_w - w_, d_, 0.024), (dx, m0 + 0.21 + dy, top + 0.039 + 0.012 + 0.022 * k), bevel=0.011, seg=4)
        o.rotation_euler = (0, 0, 0.03 * (k - 1))
        finish(o, "blanket")
    # Lift column: one tapered column in two telescoping sections with a small step between them,
    # on a thin base plate.
    if col_y is None:
        col_y = y_dock - 0.72
    h1 = zb * 0.42
    finish(box((0.40, 0.56, 0.02), (0, col_y, 0.024), bevel=0.006, seg=2), "satin")
    finish(box((0.37, 0.53, 0.014), (0, col_y, 0.007)), "dark")       # shadow gap: the plate stands on pads
    FOOT[:] = [(sx * 0.20, col_y + sy * 0.28, 0.0) for sx in (-1, 1) for sy in (-1, 1)]
    finish(taper_box((0.34, 0.50), (0.315, 0.455), 0.025, h1, (0, col_y), bevel=0.016), "white")
    finish(taper_box((0.288, 0.425), (0.26, 0.37), h1 - 0.05, zb + 0.01, (0, col_y), bevel=0.016), "white")
    # Dock: the chassis widens downwards into a fairing that runs into the magnet front.
    fw = frame_w - 0.06
    prof = [(y_dock + sink, zb + 0.02), (y_dock - 0.36, zb + 0.02), (y_dock - 0.36, zb - 0.07),
            (y_dock - 0.05, dock_low), (y_dock + sink, dock_low)]
    finish(prism(fillet(prof, (0, 0, 0.035, 0.08, 0), closed=True), -fw / 2, fw / 2, bevel=0.016), "white")
    # Table controls, inset in the side of the frame.
    cy = y_dock - 0.62
    finish(box((0.008, 0.2, 0.03), (-frame_w / 2 - 0.001, cy, zf - 0.0225), bevel=0.002, seg=2), "dark")
    for i, m in enumerate(("green", "amber", "key")):
        finish(cyl(0.006, 0.004, (-frame_w / 2 - 0.006, cy - 0.06 + 0.06 * i, zf - 0.0225), axis="X", verts=16), m)


def coldhead(x, y, z, sink, back=(-0.26, 0.36), flat_check=None):
    """Service boss on top of the magnet with the cryocooler (the one metallic part), its helium
    lines and the quench pipe. `z` is the boss's flat top, `sink` how far it reaches down into the
    shell. The pipe stands behind and to the left of the cold head, rises half a metre, turns and
    runs back to the wall; the two lines follow it."""
    px, py = x + back[0], y + back[1]
    rr, rnd = 0.21, 0.02
    for c in ((x, y), (px, py)):
        b = cyl(rr, sink, (c[0], c[1], z - sink / 2), axis="Z")
        m = b.modifiers.new("b", "BEVEL")
        m.width, m.segments, m.limit_method = rnd, 4, "ANGLE"
        finish(b, "white")
    place([finish(box((math.hypot(*back), 2 * rr, sink), (0, 0, 0), bevel=rnd, seg=4), "white")],
          ((x + px) / 2, (y + py) / 2, z - sink / 2), math.atan2(back[1], back[0]))
    # Cryocooler: flange with bolts, cylinder, motor head with two brass line fittings.
    assert 0.18 <= rr - rnd + 1e-6, "flanges must stand on the flat of the boss"
    finish(cyl(0.18, 0.035, (x, y, z + 0.0175), axis="Z"), "white")
    finish(cyl(0.15, 0.04, (x, y, z + 0.055), axis="Z"), "metal")
    for k in range(10):
        a = math.tau * k / 10
        finish(cyl(0.012, 0.016, (x + 0.125 * math.cos(a), y + 0.125 * math.sin(a), z + 0.082), axis="Z", verts=12), "gun")
    finish(cyl(0.082, 0.34, (x, y, z + 0.245), axis="Z"), "metal")
    for dz in (0.2, 0.3):
        finish(cyl(0.087, 0.012, (x, y, z + dz), axis="Z"), "gun")
    finish(cyl(0.105, 0.05, (x, y, z + 0.44), axis="Z"), "metal")
    zm = z + 0.53
    finish(box((0.2, 0.22, 0.13), (x, y, zm), bevel=0.03, seg=5), "gun")
    finish(cyl(0.045, 0.05, (x, y, zm + 0.085), axis="Z", verts=32), "metal")
    # Service port between the two.
    sx, sy = (x + px) / 2, (y + py) / 2
    finish(cyl(0.03, 0.08, (sx, sy, z + 0.04), axis="Z", verts=32), "metal")
    finish(cyl(0.038, 0.02, (sx, sy, z + 0.088), axis="Z", verts=32), "gun")
    # Quench pipe: painted, flanged at the foot and at one joint, straight up through the raised
    # bay of the ceiling to the roof, with a collar where it leaves the room.
    rp, zj = 0.085, z + 0.42
    pipe([(px, py, z), (px, py, PIPE_TOP)], rp, "pipe")
    finish(cyl(0.135, 0.04, (px, py, z + 0.02), axis="Z"), "white")
    for dz in (0.0, 0.03):
        finish(cyl(rp + 0.026, 0.02, (px, py, zj - dz), axis="Z"), "pipe")
    for dz_, r_ in ((0.015, rp + 0.06), (0.045, rp + 0.025)):
        finish(cyl(r_, 0.03, (px, py, PIPE_TOP - dz_), axis="Z"), "pipe")
    # Helium supply and return: corrugated steel lines off the motor head, one above the other,
    # across to the riser and up it under two clamps.
    ro = rp + 0.019
    for dy, dz, deg in ((-0.05, 0.03, 262), (0.05, -0.03, 212)):
        a = math.radians(deg)
        hx, hy = px + ro * math.cos(a), py + ro * math.sin(a)
        zh = zm + dz
        finish(cyl(0.028, 0.06, (x - 0.125, y + dy, zh), axis="X", verts=24), "brass")
        tube([(x - 0.14, y + dy, zh), (x - 0.21, y + dy, zh), ((x - 0.24 + hx) / 2, (y + dy + hy) / 2 - 0.03, zh + 0.01),
              (hx, hy, zh + 0.10), (hx, hy, zh + 0.30), (hx, hy, PIPE_TOP - 0.03)], 0.015, "hose")
    for zc_ in (zm + 0.26, zm + 0.26 + 0.55):
        if zc_ < PIPE_TOP - 0.12:
            finish(cyl(rp + 0.04, 0.03, (px, py, zc_), axis="Z"), "satin")
    return (x, y, z + 0.25)


def panel(loc, rot_z=0.0, w=0.17, h=0.30, tilt=0.0, alt=False):
    """Control panel on a flat surface: satin bezel, dark glass, a screen with a few UI blocks,
    two status LEDs and a key row. Built facing -Y with its back on the surface; `alt` gives the
    second screen layout."""
    p = []
    p.append(finish(box((w + 0.022, 0.016, h + 0.022), (0, -0.004, 0), bevel=0.012, seg=4), "satin"))
    p.append(finish(box((w, 0.016, h), (0, -0.007, 0), bevel=0.006, seg=3), "dark"))
    sw, sh = w * 0.74, h * 0.36
    sz = h * 0.2
    p.append(finish(box((sw, 0.004, sh), (0, -0.0155, sz)), "screen"))
    if alt:
        p.append(finish(box((sw * 0.34, 0.003, sh * 0.62), (-sw * 0.24, -0.0172, sz + sh * 0.05)), "ui"))
        for k in range(3):
            p.append(finish(box((sw * 0.34, 0.003, sh * 0.1), (sw * 0.2, -0.0172, sz + sh * (0.28 - 0.2 * k))), "ui" if k == 0 else "key"))
    else:
        p.append(finish(box((sw * 0.8, 0.003, sh * 0.16), (0, -0.0172, sz + sh * 0.28)), "ui"))
        p.append(finish(box((sw * 0.36, 0.003, sh * 0.34), (-sw * 0.22, -0.0172, sz - sh * 0.12)), "ui"))
        p.append(finish(box((sw * 0.3, 0.003, sh * 0.1), (sw * 0.2, -0.0172, sz - sh * 0.05)), "key"))
        p.append(finish(box((sw * 0.3, 0.003, sh * 0.1), (sw * 0.2, -0.0172, sz - sh * 0.24)), "key"))
    kz = -h * 0.14
    for i, m in enumerate(("green", "amber")):
        p.append(finish(cyl(0.007, 0.004, (-sw * 0.38 + 0.03 * i, -0.016, kz), verts=16), m))
    for i in range(3):
        p.append(finish(box((sw * 0.26, 0.004, h * 0.085), (sw * (i - 1) * 0.36, -0.016, kz - h * 0.14), bevel=0.0015, seg=2), "key"))
    p.append(finish(cyl(min(w, h) * 0.11, 0.008, (0, -0.017, kz - h * 0.14 - h * 0.15), verts=24), "key"))
    return place(p, loc, rot_z, tilt)


def bore_fit(zc, r, yf, yb, flare, fd, top, rear=0.0):
    """What is around and inside a round bore: bezel, teal ring, liner, bed rail, lights, laser.
    `yf` is the flat face the funnel opens in."""
    R = r + flare
    Rt = R + 0.07
    finish(ring(Rt, R - 0.003, 0.02, (0, yf - 0.002, zc)), "satin")
    finish(torus(Rt, 0.015, (0, yf - 0.006, zc)), "accent")
    liner_fit(zc, r, yf + fd, yb - rear, top)
    # Positioning-laser lens over the entrance.
    finish(box((0.06, 0.02, 0.032), (0, yf - 0.006, zc + Rt + 0.055), bevel=0.006, seg=3), "satin")
    finish(cyl(0.009, 0.006, (0, yf - 0.017, zc + Rt + 0.055), verts=16), "dark")
    return Rt


def liner_fit(zc, r, y0, yb, top, strips=((68, 0.08, 0.92), (112, 0.08, 0.92)), material="lining"):
    ri = r - 0.012
    finish(ring(r + 0.004, ri, yb - y0 - 0.02, (0, (y0 + yb) / 2, zc)), material)
    # Bed rail the cradle slides on, when the bore is wide enough to take the table.
    zr = top - 0.03 if top is not None else zc - r
    if (zc - zr) < ri - 0.03:
        half = math.sqrt(ri * ri - (zc - zr) ** 2)
        finish(box((2 * half + 0.01, yb - y0 - 0.04, 0.03), (0, (y0 + yb) / 2, zr - 0.015)), "lining")
    # Light strips along the bore, let into the liner.
    for deg, f0, f1 in strips:
        a = math.radians(deg)
        c = ((ri - 0.001) * math.cos(a), y0 + (yb - y0) * (f0 + f1) / 2, zc + (ri - 0.001) * math.sin(a))
        finish(turn_y(box((0.025, (yb - y0) * (f1 - f0), 0.006), c), c, math.pi / 2 - a), "glow")


def vents(bodies, x_face, y, z, n=7, length=0.45, pitch=0.045):
    """Slots cut into a flat side at x = x_face (facing -X), with a dark backing inside."""
    for i in range(n):
        c = box((0.07, length, 0.02), (x_face, y, z + pitch * i), bevel=0.008, seg=3)
        for b in bodies:
            cut(b, c)
    finish(box((0.006, length + 0.02, pitch * (n - 1) + 0.04), (x_face + 0.025, y, z + pitch * (n - 1) / 2)), "dark")


def badge(loc, rot_z=0.0, length=0.30, tilt=0.0):
    """Maker's label: a small light-grey plate with a teal bar and two lines of 'type'."""
    h = length * 0.24
    p = [finish(box((length, 0.008, h), (0, -0.001, 0), bevel=0.003, seg=2), "lining"),
         finish(box((length * 0.36, 0.003, h * 0.42), (-length * 0.26, -0.0055, 0)), "accent"),
         finish(box((length * 0.34, 0.003, h * 0.14), (length * 0.2, -0.0055, h * 0.14)), "key"),
         finish(box((length * 0.24, 0.003, h * 0.14), (length * 0.15, -0.0055, -h * 0.14)), "key")]
    return place(p, loc, rot_z, tilt)


# ---------------------------------------------------------------------------------------------
# The scanners


def outline(hw, height, rt, zb=-0.4, n=16, ns=10, nb=14, nt=8):
    """Front profile of a closed magnet's cover as a fixed number of points: flat sides, flat top,
    large radii where they meet."""
    pts = [(-hw + 2 * hw * k / nb, zb) for k in range(nb)]
    pts += [(hw, zb + (height - rt - zb) * k / ns) for k in range(ns)]
    pts += [(hw - rt + rt * math.cos(math.pi / 2 * k / n), height - rt + rt * math.sin(math.pi / 2 * k / n)) for k in range(n)]
    pts += [((hw - rt) * (1 - 2 * k / nt), height) for k in range(nt)]
    pts += [(-hw + rt - rt * math.sin(math.pi / 2 * k / n), height - rt + rt * math.cos(math.pi / 2 * k / n)) for k in range(n)]
    pts += [(-hw, height - rt - (height - rt - zb) * k / ns) for k in range(ns)]
    return pts


def gantry(hw, height, rt, yf, yb, front, crown, centre, seam_y=None):
    """Cover of a closed magnet, skinned ring by ring: a crowned fascia (y = yf - crown(x, z)), a
    round of radius `front` to the flat sides and top, an optional shallow joint groove at seam_y,
    and the same round to a flat back."""
    cx, cz = centre
    inner = outline(hw - front, height - front, rt - front)
    c_in = [crown(x, z) for x, z in inner]
    rings = []
    for k in range(13):
        s = 0.08 + 0.92 * k / 12
        ring_ = [(cx + s * (x - cx), cz + s * (z - cz)) for x, z in inner]
        rings.append([(x, yf - crown(x, z), z) for x, z in ring_])
    for k in range(1, 11):
        th = math.pi / 2 * k / 10
        o = front * math.sin(th)
        rings.append([(x, yf - c + front * (1 - math.cos(th)), z)
                      for (x, z), c in zip(outline(hw - front + o, height - front + o, rt - front + o), c_in)])
    full = outline(hw, height, rt)
    if seam_y is not None:
        rings.append([(x, seam_y - 0.004, z) for x, z in full])
        rings.append([(x, seam_y, z) for x, z in outline(hw - 0.005, height - 0.005, rt - 0.005)])
        rings.append([(x, seam_y + 0.004, z) for x, z in full])
    for k in range(0, 11):
        th = math.pi / 2 * k / 10
        o = front * math.cos(th)
        rings.append([(x, yb - front + front * math.sin(th), z)
                      for x, z in outline(hw - front + o, height - front + o, rt - front + o)])
    return loft(rings)


def closed(s, r=0.30, depth=1.75, width=2.2, height=2.25, rt=0.45, flare=0.12, fd=0.18, panel_x=0.83, ch_x=0.30):
    """A closed magnet: an upper cover with a crowned front, a lower cover tucked in under it, and a
    flat front ring standing proud around the funnel."""
    zc = 1.08
    yf, yb = -depth / 2, depth / 2
    hw = width / 2
    top = zc - r * 0.55
    bulge, tuck = 0.08, 0.045
    split = zc - 0.02

    def crown(x, z):
        u, v = min(abs(x) / hw, 1), max(-1.0, min(1.0, (z - zc) / 1.25))
        return bulge * (1 - u * u) * (1 - 0.55 * v * v)

    up = gantry(hw, height, rt, yf, yb, 0.10, crown, (0, zc), seam_y=yf + 0.40)
    cut(up, box((width + 1, depth + 1, 2.0), (0, 0, split - 1.0)))
    lo = gantry(hw - tuck, split + 0.06, 0.09, yf + tuck, yb - tuck, 0.06, crown, (0, 0.55))
    cut(lo, box((width + 1, depth + 1, 1.0), (0, 0, 0.08 - 0.5)))
    # Front ring: a flat collar around the funnel, proud of the crowned fascia.
    Rs = r + flare + 0.2
    yc = yf - bulge - 0.012
    y1 = yc + fd + 0.02                                # the whole funnel is in the collar
    col = cyl(Rs, y1 - yc, (0, (yc + y1) / 2, zc))
    b = col.modifiers.new("b", "BEVEL")
    b.width, b.segments, b.limit_method = 0.012, 5, "ANGLE"
    ext = 0.06
    bore = cyl(r, depth + 1.0, (0, 0, zc))
    cut(col, bore)
    cut(col, cyl(r, fd + ext, (0, yc + (fd - ext) / 2, zc), r2=r + flare * (1 + ext / fd)))
    seat = cyl(Rs - 0.02, 1.0, (0, y1 - 0.01 - 0.5, zc))  # the covers are open where the collar sits
    rear = cyl(r + 0.10, 0.14, (0, yb - 0.07 + 0.001, zc), r2=r)
    for o in (up, lo):
        cut(o, bore)
        cut(o, seat)
        cut(o, rear)
    # Left side: a grey service panel with recessed vents on the lower cover, a hatch seam above
    # the split where the flat side is tall enough.
    xl = -(hw - tuck)
    flat = depth / 2 - tuck - 0.06 - 0.04
    vy, vl = 0.26, 0.42
    assert vy + vl / 2 + 0.08 < flat and 0.30 + 7 * 0.045 + 0.06 < split
    plate = box((0.012, vl + 0.16, 0.50), (xl, vy, 0.46), bevel=0.004, seg=2)
    vents([lo, plate], xl, vy, 0.30, n=7, length=vl)
    finish(plate, "lining")
    if split + 0.36 + 0.24 < height - rt:
        cut(up, frame_cutter((0.03, 0.46, 0.36), (-hw, 0.24, split + 0.36)))
    finish(up, "white", wn=False)
    finish(lo, "shell2", wn=False)
    finish(col, "white2")
    finish(box((2 * (hw - tuck) - 0.12, depth - 2 * tuck - 0.12, 0.09), (0, 0, 0.045)), "toe")

    Rt = bore_fit(zc, r, yc, yb, flare, fd, top, rear=0.14)
    assert Rt + 0.075 < Rs - 0.012 and panel_x - 0.1 > Rs and panel_x + 0.1 < hw - 0.10
    for sx in (-1, 1):
        follow(panel((sx * panel_x, yf, zc + 0.2), alt=sx > 0), crown)
    # Maker's label on the fascia, upper left.
    bx, bz = -0.36, zc + Rs + 0.09
    edge = height - rt + math.sqrt(max(rt * rt - max(abs(bx) + 0.15 - (hw - rt), 0) ** 2, 0))
    assert bz + 0.04 < edge - 0.10, "badge must sit on the fascia"
    follow(badge((bx, yf, bz)), crown)

    cradle_w = 2 * (math.sqrt(r * r - (zc - top + 0.035) ** 2) - 0.03)
    table(top, yf - 1.9, yc + 0.03, yf + 0.62, cradle_w + 0.14, cradle_w, min(0.15, r * 0.5), yc - 0.12, sink=0.20)
    ch = coldhead(ch_x, 0.0, height + 0.04, 0.10)
    return (0, 0, zc), ch


def drum(zc, r, depth, R, edge, bulge, seam=0.36):
    """A turned cover: crowned front face, rounds of radius `edge`, a shallow joint groove between
    the front and rear covers, flat back."""
    yf, yb = -depth / 2, depth / 2
    flat = R - edge
    n = 12
    prof = [(r + (flat - r) * k / n, yf - bulge * (1 - (r + (flat - r) * k / n) ** 2 / flat ** 2)) for k in range(n)]
    prof += [(flat + edge * math.sin(math.pi / 2 * k / n), yf + edge * (1 - math.cos(math.pi / 2 * k / n))) for k in range(n + 1)]
    ys = yf + seam
    prof += [(R, ys - 0.004), (R - 0.005, ys), (R, ys + 0.004)]
    prof += [(flat + edge * math.cos(math.pi / 2 * k / n), yb - edge + edge * math.sin(math.pi / 2 * k / n)) for k in range(n + 1)]
    prof += [(r, yb)]
    return lathe(prof, "Y", (0, 0, zc))


def side_seam(d, R, length, z):
    """A shallow split line along both flanks of a drum, on the cylindrical part only."""
    for sx in (-1, 1):
        cut(d, box((0.2, length, 0.005), (sx * (R - 0.006 + 0.1), 0, z)))


def short(s):
    """A short magnet: a drum barely a metre long on a grey base."""
    zc, r, depth, R, flare, fd, bulge = 1.14, 0.30, 1.05, 0.98, 0.15, 0.18, 0.05
    edge = 0.13
    flat = R - edge
    yf, yb = -depth / 2, depth / 2
    top = zc - r * 0.55

    def crown(x, z):
        return bulge * (1 - min(math.hypot(x, z - zc) / flat, 1) ** 2)

    d = drum(zc, r, depth, R, edge, bulge)
    Rs = r + flare + 0.16
    yc = yf - bulge - 0.012
    y1 = yc + fd + 0.02                                # the whole funnel is in the collar
    col = cyl(Rs, y1 - yc, (0, (yc + y1) / 2, zc))
    b = col.modifiers.new("b", "BEVEL")
    b.width, b.segments, b.limit_method = 0.012, 5, "ANGLE"
    ext = 0.06
    cut(col, cyl(r, depth + 1.0, (0, 0, zc)))
    cut(col, cyl(r, fd + ext, (0, yc + (fd - ext) / 2, zc), r2=r + flare * (1 + ext / fd)))
    cut(d, cyl(Rs - 0.02, 1.0, (0, y1 - 0.01 - 0.5, zc)))  # the drum is open where the collar sits
    cut(d, cyl(r + 0.14, 0.14, (0, yb - 0.07 + 0.001, zc), r2=r))
    side_seam(d, R, depth - 2 * edge - 0.04, zc - 0.02)
    finish(d, "white", wn=False)
    finish(col, "white2")
    # Base: a grey stand running to the floor, with a toe-kick, two seams and vents in its flat side.
    bw, bd, bh = 1.6, depth - 0.1, 0.62
    assert zc - math.sqrt(R * R - (bw / 2) ** 2) < bh - 0.03, "the base must run into the drum"
    base = box((bw, bd, bh + 0.4), (0, 0, bh / 2 - 0.2), bevel=0.06)
    cut(base, box((bw + 1, bd + 1, 1.0), (0, 0, 0.08 - 0.5)))
    cut(base, box((0.006, bd + 0.4, bh + 1), (-0.45, 0, 0.3)))
    cut(base, box((0.006, bd + 0.4, bh + 1), (0.45, 0, 0.3)))
    vents([base], -bw / 2, 0.06, 0.2, n=5, length=0.40)
    finish(base, "shell2")
    finish(box((bw - 0.12, bd - 0.12, 0.09), (0, 0, 0.045)), "toe")

    Rt = bore_fit(zc, r, yc, yb, flare, fd, top, rear=0.14)
    px, pz, pw, ph = 0.70, zc + 0.12, 0.13, 0.22
    assert Rt + 0.075 < Rs - 0.012
    assert px - pw / 2 - 0.012 > Rs + 0.01 and math.hypot(px + pw / 2 + 0.012, pz - zc + ph / 2 + 0.012) < flat
    for sx in (-1, 1):
        follow(panel((sx * px, yf, pz), w=pw, h=ph, alt=sx > 0), crown)
    bz = zc + Rs + 0.12
    assert math.hypot(0.13, bz - zc + 0.04) < flat
    follow(badge((0, yf, bz), length=0.26), crown)

    cradle_w = 2 * (math.sqrt(r * r - (zc - top + 0.035) ** 2) - 0.03)
    table(top, yf - 1.9, yc + 0.03, yf + 0.6, cradle_w + 0.14, cradle_w, 0.15, yc - 0.12, dock_low=0.36, sink=0.14)
    cx, cy, back = 0.13, -0.18, (-0.26, 0.36)
    assert cy - 0.21 >= -(depth / 2 - edge) - 0.005 and cy + back[1] + 0.21 <= depth / 2 - edge + 0.005, "boss must fit the flat of the crest"
    ch = coldhead(cx, cy, zc + R + 0.03, 0.12, back=back)
    return (0, 0, zc), ch


def head(s):
    """A compact head-only magnet: a small bore in a long, narrow cryostat on saddle legs. The
    couch stops at the magnet; the entrance is a wide shallow dish that takes the shoulders and
    runs smoothly into the bore."""
    zc, r, depth, R, bulge = 1.15, 0.20, 1.7, 0.78, 0.03
    edge = 0.12 * R
    flat = R - edge
    yf, yb = -depth / 2, depth / 2
    top = zc - 0.16
    a, b, fd = 0.47, 0.31, 0.17                        # shoulder dish: half width, half height, depth
    ri = r - 0.012                                     # inside of the liner: the dish runs into it flush

    def crown(x, z):
        return bulge * (1 - min(math.hypot(x, z - zc) / flat, 1) ** 2)

    d = drum(zc, r, depth, R, edge, bulge)
    # The dish, as one funnel: an ellipse at the mouth turning into the round bore.
    rings = []
    for u in (-0.6, -0.3) + tuple(k / 14 for k in range(15)) + (1.2,):
        g = 1 - math.sin(min(max(u, 0), 1) * math.pi / 2) - (min(u, 0)) * math.pi / 2
        ax, bz_, cz_ = ri + (a - ri) * g, ri + (b - ri) * g, zc - 0.03 * min(g, 1)
        rings.append([(ax * math.cos(math.tau * k / 96), yf + fd * u, cz_ + bz_ * math.sin(math.tau * k / 96)) for k in range(96)])
    cut(d, loft(rings))
    cut(d, cyl(r, depth, (0, yf + fd + 0.03 + depth / 2, zc)))
    side_seam(d, R, depth - 2 * edge - 0.04, zc - 0.03)
    finish(d, "white", wn=False)
    follow([finish(torus(1.0, 0.03, (0, yf - 0.004, zc - 0.03), scale=(a + 0.035, 0.5, b + 0.035)), "accent")], crown)
    liner_fit(zc, r, yf + fd + 0.03, yb, None, strips=((75, 0.35, 0.9),), material="bore")
    follow([finish(box((0.06, 0.02, 0.032), (0, yf - 0.006, zc + b + 0.07), bevel=0.006, seg=3), "satin"),
            finish(cyl(0.009, 0.006, (0, yf - 0.017, zc + b + 0.07), verts=16), "dark")], crown)
    # Saddle legs down to the floor.
    for sy in (-0.5, 0.5):
        leg = box((1.2, 0.3, 1.0), (0, sy, 0.63 - 0.5), bevel=0.07)
        cut(leg, box((2, 1, 1.0), (0, sy, 0.08 - 0.5)))
        cut(leg, box((1.6, 0.5, 0.006), (0, sy, 0.26)))
        finish(leg, "white")
        finish(box((1.08, 0.18, 0.09), (0, sy, 0.045)), "toe")
    px, pz, pw, ph = 0.40, zc + 0.40, 0.105, 0.17
    assert math.hypot(px + pw / 2 + 0.012, pz - zc + ph / 2 + 0.012) < flat
    # One small panel at the upper left, the label opposite it.
    follow(panel((-px, yf, pz), w=pw, h=ph), crown)
    follow(badge((px - 0.02, yf, pz), length=0.2), crown)
    # Short couch: the cradle stops at the dish lip, with the coil standing clear of the entrance.
    table(top, yf - 1.75, yf - 0.01, yf + 0.03, 0.5, 0.38, 0.115, yf - 0.25, dock_low=0.52, sink=0.12)
    ch = coldhead(0.13, -0.1, zc + R + 0.03, 0.12)
    return (0, 0, zc), ch


def open_magnet(s):
    """An open low-field magnet: two tapered pole discs held apart by a pair of yoke posts that
    run from the floor to the upper pole, outside both."""
    zc, R, gap, thick, edge, lean = 1.02, 1.05, 0.46, 0.5, 0.12, 0.055
    z_low = zc - gap / 2 - thick
    zface = zc - gap / 2

    def side(z):                                       # radius of the lower pole's flank at height z
        return R - lean * (z - z_low) / thick

    zs = z_low + thick / 2 - 0.10
    prof = [(0, z_low), (R, z_low), (side(zs - 0.004), zs - 0.004), (side(zs) - 0.005, zs), (side(zs + 0.004), zs + 0.004),
            (R - lean, zface), (0, zface)]
    prof = fillet(prof, (0, 0.03, 0, 0, 0, edge, 0), n=12)
    # Teal ring at the middle of the round between face and flank.
    p0, p1, p2 = Vector((R, z_low)), Vector((R - lean, zface)), Vector((0, zface))
    bis = ((p0 - p1).normalized() + (p2 - p1).normalized()).normalized()
    mid = p1 + bis * (edge / math.sin((p0 - p1).angle(p2 - p1) / 2) - edge)
    for sz in (-1, 1):
        flip = (lambda z: z) if sz < 0 else (lambda z: 2 * zc - z)
        finish(lathe([(rho, flip(z)) for rho, z in prof], "Z", (0, 0, 0)), "white", wn=False)
        zf_ = zc + sz * gap / 2
        finish(cyl(R - 0.2, 0.024, (0, 0, zf_ - sz * 0.01), axis="Z"), "satin")
        tr = torus(mid.x, 0.016, (0, 0, flip(mid.y)), axis="Z")
        if sz < 0:
            # The lower ring stops under the table: its front right is hidden but for a stray sliver.
            cut(tr, box((1.2, 1.4, 0.2), (0.22 + 0.6, -0.7, flip(mid.y))))
        finish(tr, "accent")
    # Soft light in the gap, from the upper pole.
    finish(ring(0.76, 0.50, 0.006, (0, 0, zc + gap / 2 - 0.024), axis="Z"), "glow")
    # Yoke posts: rounded slabs from the floor to the upper pole, standing outside both poles.
    z_top = zc + gap / 2 + thick - 0.15
    for sx in (-1, 1):
        col = box((0.46, 0.60, z_top + 0.4), (sx * 0.80, 0.66, (z_top - 0.4) / 2), bevel=0.16, seg=10)
        cut(col, box((1, 1, 1.0), (sx * 0.80, 0.66, 0.08 - 0.5)))
        cut(col, box((0.6, 0.8, 0.005), (sx * 0.80, 0.66, zc)))
        finish(col, "white")
        finish(box((0.34, 0.48, 0.09), (sx * 0.80, 0.66, 0.045)), "toe")
    # The lower pole stands on a recessed grey drum with a toe-kick.
    finish(cyl(R - 0.13, z_low + 0.05 - 0.08, (0, 0, 0.08 + (z_low + 0.05 - 0.08) / 2), axis="Z"), "shell2")
    finish(cyl(R - 0.19, 0.09, (0, 0, 0.045), axis="Z"), "toe")
    # Control panel and label on the flank of the upper pole, turned and leaned to follow it.
    zu = zc + gap / 2 + thick / 2
    ru = side(2 * zc - (zu - 0.03))
    tilt = math.atan(lean / thick)
    for deg, what in ((-24, "panel"), (16, "badge")):
        a_ = math.radians(deg)
        loc = ((ru - 0.004) * math.sin(a_), -(ru - 0.004) * math.cos(a_), zu - 0.03)
        if what == "panel":
            panel(loc, rot_z=a_, w=0.2, h=0.15, tilt=tilt)
        else:
            badge(loc, rot_z=a_, length=0.26, tilt=tilt)
    # Table: the frame stops at the pole, the cradle runs over a carrier on the lower pole face.
    top = zc - 0.12
    finish(box((0.46, 1.25, top - 0.03 - zface + 0.01), (0, -0.28, (top - 0.03 + zface - 0.01) / 2), bevel=0.012, seg=3), "lining")
    table(top, -2.55, -1.07, 0.3, 0.62, 0.5, 0.13, -0.3, col_y=-1.07 - 0.66, dock_low=0.42, sink=0.25)
    ch = coldhead(0.30, 0.0, zc + gap / 2 + thick + 0.04, 0.10)
    return (0, 0, zc), ch


# name: (builder, then for the magnet room: camera position, aim point, lens, where the isocentre
# must land in the picture)
SCANNERS = {
    "closed": (lambda s: closed(s), (-2.02, -5.15, 1.45), (-0.12, -0.9, 1.2), 40, (298, 296)),
    "wide": (lambda s: closed(s, r=0.35, depth=1.45, width=2.2, height=2.06, rt=0.8, flare=0.14, panel_x=0.89, ch_x=0.26),
             (-2.02, -5.15, 1.45), (-0.12, -0.9, 1.2), 40, (298, 296)),
    "short": (short, (-3.04, -5.06, 1.45), (-0.12, -0.9, 1.2), 42, (298, 292)),
    "head": (head, (-2.47, -5.12, 1.45), (-0.12, -0.8, 1.15), 40, (296, 283)),
    "open": (open_magnet, (-1.80, -5.2, 1.45), (-0.15, -0.75, 1.1), 40, (300, 294)),
}
# The cameras of the void: position, aim point, lens. Just above the table, close and wide.
VOID_CAMS = {
    "closed": ((-1.9, -3.4, 1.02), (0.12, -0.6, 1.2), 21),
    "wide": ((-1.9, -3.3, 1.02), (0.12, -0.6, 1.17), 21),
    "short": ((-1.75, -3.05, 1.0), (0.12, -0.6, 1.15), 21),
    "head": ((-1.6, -3.0, 0.98), (0.3, -0.7, 1.05), 20),
    "open": ((-1.85, -3.2, 1.02), (0.12, -0.7, 1.04), 21),
}
if os.environ.get("SCANNER_CAM"):                       # "x y z  x y z  lens", for all, while framing
    _c = [float(v) for v in os.environ["SCANNER_CAM"].split()]
    VOID_CAMS = {n: (tuple(_c[0:3]), tuple(_c[3:6]), _c[6]) for n in VOID_CAMS}
THROUGH = ("closed", "wide", "short")     # the far end of the bore is in view

def srgb(u):
    """sRGB encoding, continued above 1 so that the shoulder has something to roll off."""
    return np.where(u <= 0.0031308, 12.92 * u, 1.055 * np.power(np.maximum(u, 1e-8), 1 / 2.4) - 0.055)


def blur(a, sigma):
    """Gaussian blur of an (H, W, C) array, edges mirrored."""
    r = max(1, int(3 * sigma + 0.5))
    k = np.exp(-0.5 * (np.arange(-r, r + 1) / sigma) ** 2)
    k /= k.sum()
    for ax in (0, 1):
        p = np.pad(a, [(r, r) if i == ax else (0, 0) for i in range(a.ndim)], mode="reflect")
        n = a.shape[ax]
        a = sum(k[i] * (p[i:i + n] if ax == 0 else p[:, i:i + n]) for i in range(2 * r + 1))
    return a


def develop(lin, seed):
    """From the scene-linear render to the picture, in the order a camera does it: veiling glare
    round whatever is far brighter than white, exposure, a shoulder that lets only lamps and
    specular cores reach 255, a slight toe, in-camera sharpening, a faint vignette in the upper
    corners and fine grain. Returns (H, W, 3) uint8, top row first."""
    lin = lin * 2.0 ** EV * np.array(WB)
    hot = np.clip(lin - BLOOM_T, 0, 12)
    lin = lin + BLOOM * (0.65 * blur(hot, 3.5) + 0.35 * blur(hot, 14.0))
    d = srgb(lin)
    d = np.where(d > KNEE, KNEE + (1 - KNEE) * (1 - np.exp(-(d - KNEE) / SHOULDER)), d)
    d = d - TOE * 4 * d * (1 - d) ** 3
    d = d + SHARP * (d - blur(d, 0.7))
    yy, xx = np.mgrid[0:H, 0:W]
    r = np.hypot((xx - (W - 1) / 2) / (W / 2), (yy - (H - 1) / 2) / (H / 2)) / math.sqrt(2)
    fade = np.clip((480 - yy) / 240, 0, 1)             # none in the lower quarter: the caption areas
    d = d * (1 - VIGNETTE * r ** 3 * fade)[..., None]
    rng = np.random.default_rng(seed)
    lum = d @ np.array([0.2126, 0.7152, 0.0722])
    amp = (GRAIN * (0.4 + 0.6 * (1 - np.clip(lum, 0, 1))))[..., None]
    d = d + amp * (rng.standard_normal((H, W, 1)) + rng.standard_normal((H, W, 3)) / 3)
    return (np.clip(d, 0, 1) * 255 + 0.5).astype(np.uint8)


def write_png(path, rgb):
    """8-bit RGB PNG, written directly so that nothing colour-manages the values again."""
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    raw = b"".join(b"\x00" + row.tobytes() for row in rgb)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", rgb.shape[1], rgb.shape[0], 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


# Exposure (stops, on scene-linear), then on display values: shoulder from KNEE reaching 1.0 a
# couple of stops above white, toe, unsharp mask (0.7 px), vignette, grain.
EV = float(os.environ.get("SCANNER_EV", -0.36))
# White balance, as gains on scene-linear red, green and blue: a touch cooler than neutral.
WB = (0.965, 1.0, 1.04)
KNEE, SHOULDER, TOE = 0.86, 0.22, 0.09
BLOOM_T, BLOOM, SHARP, VIGNETTE, GRAIN = 1.2, 0.18, 0.45, 0.05, 0.006
for _k in ("BLOOM", "SHARP", "VIGNETTE", "GRAIN", "TOE"):
    if os.environ.get("SCANNER_" + _k):
        globals()[_k] = float(os.environ["SCANNER_" + _k])
KEEP_EXR = os.environ.get("SCANNER_KEEP_EXR")           # directory to keep the float renders in, for tuning the tone
names = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
info = {}
for name in names or SCANNERS:
    build, cam_pos, look, lens, iso_px = SCANNERS[name]
    s = reset()
    iso, ch = build(s)
    if ENV == "suite":
        cam = studio(s, cam_pos, look, lens, iso, iso_px, through=name in THROUGH)
    else:
        cam = void(s, *VOID_CAMS[name], iso)
    out = os.path.join(os.environ.get("SCANNER_OUT", OUT), f"scanner_{name}.png")
    tmp = os.path.join(KEEP_EXR or tempfile.gettempdir(), f"scanner_{name}_{os.getpid()}.exr" if not KEEP_EXR else f"scanner_{name}.exr")
    s.render.filepath = tmp
    if not os.environ.get("SCANNER_NORENDER"):
        if not (KEEP_EXR and os.environ.get("SCANNER_REUSE") and os.path.isfile(tmp)):
            bpy.ops.render.render(write_still=True)
        img = bpy.data.images.load(tmp)
        if tuple(img.size) != (W, H):
            img.scale(W, H)
        a = np.empty(W * H * 4, dtype=np.float32)
        img.pixels.foreach_get(a)
        write_png(out, develop(a.reshape(H, W, 4)[::-1, :, :3].astype(np.float64), zlib.crc32(name.encode())))
        bpy.data.images.remove(img)
        if not KEEP_EXR:
            os.remove(tmp)

    def px(p):
        v = world_to_camera_view(s, cam, Vector(p))
        return [round(v.x, 4), round(1 - v.y, 4)]
    i = Vector(iso)
    # Scanner axes: X left-right, Y up (front-back of a lying patient), Z along the bore.
    info[name] = {"iso": px(i), "x": px(i + Vector((0.4, 0, 0))), "y": px(i + Vector((0, 0, 0.4))), "z": px(i + Vector((0, 0.4, 0))),
                  "coldhead": px(ch)}
    print("INFO", name, json.dumps(info[name]))
    # No seam of the floor may run through the two caption areas.
    for sx in SEAMS if ENV == "suite" else ():
        for n in range(400):
            y = YF + (YB - YF) * n / 399
            if y > cam.location.y + 0.3:
                u, v = px((sx, y, 0))
                if v * H < H + 4 and ((u * W > 486 and v * H > 522) or (-4 < u * W < 158 and v * H > 512)):
                    print("WARNING: floor seam in a caption area", name, sx)
                    break
    foot = [(round(u * W), round(v * H)) for u, v in map(px, FOOT)]
    if DRAFT or any(x > 494 and y > 530 for x, y in foot):
        print("FOOT" if DRAFT else "WARNING: table base in the caption area", name, foot)
