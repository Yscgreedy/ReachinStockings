"""Strict preflight and ephemeral vertex-ID transport for generated #217/#193 LOD0.

This is a bounded reader for the opt-in v1 selected-leg package, not a general
glTF reader, a second material importer, or an authentication/signature check.
It deliberately never interprets the nominal chart as the active render UV.
"""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
import json
import math
import os
from pathlib import Path
import re
import stat
import struct
import unicodedata

FILES = {
    "single_leg_manifest.json": 8 << 20,
    "wardrobe.json": 8 << 20,
    "leg_overrides.json": 8 << 20,
    "body_preview.obj": 32 << 20,
    "chart_map.json": 2 << 20,
    "chart_samples.json": 64 << 20,
    "stocking_lod0.glb": 128 << 20,
}
MAX_VERTICES = 250_000  # also < 2**24, exact SCALAR FLOAT IDs
MAX_TRIANGLES = 500_000
ID_ATTR = "_REACHIN_VERTEX_ID"
BONES = ("root", "pelvis", "thigh_l", "thigh_twist_01_l", "calf_l",
         "calf_twist_01_l", "foot_l", "ball_l", "thigh_r",
         "thigh_twist_01_r", "calf_r", "calf_twist_01_r", "foot_r", "ball_r")
PARENTS = (None, 0, 1, 2, 2, 4, 4, 6, 1, 8, 8, 10, 10, 12)
REGIONS = ("foot", "ankle", "calf", "knee", "shaft", "cuff")
BODY_IDS = {"cc0_female_standard": "builtin_cc0_female_lower",
            "cc0_female_athletic": "builtin_cc0_female_athletic_lower"}
EXTENSIONS = {"KHR_materials_sheen", "KHR_materials_clearcoat",
              "KHR_materials_anisotropy", "KHR_materials_specular"}
IDENTITY_FIELDS = ("piece_id", "product", "body_asset", "side")
SHA_RE = re.compile(r"[0-9a-f]{64}\Z")
SCHEMA = "reachin.blender.single_leg_handoff.v1"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def strict_json(raw):
    def object_pairs(pairs):
        result = {}
        for k, v in pairs:
            require(k not in result, f"duplicate JSON field: {k}")
            result[k] = v
        return result

    def reject_constant(constant):
        raise ValueError(f"non-finite JSON {constant}")

    value = json.loads(raw.decode("utf-8"), object_pairs_hook=object_pairs,
                       parse_constant=reject_constant)
    # json accepts e.g. 1e999 via floating parsing; reject it everywhere.
    def finite_tree(v):
        if type(v) is float:
            require(math.isfinite(v), "non-finite JSON number")
        elif type(v) is dict:
            for val in v.values():
                finite_tree(val)
        elif type(v) is list:
            for val in v:
                finite_tree(val)
    finite_tree(value)
    return value


def fields(v, required, optional=(), label="record"):
    require(type(v) is dict and set(required) <= v.keys()
            and v.keys() <= set(required) | set(optional), f"unknown/missing {label} fields")
    return v


def integer(v, lo=0, hi=2**32-1):
    require(type(v) is int and lo <= v <= hi, "invalid integer")
    return v


def finite(v):
    require(type(v) in (int, float), "expected number")
    try:
        x = float(v)
    except OverflowError as e:
        raise ValueError("unrepresentable number") from e
    require(math.isfinite(x), "non-finite number")
    return x


def unit(v):
    x=finite(v)
    require(0<=x<=1,"invalid standard material unit value")
    return x


def vector(v, n):
    require(type(v) is list and len(v) == n, f"expected vector {n}")
    return tuple(finite(x) for x in v)


def array(v, n=None):
    require(type(v) is list and (n is None or len(v) == n), "invalid array")
    return v


def identifier(v):
    require(type(v) is str and 0 < len(v.encode("utf-8")) <= 128
            and not any(c.isspace() or unicodedata.category(c)=="Cc" for c in v),
            "invalid ID")
    return v


def asset(v):
    fields(v, ("id", "revision"), label="asset reference")
    identifier(v["id"]); integer(v["revision"], 1)
    return v


def digest(v):
    require(type(v) is str and SHA_RE.fullmatch(v) is not None, "invalid SHA256")
    return v


def close(a, b, atol=1e-12, rtol=0.0):
    return math.isclose(finite(a), finite(b), abs_tol=atol, rel_tol=rtol)


def producer_decimal_agrees(authored, checked):
    """Only raw continuous authored f64 vs producer's checked f64.

    serde_json's default decimal parser may differ from Python by a last bit.
    Accept up to two *representable f64 values*, not a relative/absolute
    epsilon. Positive continuous mm can round to/from an integral-valued f64;
    zero identity stays exact. Never use for integer/schema/count/ID/winding
    or arbitrary receipt fields; fractional ranges are checked separately.
    """
    a,b=finite(authored),finite(checked)
    if a==b:
        return True
    if not (a>0 and b>0):
        return False
    bits=lambda x:struct.unpack("<Q",struct.pack("<d",x))[0]
    return abs(bits(a)-bits(b))<=2


def read_files(path):
    root = Path(path)
    require(root.is_dir() and not root.is_symlink(), "package must be a real existing directory")
    result = {}
    for name, cap in FILES.items():
        p = root / name
        require(not p.is_symlink() and stat.S_ISREG(p.lstat().st_mode), f"not a regular package file: {name}")
        with p.open("rb") as stream:
            require(stat.S_ISREG(os.fstat(stream.fileno()).st_mode), f"not a regular file: {name}")
            raw = stream.read(cap + 1)
        require(0 < len(raw) <= cap, f"invalid or oversized {name}")
        result[name] = raw
    return result


def package_hash(file_hashes):
    h = hashlib.sha256(b"reachin-single-leg-lod0-handoff-v1\0")
    for name in sorted(FILES):
        h.update(name.encode("ascii") + b"\0" + bytes.fromhex(digest(file_hashes[name])))
    return h.hexdigest()


def unpack_glb(raw):
    require(28 <= len(raw) <= FILES["stocking_lod0.glb"], "GLB size")
    magic, v, size, jl, jt = struct.unpack_from("<4sIII4s", raw)
    require((magic, v, size, jt) == (b"glTF", 2, len(raw), b"JSON"), "GLB header")
    end = 20 + jl
    require(jl % 4 == 0 and end + 8 <= len(raw), "GLB JSON bounds")
    bl, bt = struct.unpack_from("<I4s", raw, end)
    require(bt == b"BIN\0" and bl % 4 == 0 and end + 8 + bl == len(raw), "GLB BIN bounds")
    return strict_json(raw[20:end]), raw[end + 8:]


def pack_glb(doc, binary):
    data = json.dumps(doc, ensure_ascii=True, allow_nan=False, separators=(",", ":")).encode("utf-8")
    data += b" " * (-len(data) % 4)
    binary += b"\0" * (-len(binary) % 4)
    size = 12 + 8 + len(data) + 8 + len(binary)
    return (struct.pack("<4sII", b"glTF", 2, size)
            + struct.pack("<I4s", len(data), b"JSON") + data
            + struct.pack("<I4s", len(binary), b"BIN\0") + binary)


def oriented_key(ids):
    # Cyclic rotations preserve orientation. Reversal does not.
    t = tuple(ids)
    require(len(t) == 3 and len(set(t)) == 3, "collapsed triangle")
    return min(t, (t[1], t[2], t[0]), (t[2], t[0], t[1]))


def mesh_data(raw, identity):
    d, binary = unpack_glb(raw)
    fields(d, ("asset", "extensionsUsed", "scene", "scenes", "nodes", "skins",
               "meshes", "materials", "textures", "images", "bufferViews", "accessors", "buffers"),
           ("samplers",), "GLB")
    require(d["asset"] == {"version": "2.0", "generator": "ReachinStockings 0.1.0"},
            "not Reachin generated GLB")
    ext = array(d["extensionsUsed"])
    require(all(type(x) is str for x in ext) and len(ext) == len(set(ext))
            and EXTENSIONS - {"KHR_materials_specular"} <= set(ext) <= EXTENSIONS,
            "unsupported GLB extension")
    require(type(d["scene"]) is int and d["scene"] == 0
            and exact(d["scenes"], [{"name": "ReachinStockingsScene", "nodes": [0, 14]}]),
            "unsupported GLB scene")
    nodes = array(d["nodes"], 15)
    world=[]
    for i, name in enumerate(BONES):
        nd = fields(nodes[i], ("name", "translation"), ("children",), "joint")
        require(nd["name"] == name, "wrong generated joint name")
        local=vector(nd["translation"],3)
        world.append(local if PARENTS[i] is None else tuple(a+b for a,b in zip(local,world[PARENTS[i]])))
        children = [j for j, p in enumerate(PARENTS) if p == i]
        require((nd.get("children", []) == children)
                and exact(nd.get("children", []),children)
                and (bool(children) == ("children" in nd)), "wrong generated hierarchy")
    require(exact(nodes[14], {"name": "Stocking_LOD0", "mesh": 0, "skin": 0}),
            "noncanonical skinned mesh node")
    skin = fields(array(d["skins"], 1)[0], ("name", "inverseBindMatrices", "skeleton", "joints"), label="skin")
    require(skin["name"] == "UE5_MetaHuman_LowerBody" and skin["skeleton"] == 0
            and type(skin["skeleton"]) is int and exact(skin["joints"], list(range(14))), "wrong generated skin")
    logical = integer(fields(array(d["buffers"], 1)[0], ("byteLength",), label="buffer")["byteLength"], 1, len(binary))
    require(len(binary)-logical <= 3 and not any(binary[logical:]), "noncanonical GLB BIN padding")
    views = array(d["bufferViews"])
    accessors = array(d["accessors"])
    require(0 < len(views) <= 32 and 0 < len(accessors) <= 16, "unsupported GLB view/accessor count")
    for bv in views:
        fields(bv, ("buffer", "byteOffset", "byteLength"), ("target",), "buffer view")
        require(type(bv["buffer"]) is int and bv["buffer"] == 0, "external GLB buffer")
        off = integer(bv["byteOffset"], 0, logical)
        n = integer(bv["byteLength"], 1, logical)
        require(off % 4 == 0 and off+n <= logical, "GLB view bounds")
        if "target" in bv:
            require(type(bv["target"]) is int and bv["target"] in (34962, 34963), "invalid generated view target")
    for a in accessors:
        fields(a, ("bufferView", "componentType", "type", "count"), ("min", "max"), "accessor")
        integer(a["bufferView"], 0, len(views)-1)
        integer(a["count"], 1, MAX_TRIANGLES*3)
        component=integer(a["componentType"])
        require(component in (5123,5125,5126),"unsupported generated component type")
        widths={"SCALAR":1,"VEC2":2,"VEC3":3,"VEC4":4,"MAT4":16}
        require(type(a["type"]) is str and a["type"] in widths,"unsupported generated accessor type")
        for key in ("min","max"):
            if key in a:
                vals=array(a[key],widths[a["type"]])
                if component==5126:
                    vector(vals,widths[a["type"]])
                else:
                    for v in vals:
                        integer(v,0,65535 if component==5123 else 2**32-1)
        if "min" in a and "max" in a:
            require(all(lo<=hi for lo,hi in zip(a["min"],a["max"])),"invalid accessor bounds")

    def stream(index, typ, comp, fmt, count=None):
        a = accessors[integer(index, 0, len(accessors)-1)]
        require(a["type"]==typ and integer(a["componentType"])==comp,"GLB accessor format")
        n = integer(a["count"], 1, MAX_TRIANGLES*3)
        require(count is None or n == count, "GLB accessor count")
        bv=views[a["bufferView"]]
        target=None if typ=="MAT4" else (34963 if typ=="SCALAR" and comp==5125 else 34962)
        require(bv.get("target")==target and ("target" in bv)==(target is not None),"GLB accessor/view target mismatch")
        width = struct.calcsize("<"+fmt)
        require(bv["byteLength"] == n*width, "GLB non-exact accessor view")
        data = memoryview(binary)[bv["byteOffset"]:bv["byteOffset"]+bv["byteLength"]]
        rows = tuple(struct.iter_unpack("<"+fmt, data))
        if comp == 5126:
            require(all(math.isfinite(v) for row in rows for v in row), "non-finite GLB stream")
        return rows

    mesh = fields(array(d["meshes"], 1)[0], ("name", "primitives", "extras"), label="mesh")
    require(mesh["name"] == "Stocking_LOD0" and exact(mesh["extras"], {"reachin_single_leg_v1": identity}),
            "LOD0 GLB identity mismatch")
    p = fields(array(mesh["primitives"], 1)[0], ("attributes", "indices", "material"), label="primitive")
    require(type(p["material"]) is int and p["material"] == 0, "primitive material")
    attrs = fields(p["attributes"], ("POSITION", "NORMAL", "TEXCOORD_0", "JOINTS_0", "WEIGHTS_0"),
                   ("TANGENT",), "primitive attributes")
    pos_count = integer(accessors[integer(attrs["POSITION"], 0, len(accessors)-1)]["count"], 1, MAX_VERTICES)
    positions = stream(attrs["POSITION"], "VEC3", 5126, "3f", pos_count)
    stream(attrs["NORMAL"], "VEC3", 5126, "3f", pos_count)
    if "TANGENT" in attrs:
        stream(attrs["TANGENT"], "VEC4", 5126, "4f", pos_count)
    uv = stream(attrs["TEXCOORD_0"], "VEC2", 5126, "2f", pos_count)
    joints = stream(attrs["JOINTS_0"], "VEC4", 5123, "4H", pos_count)
    weights = stream(attrs["WEIGHTS_0"], "VEC4", 5126, "4f", pos_count)
    ibms=stream(skin["inverseBindMatrices"], "MAT4", 5126, "16f", 14)
    for position,ibm in zip(world,ibms):
        expected=(1,0,0,0,0,1,0,0,0,0,1,0,*(-v for v in position),1)
        require(all(abs(a-b)<=2e-6 for a,b in zip(ibm,expected)),"inconsistent supplied neutral inverse bind")
    owns = set(range(2,8) if identity["side"] == "left" else range(8,14))
    skin_weights = []
    for js, ws in zip(joints, weights):
        require(all(0 <= j < 14 and 0 <= w <= 1 for j,w in zip(js,ws)), "invalid skin stream")
        active = [(j,w) for j,w in zip(js,ws) if w > 0]
        require(len({j for j,_ in active}) == len(active)
                and any(j in owns for j,_ in active)
                and all(j in owns or j < 2 for j,_ in active)
                and abs(sum(w for _,w in active)-1) < 1e-4, "foreign or invalid active-side weights")
        skin_weights.append({BONES[j]:w for j,w in active})
    indices = tuple(row[0] for row in stream(p["indices"], "SCALAR", 5125, "I"))
    require(len(indices) % 3 == 0 and len(indices)//3 <= MAX_TRIANGLES
            and all(i < pos_count for i in indices), "invalid index stream")
    triangles = list(zip(indices[::3],indices[1::3],indices[2::3]))
    oriented = {}
    unordered = set()
    for i,t in enumerate(triangles):
        key = oriented_key(t)
        ukey = tuple(sorted(t))
        require(ukey not in unordered, "ambiguous duplicate or reversed source triangle")
        unordered.add(ukey); oriented[key] = i

    # Only embedded image data; no uri, external mesh, alternate scene or extension.
    images = array(d["images"])
    textures = array(d["textures"])
    samplers = array(d.get("samplers", []))
    require(3 <= len(images) <= 5 and len(textures) == len(images) and len(samplers) <= 2,
            "unsupported image inventory")
    names = []
    png_hashes = []
    for img in images:
        fields(img, ("bufferView", "mimeType", "name"), label="embedded image")
        require(img["mimeType"] == "image/png" and type(img["name"]) is str, "external/non-PNG image")
        names.append(img["name"])
        bv = views[integer(img["bufferView"],0,len(views)-1)]
        require("target" not in bv,"image view has geometry target")
        data = binary[bv["byteOffset"]:bv["byteOffset"]+bv["byteLength"]]
        require(len(data) >= 33 and data[:8] == b"\x89PNG\r\n\x1a\n"
                and data[12:16] == b"IHDR", "invalid embedded PNG header")
        w,h = struct.unpack_from(">II",data,16)
        require(0 < w <= 4096 and 0 < h <= 4096, "oversized embedded PNG")
        png_hashes.append(sha(data))
    require(names in (["BaseColor","Normal","ORM","MicroDetail_Normal"],
                     ["BaseColor","Normal","ORM","MicroDetail_Normal","OpticsV1"]),
            "unexpected standard/private image names")
    require(len(samplers)==len(images)-3,"unexpected generated sampler inventory")
    for i,tex in enumerate(textures):
        expected={"source":i} if i<3 else {"source":i,"sampler":i-3}
        require(exact(tex,expected),"unsupported image mapping or sampler index")
    for i,sampler in enumerate(samplers):
        require(exact(sampler,{"magFilter":9729,"minFilter":9729,"wrapS":10497,
                              "wrapT":10497 if i==0 else 33071}),"unsupported generated sampler enum")
    material=fields(array(d["materials"],1)[0],
        ("name","alphaMode","doubleSided","pbrMetallicRoughness","normalTexture",
         "occlusionTexture","extensions","extras"),label="material")
    require(material["name"]=="MI_Stocking_Procedural" and material["alphaMode"]=="BLEND"
            and material["doubleSided"] is True, "unsupported standard material")
    pbr=fields(material["pbrMetallicRoughness"],("baseColorTexture","metallicRoughnessTexture",
        "metallicFactor","roughnessFactor"),label="standard PBR")
    normal=fields(material["normalTexture"],("index","scale"),label="standard normal binding")
    occlusion=fields(material["occlusionTexture"],("index","strength"),label="standard occlusion binding")
    require(exact(pbr["baseColorTexture"],{"index":0}) and exact(pbr["metallicRoughnessTexture"],{"index":2})
            and integer(normal["index"],1,1)==1 and finite(normal["scale"])==1
            and integer(occlusion["index"],2,2)==2 and unit(occlusion["strength"])==1
            and 0<=unit(pbr["metallicFactor"])<=1 and unit(pbr["roughnessFactor"])==1,
            "standard texture bindings changed")
    require(type(material["extensions"]) is dict and set(material["extensions"])==set(ext),
            "unexpected material extension")
    require(type(material["extras"]) is dict
            and material["extras"].get("reachin_stockings",{}).get("role")=="stocking"
            and type(material["extras"]["reachin_stockings"].get("schema_version")) is int
            and material["extras"]["reachin_stockings"].get("schema_version")==1,
            "missing Reachin material delivery role")
    # No extension may supply graph/resource URIs; the standard known
    # extensions have exact scalar/vector fields.
    e=material["extensions"]
    fields(e["KHR_materials_sheen"], ("sheenColorFactor","sheenRoughnessFactor"),label="sheen")
    for value in array(e["KHR_materials_sheen"]["sheenColorFactor"],3): unit(value)
    unit(e["KHR_materials_sheen"]["sheenRoughnessFactor"])
    fields(e["KHR_materials_clearcoat"],("clearcoatFactor","clearcoatRoughnessFactor"),label="coat")
    for val in e["KHR_materials_clearcoat"].values(): unit(val)
    fields(e["KHR_materials_anisotropy"],("anisotropyStrength","anisotropyRotation"),label="anisotropy")
    unit(e["KHR_materials_anisotropy"]["anisotropyStrength"])
    require(abs(finite(e["KHR_materials_anisotropy"]["anisotropyRotation"])-math.pi/2)<=2e-6,
            "unsupported generated anisotropy angle")
    if "KHR_materials_specular" in e:
        fields(e["KHR_materials_specular"],("specularFactor",),label="specular")
        unit(e["KHR_materials_specular"]["specularFactor"])
    return d,binary,positions,uv,skin_weights,triangles,oriented,tuple(png_hashes[:3])


def exact(a,b):
    if type(a) is not type(b):
        return False
    if type(a) is dict:
        return a.keys()==b.keys() and all(exact(a[k],b[k]) for k in a)
    if type(a) is list:
        return len(a)==len(b) and all(exact(x,y) for x,y in zip(a,b))
    return a==b


def identity(v):
    piece=identifier(v["piece_id"])
    side=v["side"]
    require(type(side) is str and side in ("left","right"), "unknown anatomical side")
    return {"piece_id":piece,"product":asset(v["product"]),
            "body_asset":asset(v["body_asset"]),"side":side}


def check_binding(v, expected, rest):
    require(exact(identity(v),expected) and exact(asset(v["rest_pattern"]),rest),
            "piece/product/body/rest/side mismatch")


def check_wardrobe(doc, overrides, ident, rest, bundled):
    fields(doc,("wardrobe_version","context_product","products","pieces","inner_to_outer"),label="wardrobe")
    require(integer(doc["wardrobe_version"],1,1)==1 and exact(asset(doc["context_product"]),ident["product"]),
            "wrong wardrobe context")
    products=array(doc["products"])
    require(len(products)==1, "bounded one-product handoff only")
    product=products[0]
    require(integer(product["version"],1,1)==1 and exact(asset(product["product"]["key"]),ident["product"])
            and exact(asset(product["body"]["key"]),ident["body_asset"])
            and exact(asset(product["rest_pattern"]["key"]),rest), "wrong wardrobe product/body/rest")
    pd=product["product"]["data"]
    inst=product["instance"]["data"]
    require(pd["garment_class"]=="stocking" and exact(asset(pd["rest_pattern"]),rest)
            and exact(asset(inst["product"]),ident["product"])
            and exact(asset(inst["body"]),ident["body_asset"]),"wrong product document cross-reference")
    require(product["export"]["fit_basis"]=="target_neutral","unsupported source fit basis")
    pose=product["pose"]["data"]
    require(pose["preset"]=="relaxed" and all(finite(pose[k])==0 for k in ("knee_bend","hip_shift","heel_arch"))
            and pose["animate_walk"] is False,"unsupported non-neutral source pose")
    body=product["body"]["data"]
    require(body["mannequin"] in BODY_IDS and BODY_IDS[body["mannequin"]]==bundled
            and body["mesh_path"] is None and body["mesh_required"] is False and body["input"] is None,
            "unsupported non-bundled source body")
    pieces=array(doc["pieces"],1)
    p=fields(pieces[0],("id","product","scope","visible"),label="piece")
    require(identifier(p["id"])==ident["piece_id"] and p["visible"] is True
            and exact(asset(p["product"]),ident["product"])
            and p["scope"] in ("both",ident["side"])
            and exact(doc["inner_to_outer"],[ident["piece_id"]]), "wrong active wardrobe piece")
    fields(overrides,("version","piece_id","product","scope","sides"),label="leg overrides")
    require(integer(overrides["version"],1,1)==1 and overrides["piece_id"]==ident["piece_id"]
            and exact(asset(overrides["product"]),ident["product"]) and overrides["scope"]==p["scope"],
            "stale override identity")
    sides=array(overrides["sides"],2)
    require([s["side"] for s in sides]==["left","right"],"noncanonical override sides")
    active=[]
    for s in sides:
        fields(s,("side","state","length","material","knit","toe","pattern"),label="side edit")
        require(s["state"] in ("enabled","disabled"),"unknown side state")
        for f in ("length","material","knit","toe","pattern"):
            item=s[f]
            fields(item,("mode",),("value",),label="side field")
            require(item["mode"] in ("inherit","override","disabled")
                    and ("value" in item)==(item["mode"]=="override"),"unsupported side field mode")
        if s["state"]=="enabled" and (p["scope"]=="both" or p["scope"]==s["side"]):
            active.append(s["side"])
            require(all(s[k]["mode"]!="disabled" for k in ("length","material","knit","toe")),
                    "missing required active leg field")
            for name in ("material","knit"):
                if s[name]["mode"]=="override":
                    donor=fields(s[name]["value"],("product",),label="active donor")
                    require(exact(asset(donor["product"]),ident["product"]),"cross-product active donor")
            if s["length"]["mode"]=="override":
                length=fields(s["length"]["value"],("cut","s_start","s_end","rest_length_mm"),label="active length")
                require(length["cut"] in ("ankle","knee_high","over_knee","thigh_high")
                        and 0<=finite(length["s_start"])<=0.9 and finite(length["s_start"])<finite(length["s_end"])<=1
                        and finite(length["rest_length_mm"])>0,"unsupported active authored coverage")
            if s["toe"]["mode"]=="override":
                toe=fields(s["toe"]["value"],("open","reinforced"),label="active toe")
                require(toe["open"] is True and type(toe["reinforced"]) is bool,"unsupported active toe")
            if s["pattern"]["mode"]=="override":
                pattern=fields(s["pattern"]["value"],("motif","scale","opacity","color","u"),label="active pattern")
                require(pattern["u"]=="native" and finite(pattern["scale"])>0 and 0<=unit(pattern["opacity"])<=1
                        and pattern["motif"] in ("none","top_stripes","polka_dot","argyle","heart_motif",
                                                  "diamond_jacquard","eyelet_lace"),"unsupported active pattern")
                if pattern["color"] is not None:
                    for value in array(pattern["color"],3): unit(value)
    require(active==[ident["side"]],"wrong active selected leg")


def body_topology(raw):
    vertices=0
    faces=[]
    for line in raw.decode("utf-8").splitlines():
        a=line.split()
        if not a:
            continue
        if a[0]=="v":
            require(len(a)==4 and all(math.isfinite(float(x)) for x in a[1:]),"invalid preview vertex")
            vertices+=1
        elif a[0]=="f":
            require(len(a)==4,"preview is not an ordered triangle list")
            t=tuple(int(x.split("/")[0])-1 for x in a[1:])
            require(all(0<=i<vertices for i in t),"preview index bounds")
            faces.append(t)
    require(0<vertices<=MAX_VERTICES and 0<len(faces)<=MAX_TRIANGLES,"preview bounds")
    h=hashlib.sha256(b"reachin-body-topology-v1\0")
    h.update(struct.pack("<QQ",vertices,len(faces)))
    for t in faces: h.update(struct.pack("<III",*t))
    return vertices,faces,h.hexdigest()


def ids(v,limit):
    a=array(v)
    require(len(a)<=limit,"source ID count")
    vals=[integer(x,0,limit-1) for x in a]
    require(len(set(vals))==len(vals),"duplicate source IDs")
    return set(vals)


def coordinate(value, count, terminal=False, authored=False):
    v=fields(value,("index","fraction"),label="stitch coordinate")
    i=integer(v["index"],0,count if terminal else count-1)
    f=finite(v["fraction"])
    require(0<=f<1 and (authored or math.copysign(1.0,f)>0) and (i<count or f==0),"noncanonical stitch coordinate")
    return i,0.0 if f==0 else f


def lifted(needle, course, winding, n,c,end, authored=False):
    i,f=coordinate(needle,n,authored=authored)
    j,g=coordinate(course,c,end=="closed",authored=authored)
    w=integer(winding,-1_000_000,1_000_000)
    return (w*n+i,f,j,g)


def projected(v,n,c,start,length,circ,end):
    whole,f,j,g=v
    w,i=divmod(whole,n)
    u=(i+f)/n; t=(j+g)/c
    terminal=j==c
    hoop=circ*u; axial=start+length*t
    upper=start+length
    require(0<=u<1 and 0<=t<=1 and (u==0)==(i==0 and f==0)
            and (t==0)==(j==0 and g==0) and (t==1)==terminal
            and (not terminal or end=="closed") and 0<=hoop<circ and start<=axial<=upper
            and (hoop>0)==(u>0) and (axial>start)==(t>0) and (axial==upper)==terminal,
            "unrepresentable chart projection")
    return (u,t),(hoop,axial)


def check_chart(mapdoc, receipt, ident, rest, topology, body_faces, selected_faces, selected_vertices):
    fields(mapdoc,("version","piece_id","product","body_asset","rest_pattern","side",
                    "body_topology_sha256","chart","faces"),label="chart map")
    require(integer(mapdoc["version"],1,1)==1,"unsupported chart map version")
    check_binding(mapdoc,ident,rest)
    require(digest(mapdoc["body_topology_sha256"])==topology,"wrong map topology")
    ch=fields(mapdoc["chart"],("chart_id","mapping_version","region","course_end","start_mm",
                "length_mm","circumference_mm","needle_count","course_count"),label="chart definition")
    chart_identity={"piece_id":ident["piece_id"],"side":ident["side"],"chart_id":identifier(ch["chart_id"]),
                    "region":ch["region"],"mapping_version":integer(ch["mapping_version"],1)}
    require(ch["region"] in REGIONS and ch["course_end"] in ("half_open","closed"),"unsupported chart region/end")
    n=integer(ch["needle_count"],1,1_000_000); c=integer(ch["course_count"],1,1_000_000)
    end=ch["course_end"]
    require(finite(ch["start_mm"])>=0 and finite(ch["length_mm"])>0
            and finite(ch["circumference_mm"])>0,"invalid authored chart dimensions")
    # Exact structural copy and identity of the generated checked header.
    # Raw authored decimal bytes are archived unchanged; only continuous
    # f64 number agreement can differ by the producer's decimal parsing.
    checked=fields(receipt["chart"],("identity","rest_pattern","rest","course_end"),label="checked chart")
    require(exact(checked["identity"],chart_identity) and exact(asset(checked["rest_pattern"]),rest)
            and checked["course_end"]==end,"checked chart identity mismatch")
    checked_rest=fields(checked["rest"],("dimensions","needles","courses"),label="checked rest")
    dim=fields(checked_rest["dimensions"],("region","start_mm","length_mm","circumference_mm"),label="dimensions")
    require(dim["region"]==ch["region"] and integer(checked_rest["needles"],1)==n
            and integer(checked_rest["courses"],1)==c
            and all(producer_decimal_agrees(ch[k],dim[k]) for k in ("start_mm","length_mm","circumference_mm")),
            "checked chart dimensions/count mismatch")
    # Do all projection/readback checks with the actual producer-checked
    # declared dimensions, not a second parse of the archived input decimals.
    start=finite(dim["start_mm"]); length=finite(dim["length_mm"]); circ=finite(dim["circumference_mm"])
    require(start>=0 and length>0 and circ>0 and math.isfinite(start+length)
            and start+length>start and circ/n>0 and length/c>0
            and start+length/c>start and start+length-length/c<start+length,"invalid checked chart dimensions")
    faces=array(mapdoc["faces"])
    require(0<len(faces)<=8192,"sparse authored face list bounds")
    authored={}
    canonical_by_vertex={}
    edge_refs={}
    for face in faces:
        fields(face,("source_triangle","source_vertices","corners"),label="authored face")
        si=integer(face["source_triangle"],0,len(body_faces)-1)
        src=tuple(integer(i) for i in array(face["source_vertices"],3))
        require(si not in authored and si in selected_faces and tuple(body_faces[si])==src
                and all(i in selected_vertices for i in src) and len(set(src))==3,"authored ordered source face mismatch")
        corners=[]
        for v in array(face["corners"],3):
            fields(v,("needle","course","u_winding"),label="authored corner")
            a=lifted(v["needle"],v["course"],v["u_winding"],n,c,end,authored=True)
            projected(a,n,c,start,length,circ,end)
            corners.append(a)
        for vi,a in zip(src,corners):
            can=(a[0]%n,a[1],a[2],a[3])
            require(vi not in canonical_by_vertex or canonical_by_vertex[vi]==can,"conflicting authored canonical source corner")
            canonical_by_vertex[vi]=can
        du=[(a[0]-corners[0][0])+(a[1]-corners[0][1]) for a in corners]
        dv=[(a[2]-corners[0][2])+(a[3]-corners[0][3]) for a in corners]
        require(max(du)-min(du)<=n,"multi-turn authored face")
        p1=(du[1]/n,dv[1]/c); p2=(du[2]/n,dv[2]/c)
        area=p1[0]*p2[1]-p1[1]*p2[0]
        edge2=max(sum(x*x for x in p1),sum(x*x for x in p2),sum((a-b)**2 for a,b in zip(p1,p2)))
        require(edge2>0 and abs(area)>1e-12*edge2,"degenerate authored face")
        orientation=1 if area>0 else -1
        for i,j in ((0,1),(1,2),(2,0)):
            aa,bb=src[i],src[j]
            delta=corners[j][0]//n-corners[i][0]//n
            key=(min(aa,bb),max(aa,bb))
            pair=(delta,orientation) if aa<bb else (-delta,-orientation)
            if key in edge_refs:
                old=edge_refs[key]
                require(len(old)==1 and old[0][0]==pair[0] and old[0][1]==-pair[1],
                        "conflicting/folded shared authored edge")
                old.append(pair)
            else:
                edge_refs[key]=[pair]
        authored[si]=(src,corners)
    return chart_identity,n,c,start,length,circ,end,authored


def validate_samples(receipt, info, ident, rest, triangles, manifest):
    chart_id,n,c,start,length,circ,end,authored=info
    lods=array(receipt["lods"],3)
    mlods=array(manifest["lods"],3)
    for i,(a,b) in enumerate(zip(lods,mlods)):
        require(integer(a["lod"],i,i)==i and integer(b["lod"],i,i)==i
                and a["file"]==b["file"]==f"stocking_lod{i}.glb"
                and b["side"]==ident["side"]
                and integer(a["total_triangles"],1,MAX_TRIANGLES)
                    ==integer(b["export_triangles"],1,MAX_TRIANGLES),"inconsistent LOD inventory")
        if i:
            fields(a,("lod","file","status","reason","total_triangles","mapped_triangles"),label="unmapped LOD")
            require(a["status"]=="unavailable_lod" and a["reason"]=="lod_collapse_reference_not_implemented"
                    and integer(a["mapped_triangles"],0,0)==0,"unsupported higher-LOD chart contract")
    lod=fields(lods[0],("lod","file","glb_sha256","status","total_triangles","mapped_triangles",
                        "unprovided_triangles","triangles"),label="LOD0 chart receipt")
    entries=array(lod["triangles"])
    require(lod["status"]=="sparse_mapped" and integer(lod["total_triangles"])==len(triangles)
            and integer(lod["mapped_triangles"],1,len(triangles))==len(entries)
            and integer(lod["unprovided_triangles"])==len(triangles)-len(entries),
            "wrong sparse coverage/count")
    mapped={}
    seen=set()
    previous=-1
    for t in entries:
        fields(t,("output_triangle","source_triangle","source_vertices","corners"),label="mapped output face")
        oi=integer(t["output_triangle"],0,len(triangles)-1)
        si=integer(t["source_triangle"])
        src=tuple(integer(x) for x in array(t["source_vertices"],3))
        require(oi>previous and si in authored and src==authored[si][0],"duplicate/unordered output or foreign source face")
        previous=oi; seen.add(si)
        corners=array(t["corners"],3)
        for k,corner in enumerate(corners):
            fields(corner,("output_vertex","barycentric","sample"),label="mapped output corner")
            require(integer(corner["output_vertex"])==triangles[oi][k],"prepared GLB corner order mismatch")
            b=vector(corner["barycentric"],3)
            require(all(0<=w<=1 for w in b) and abs(math.fsum(b)-1)<=1e-12,"invalid source corner barycentrics")
            sample=fields(corner["sample"],("reference","canonical_uv","declared_rest_mm"),label="mapped sample")
            ref=fields(sample["reference"],("address","u_winding"),label="mapped reference")
            ad=fields(ref["address"],("schema_version","chart","rest_pattern","needle_count","course_count","needle","course"),label="stitch address")
            require(integer(ad["schema_version"],1,1)==1 and exact(ad["chart"],chart_id)
                    and exact(asset(ad["rest_pattern"]),rest)
                    and integer(ad["needle_count"],1)==n and integer(ad["course_count"],1)==c,
                    "foreign stitch address header")
            got=lifted(ad["needle"],ad["course"],ref["u_winding"],n,c,end)
            source=authored[si][1]
            # Independent relative-to-observed lift reference, not a canonical
            # UV average. Exact unit-corner integer lifts/indices and the
            # zero/nonzero fractional boundary are invariant; only positive
            # continuous raw-vs-checked fraction decoding can differ by ≤2 ULP.
            # Nonunit interpolation uses the existing 1e-6 stitch-unit gate.
            if b.count(1.0)==1 and b.count(0.0)==2:
                want=source[b.index(1.0)]
                require(got[0]==want[0] and got[2]==want[2]
                        and producer_decimal_agrees(want[1],got[1])
                        and producer_decimal_agrees(want[3],got[3]),"exact source vertex address mismatch")
            else:
                eu=math.fsum(w*((a[0]-got[0])+(a[1]-got[1])) for w,a in zip(b,source))
                ev=math.fsum(w*((a[2]-got[2])+(a[3]-got[3])) for w,a in zip(b,source))
                require(abs(eu)<=1e-6 and abs(ev)<=1e-6,"source material phase mismatch")
            uv,mm=projected(got,n,c,start,length,circ,end)
            actual_uv=vector(sample["canonical_uv"],2)
            actual_mm=vector(sample["declared_rest_mm"],2)
            require(all(close(a,z) for a,z in zip(actual_uv,uv))
                    and all(close(a,z,1e-10,1e-12) for a,z in zip(actual_mm,mm))
                    and 0<=actual_uv[0]<1 and 0<=actual_uv[1]<=1
                    and (actual_uv[0]==0)==(uv[0]==0)
                    and (actual_uv[1]==0)==(uv[1]==0) and (actual_uv[1]==1)==(uv[1]==1)
                    and 0<=actual_mm[0]<circ and start<=actual_mm[1]<=start+length
                    and (actual_mm[0]==0)==(mm[0]==0)
                    and (actual_mm[1]==start)==(mm[1]==start)
                    and (actual_mm[1]==start+length)==(mm[1]==start+length),
                    "inconsistent mapped canonical UV or declared mm")
        mapped[oi]=t
    require(seen==set(authored),"missing authored source face in output")
    return mapped


@dataclass
class Package:
    raw: dict
    file_hashes: dict
    package_sha256: str
    identity: dict
    doc: dict
    binary: bytes
    positions: tuple
    uv: tuple
    skin_weights: list
    triangles: list
    oriented: dict
    png_hashes: tuple
    mapped: dict


def inspect_package(path, expected_sha256=None):
    raw=read_files(path)
    hashes={k:sha(v) for k,v in raw.items()}
    ph=package_hash(hashes)
    if expected_sha256 is not None:
        require(digest(expected_sha256)==ph,"caller-pinned package hash mismatch")
    m=strict_json(raw["single_leg_manifest.json"])
    r=strict_json(raw["chart_samples.json"])
    cm=strict_json(raw["chart_map.json"])
    fields(m,("version","piece_id","product","body_asset","side","bundled_body","coverage","closed_toe",
              "effective_fields","source_domain","body_preview","lods","contact_envelope","replay",
              "unsupported","chart_reference"),("chart_retained_lods",),label="single-leg manifest")
    if "chart_retained_lods" in m:
        # Optional exact #283 link is an additive inventory, not authority for
        # this LOD0-only reader. Never open, trust, or import the extra file.
        require(exact(m["chart_retained_lods"],{"file":"chart_retained_lods.json",
                      "version":1,"v1_lod0_reference":"chart_samples.json"}),
                "unsupported retained-LOD manifest link")
    fields(r,("version","piece_id","product","body_asset","rest_pattern","side","body_topology_sha256",
              "chart","wardrobe_sha256","leg_overrides_sha256","chart_map_sha256","lods"),label="chart receipt")
    ident=identity(m)
    rest=asset(r["rest_pattern"])
    check_binding(r,ident,rest)
    require(integer(m["version"],1,1)==integer(r["version"],1,1)==1
            and m["closed_toe"] is False and m["bundled_body"] in BODY_IDS.values()
            and exact(m["chart_reference"],{"input":"chart_map.json","samples":"chart_samples.json","lod0_only":True})
            and exact(m["replay"],{"wardrobe":"wardrobe.json","leg_overrides":"leg_overrides.json"}),
            "unsupported generated selected-leg contract")
    lo,hi=vector(m["coverage"],2)
    require(0<=lo<hi<=1,"invalid coverage")
    for key,name in (("wardrobe_sha256","wardrobe.json"),("leg_overrides_sha256","leg_overrides.json"),
                     ("chart_map_sha256","chart_map.json")):
        require(digest(r[key])==hashes[name],f"stale package hash: {name}")
    require(digest(array(r["lods"],3)[0]["glb_sha256"])==hashes["stocking_lod0.glb"],"stale LOD0 GLB hash")
    check_wardrobe(strict_json(raw["wardrobe.json"]),strict_json(raw["leg_overrides.json"]),
                   ident,rest,m["bundled_body"])
    count,body_faces,topology=body_topology(raw["body_preview.obj"])
    bp=fields(m["body_preview"],("file","vertices","triangles","full_reference"),label="body preview")
    require(bp["file"]=="body_preview.obj" and bp["full_reference"] is True
            and integer(bp["vertices"])==count and integer(bp["triangles"])==len(body_faces)
            and digest(r["body_topology_sha256"])==topology,"stale body preview topology")
    domain=fields(m["source_domain"],("meaning","side","body_vertex_ids","body_triangle_ids","toe_ridge_vertices","toe_cap_vertices"),label="source domain")
    require(domain["side"]==ident["side"]
            and integer(domain["toe_ridge_vertices"],0,0)==integer(domain["toe_cap_vertices"],0,0)==0,
            "unsupported source domain")
    selected_faces=ids(domain["body_triangle_ids"],len(body_faces))
    selected_vertices=ids(domain["body_vertex_ids"],count)
    require(selected_faces and selected_vertices and all(all(v in selected_vertices for v in body_faces[i]) for i in selected_faces),
            "inconsistent selected source domain")
    info=check_chart(cm,r,ident,rest,topology,body_faces,selected_faces,selected_vertices)
    mid=dict(ident,bundled_body=m["bundled_body"],lod=0,source_domain="exclusive_bundled_neutral_bind_leg")
    data=mesh_data(raw["stocking_lod0.glb"],mid)
    d,binary,pos,uv,weights,tris,oriented,png=data
    require(integer(m["lods"][0]["export_vertices"],1,MAX_VERTICES)==len(pos)
            and integer(m["lods"][0]["export_triangles"],1,MAX_TRIANGLES)==len(tris),
            "LOD0 manifest geometry count mismatch")
    mapped=validate_samples(r,info,ident,rest,tris,m)
    return Package(raw,hashes,ph,mid,d,binary,pos,uv,weights,tris,oriented,png,mapped)


def verified_clone(package):
    # Never change a byte in source. Clone only the already-validated in-memory
    # JSON and binary prefix, add one exact u32-as-f32 point ID accessor.
    doc=strict_json(json.dumps(package.doc,allow_nan=False).encode("utf-8"))
    logical=doc["buffers"][0]["byteLength"]
    binary=package.binary[:logical]
    binary+=b"\0"*(-len(binary)%4)
    off=len(binary)
    n=len(package.positions)
    require(0<n<=MAX_VERTICES and n<2**24,"vertex ID float precision bound")
    binary+=b"".join(struct.pack("<f",i) for i in range(n))
    view=len(doc["bufferViews"])
    doc["bufferViews"].append({"buffer":0,"byteOffset":off,"byteLength":4*n,"target":34962})
    a=len(doc["accessors"])
    doc["accessors"].append({"bufferView":view,"componentType":5126,"count":n,
                            "type":"SCALAR","min":[0],"max":[n-1]})
    attrs=doc["meshes"][0]["primitives"][0]["attributes"]
    require(ID_ATTR not in attrs,"reserved vertex ID already present")
    attrs[ID_ATTR]=a
    doc["buffers"][0]["byteLength"]=len(binary)
    return pack_glb(doc,binary)
