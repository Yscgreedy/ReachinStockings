"""Classify unit emitting-backing camera response; these are Cycles ray classes, not BSDF lobes."""
import numpy as np

from strain_gradient_metrics import independent_seeds, roi_masks

SCHEMA = "reachin-backing-paths.v1"
CLASSES = ("camera", "diffuse", "glossy", "other")
CODES = dict(zip(CLASSES, (1 / 16, 1 / 4, 5 / 8, 7 / 8), strict=True))
ROLES = ("black", "unit", *CLASSES, "coded", "restored")
SEEDS = (251021, 251022)
STATES = ("legacy", "refreshed")
VIEWS = {"whole_leg": ("thigh", "knee", "calf", "ankle"), "instep": ("instep",)}
# Rounding envelope for linear sums of the same float32 camera samples, not a material metric.
SUM_ATOL = 1e-5


def require(passed, label):
    if not passed:
        raise ValueError(label)


def frame_key(source, view, seed, state, role):
    require(isinstance(source, str) and len(source) == 64 and all(c in "0123456789abcdef" for c in source)
            and view in VIEWS and type(seed) is int and seed in SEEDS and state in STATES and role in ROLES,
            "invalid backing path frame identity")
    return "|".join(map(str, (SCHEMA, source, view, seed, state, role)))


def verified_partition(frames, native_gain):
    """Check black, A/B/A, actual v2 gain, total conservation and a second coded witness per pixel."""
    require(set(frames) == set(ROLES), "incomplete path frame roles")
    vals = [np.asarray(frames[r]) for r in ROLES] + [np.asarray(native_gain)]
    shape = vals[0].shape
    require(len(shape) == 2 and shape[1] == 3 and shape[0] >= 18 and all(
        a.shape == shape and np.issubdtype(a.dtype, np.floating) and np.isfinite(a).all() for a in vals),
        "malformed backing RGB lanes")
    require(np.max(abs(frames["black"])) <= 1e-6, "black backing leaked")
    require(np.array_equal(frames["unit"], frames["restored"]), "unit backing A/B/A changed")
    require(np.array_equal(frames["unit"] - frames["black"], native_gain), "pinned v2 baseline changed")
    components = np.stack([frames[k].astype(np.float64) - frames["black"] for k in CLASSES])
    require(components.min() >= -SUM_ATOL, "negative path component")
    sum_error = np.abs(components.sum(axis=0) - native_gain)
    coded_error = np.abs(np.einsum("i,ijk->jk", list(CODES.values()), components)
                         - (frames["coded"].astype(np.float64) - frames["black"]))
    require(float(sum_error.max()) <= SUM_ATOL, "path partition fails unit reconstruction")
    require(float(coded_error.max()) <= SUM_ATOL, "path semantic weights fail coded reconstruction")
    return components, [float(e.max()) for e in (sum_error, coded_error)]


def cohort_rows(view, regions, mu, valid, captures):
    """Keep unresolved/other components. No tolerance assumes complete material equals Alpha."""
    require(set(captures) == set(SEEDS), "missing seed lane")
    require(np.shape(valid) == np.shape(mu) == np.shape(regions) and valid.dtype == np.bool_,
            "incorrect ROI dimensions")
    totals, pores, parts, errors = [], [], [], []
    for s in SEEDS:
        frames, unit, isolated = captures[s]
        require(np.shape(unit) == np.shape(isolated) == (len(regions), 3)
                and np.isfinite(isolated).all(), "bad source Alpha readback")
        comp, err = verified_partition(frames, unit)
        totals.append(unit.astype(np.float64))
        pores.append(isolated.astype(np.float64))
        parts.append(comp)
        errors.append(err)
    # A truly absent arrival class may be zero in both seeds. Prove seed independence
    # on the paired stochastic controls, not by requiring every class to be nonzero.
    for lane in (totals, pores):
        independent_seeds(*(x[valid] for x in lane))
    rows = {}
    for region, band, mask in roi_masks(regions, valid, mu, required_regions=VIEWS[view]):
        result = []
        for unit, pore, p in zip(totals, pores, parts, strict=True):
            result.append(dict(unit_rgb=unit[mask].mean(axis=0).tolist(),
                               isolated_alpha_rgb=pore[mask].mean(axis=0).tolist(),
                               full_minus_isolated_rgb=(unit[mask] - pore[mask]).mean(axis=0).tolist(),
                               camera_minus_isolated_rgb=(p[0, mask] - pore[mask]).mean(axis=0).tolist(),
                               path_rgb={k: v[mask].mean(axis=0).tolist() for k, v in zip(CLASSES, p, strict=True)}))
        rows[f"{region}/{band}"] = {"pixels": int(mask.sum()), "seeds": result}
    return {"max_unit_and_coded_pixel_error_by_seed": errors, "cohorts": rows}
