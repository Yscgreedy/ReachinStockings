"""Independent exact-rational oracle for #190's explicit synthetic masks.

This executes the shared frozen expected values; it is not a Rust runtime,
a built-in mask implementation, a stitch chart or a renderer.
"""
import copy
from fractions import Fraction as F
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "validation/pattern-layer-v1/fixture.json"


def fixture():
    return json.loads(FIXTURE.read_text(), parse_float=F, parse_int=F)


def coord(transform, uv):
    """Independent inverse cardinal transform for this rational fixture."""
    x,y=(F(uv[i])-F(1,2)-transform["offset"][i] for i in range(2))
    angle=transform["rotation_deg"]%360
    # The fixture needs only cardinal transforms. Non-cardinal rotations
    # have a native Rust implementation but are not claimed here.
    if angle==90:
        x,y=y,-x
    elif angle==180:
        x,y=-x,-y
    elif angle==270:
        x,y=-y,x
    elif angle!=0:
        raise ValueError("non-cardinal rotation outside rational oracle")
    out=[x/transform["scale"][0],y/transform["scale"][1]]
    for i,mirror in enumerate((transform["mirror_u"],transform["mirror_v"])):
        out[i]=F(1,2)+(-out[i] if mirror else out[i])
        if transform["address"][i]=="repeat":
            out[i]%=1
        elif not 0<=out[i]<=1:
            return None
    return out


def oracle(document, case):
    layers=copy.deepcopy(document["layers"])
    variant=case["variant"]
    if variant=="empty":
        layers=[]
    elif variant=="off":
        for layer in layers:
            layer["enabled"]=False
    elif variant=="reorder":
        layers[0],layers[1]=layers[1],layers[0]
    elif variant=="pure_dye":
        layers[0]["dye"]={"color_linear_rgb":[F(1),F(0),F(0)],"weight":F(1)}
        layers[0]["craft_intensity"]=F(0)
    elif variant in ("replace","replace_mask_only"):
        layers[1]["overlap"]="replace_supported"
        if variant=="replace_mask_only":
            layers[1]["dye"]=None
            layers[1]["craft_intensity"]=F(0)
    elif variant!="base":
        raise ValueError("unknown fixture variant")
    supplied={}
    for entry in case["samples"]:
        if entry["id"] in supplied:
            raise ValueError("duplicate explicit input")
        supplied[entry["id"]]=entry
    result={"mask_coverage":F(0),"dye_coverage":F(0),"dye_premul_linear_rgb":[F(0)]*3,"craft_intent":[F(0)]*4}
    uv=case["design_uv"]; side=case["side"]
    for layer in layers:
        if not layer["enabled"] or not layer["mask_gain"] or layer["scope"] not in ("both",side):
            continue
        if layer["source"]=={"kind":"builtin","pattern":"none"}:
            continue
        region=layer["region"]
        if region["kind"]=="rect" and not all(a<=u<=b for a,u,b in zip(region["min"],uv,region["max"])):
            continue
        source_uv=coord(layer["transform"],uv)
        if source_uv is None:
            continue
        item=supplied.pop(layer["id"])
        if item["source_uv"]!=source_uv:
            raise ValueError("stale or wrong source coordinate")
        if not 0<=item["coverage"]<=1:
            raise ValueError("invalid explicit coverage")
        mask=item["coverage"]*layer["mask_gain"]
        if mask==0:
            continue
        replace=layer["overlap"]=="replace_supported"
        # Complement product, equivalent to source-over but independent
        # algebraic reference with exact fractions (no rounding).
        def merge(old,new):
            return new if replace else 1-(1-old)*(1-new)
        result["mask_coverage"]=merge(result["mask_coverage"],mask)
        if layer["dye"]:
            dye=layer["dye"]; alpha=mask*dye["weight"]
            if alpha:
                result["dye_coverage"]=merge(result["dye_coverage"],alpha)
                carry=0 if replace else 1-alpha
                result["dye_premul_linear_rgb"]=[old*carry+rgb*alpha for old,rgb in zip(result["dye_premul_linear_rgb"],dye["color_linear_rgb"])]
        support=mask*layer["craft_intensity"]
        if support:
            carry=0 if replace else 1-support
            craft=result["craft_intent"]
            # Independent per-mode requested support, no material mutations.
            k=("print","jacquard","plating","eyelet").index(layer["craft"])
            result["craft_intent"]=[old*carry+(support if i==k else 0) for i,old in enumerate(craft)]
    if supplied:
        raise ValueError("unexpected explicit input")
    return result


class PatternFixtureTests(unittest.TestCase):
    def test_all_ten_frozen_expected_values(self):
        data=fixture()
        self.assertEqual(data["schema"],"reachin.pattern-layer-fixture.v1")
        self.assertEqual(len(data["cases"]),10)
        for case in data["cases"]:
            with self.subTest(case=case["id"]):
                got=oracle(data["document"],case)
                self.assertEqual(got,case["expected"])
                self.assertLessEqual(sum(got["craft_intent"]),1)
                self.assertTrue(all(0<=c<=got["dye_coverage"]<=1 for c in got["dye_premul_linear_rgb"]))
                self.assertTrue(0<=got["mask_coverage"]<=1)

    def test_cardinal_inverse_mirror_address(self):
        transform={"offset":[F(0),F(0)],"scale":[F(1),F(1)],"rotation_deg":F(90),
                   "mirror_u":False,"mirror_v":False,"address":["outside_zero","outside_zero"]}
        self.assertEqual(coord(transform,[F(1),F(1,2)]),[F(1,2),F(0)])
        transform["mirror_v"]=True
        self.assertEqual(coord(transform,[F(1),F(1,2)]),[F(1,2),F(1)])
        transform["address"][1]="repeat"
        self.assertEqual(coord(transform,[F(1),F(1,2)]),[F(1,2),F(0)])
        transform.update(rotation_deg=0,mirror_v=False,offset=[F(1),F(0)])
        self.assertIsNone(coord(transform,[F(1,4),F(1,2)]))
        transform["address"][0]="repeat"
        self.assertEqual(coord(transform,[F(1,4),F(1,2)]),[F(1,4),F(1,2)])

    def test_changed_coordinate_or_duplicate_fails(self):
        data=fixture();case=copy.deepcopy(data["cases"][0])
        case["samples"][1]["source_uv"]=[F(3,4),F(3,4)]
        with self.assertRaisesRegex(ValueError,"wrong source coordinate"):
            oracle(data["document"],case)
        case=copy.deepcopy(data["cases"][0]);case["samples"].append(case["samples"][0])
        with self.assertRaisesRegex(ValueError,"duplicate explicit"):
            oracle(data["document"],case)

    def test_outside_or_disabled_request_noncontribution(self):
        data=fixture();case=copy.deepcopy(data["cases"][3])
        case["samples"].append({"id":"over","source_uv":[F(1,2),F(1,2)],"coverage":F(1)})
        with self.assertRaisesRegex(ValueError,"unexpected explicit"):
            oracle(data["document"],case)

    def test_dye_and_craft_zero_never_clear_underlying_support(self):
        data=fixture();by={c["id"]:c for c in data["cases"]}
        got=oracle(data["document"],by["replace-mask-alone"])
        under=oracle(data["document"],by["shared-right"])
        self.assertNotEqual(got["mask_coverage"],under["mask_coverage"])
        for field in ("dye_coverage","dye_premul_linear_rgb","craft_intent"):
            self.assertEqual(got[field],under[field])

    def test_reorder_changes_composite_but_not_mask_union(self):
        data=fixture();by={c["id"]:c for c in data["cases"]}
        a,b=(oracle(data["document"],by[name]) for name in ("overlap-left","order-reversed"))
        self.assertEqual(a["mask_coverage"],b["mask_coverage"])
        self.assertNotEqual(a["dye_premul_linear_rgb"],b["dye_premul_linear_rgb"])
        self.assertNotEqual(a["craft_intent"],b["craft_intent"])


if __name__=="__main__":
    unittest.main()
