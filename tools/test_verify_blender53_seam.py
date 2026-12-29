"""Small synthetic receipt mutations. No host measurements are simulated."""
import unittest
from copy import deepcopy

from verify_blender53_seam import SOURCE, XS, anchors, parse, require_static_alpha

ATHLETIC = [1343, [740, 782, 784]]


def fixture(athletic):
    source = ATHLETIC if athletic else SOURCE
    chart = dict(piece_id="stocking", chart_id="raw-uv", region="calf",
                 mapping_version=1, side="left" if athletic else "right")
    lods = []
    for level in range(3):
        face, ids = source if level == 0 else [0, [0, 1, 2]]
        uv = [None] * (max(ids) + 1)
        xyz = [None] * len(uv)
        for j, i in enumerate(ids):
            uv[i] = [[.5, .25], [.4375, .375], [.5625, .375]][j]
            xyz[i] = [*uv[i], 0.]
        samples = []
        for x in XS:
            u, v = .5 + (56 - 2*x)/1024, .375 - 1/64
            a = dict(schema_version=1, chart=chart, rest_pattern=dict(id="phase-only", revision=1),
                     needle_count=128, course_count=128)
            for key, n in zip(("needle", "course"), (128*u, 128*v)):
                a[key] = dict(index=int(n), fraction=n-int(n))
            samples.append(dict(x=x, uv=[u, v], xyz=[u, v, 0.], address=dict(address=a, u_winding=0)))
        end = dict(output=[face, ids], positions=xyz, samples=samples)
        lods.append(dict(level=f"Lod{level}", uvs=uv, indices=[0]*(3*face)+ids,
                         endpoints=[end, deepcopy(end)]))
    return dict(source=source, lods=lods)


class SourceContract(unittest.TestCase):
    def test_roles(self):
        for athletic in (False, True):
            data = fixture(athletic)
            self.assertEqual(len(list(anchors(data, athletic, ATHLETIC if athletic else SOURCE))), 138)

    def test_static_alpha_recipe(self):
        # Rust omits the field when false; explicit false is also valid JSON.
        for raw in ('{"export":{}}', '{"export":{"optics_v1":false}}'):
            with self.subTest(raw=raw):
                require_static_alpha(parse(raw))

        for value in ('true', 'null', '0', '0.0', '"false"', '[]', '{}'):
            with self.subTest(optics_v1=value), self.assertRaisesRegex(ValueError, "static alpha required"):
                require_static_alpha(parse('{"export":{"optics_v1":' + value + '}}'))
        for raw in ('{"export":null}', '{"export":[]}', '{"export":0}', '{"export":"false"}'):
            with self.subTest(raw=raw), self.assertRaisesRegex(ValueError, "static alpha required"):
                require_static_alpha(parse(raw))
        with self.assertRaises(KeyError):
            require_static_alpha(parse('{}'))
        with self.assertRaisesRegex(ValueError, "duplicate JSON key"):
            parse('{"export":{"optics_v1":true,"optics_v1":false}}')

    def test_refusals(self):
        for reason, mutate in [
            ("ordered face", lambda l, e, s, a: l["indices"].reverse()),
            ("LOD roles", lambda l, e, s, a: l.update(level="Lod1")),
            ("pose topology", lambda l, e, s, a: e.update(output=[0, [2, 1, 0]])),
            ("retained corner drift", lambda l, e, s, a: l["uvs"][0].reverse()),
            ("anchor role", lambda l, e, s, a: a["chart"].update(side="right")),
            ("anchor role", lambda l, e, s, a: s["address"].update(u_winding=1)),
            ("chart identity", lambda l, e, s, a: a.update(course_count=64)),
            ("source drift", lambda l, e, s, a: a["needle"].update(index=42)),
            ("anchor detached", lambda l, e, s, a: s.update(xyz=[0., 0., 0.])),
            ("shorter", lambda l, e, s, a: e["samples"].pop()),
        ]:
            with self.subTest(reason=reason):
                data = fixture(True)
                lod = data["lods"][2]
                end = lod["endpoints"][1]
                sample = end["samples"][0]
                mutate(lod, end, sample, sample["address"]["address"])
                with self.assertRaisesRegex(ValueError, reason):
                    list(anchors(data, True, ATHLETIC))


if __name__ == "__main__":
    unittest.main()
