"""Optional source-face diagnostics from validated v2 replay arrays only."""

import numpy as np


def face_response(camera, region, band, keep, face, relative, mu, optics, full, isolated):
    """Join the two optical states on registered rays before averaging within a face."""
    legacy, refreshed = optics["legacy"], optics["refreshed"]
    rays = keep[~(legacy[3][keep] | refreshed[3][keep])]
    result = dict(camera=camera, region=region, band=band, usable_pixels=len(keep),
                  fallback_excluded=len(keep) - len(rays), faces=[])
    if not len(rays):
        return dict(result, status="unobservable")
    ids, inverse, counts = np.unique(face[rays], return_inverse=True, return_counts=True)
    if ids.min() < 0 or ids.max() >= len(relative):
        raise ValueError("invalid source face")

    def means(values):
        values = np.asarray(values, dtype=np.float64)
        if not np.isfinite(values).all():
            raise ValueError("nonfinite paired observation")
        sums = np.zeros((len(ids), *values.shape[1:]))
        np.add.at(sums, inverse, values)
        return sums / counts.reshape((-1,) + (1,) * (values.ndim - 1))

    def responses(frames):
        first, second = frames
        return np.stack([means(frame["refreshed"][rays] - frame["legacy"][rays])
                         for frame in (first, second)], axis=1)

    angles = means(np.degrees(np.arccos(mu[rays])))
    coverage = means(np.column_stack([state[0][rays, 0] for state in (legacy, refreshed)]))
    prediction = means(refreshed[2][rays] - legacy[2][rays])
    alpha = responses(isolated)
    camera_rgb = responses(full)
    for i, source in enumerate(ids):
        result["faces"].append(dict(
            source_face=int(source), pixels=int(counts[i]), mean_view_deg=float(angles[i]),
            relative_metric=relative[source].tolist(), mean_coverage_r=coverage[i].tolist(),
            delta_first_hit=float(prediction[i]), delta_isolated_rgb=alpha[i].tolist(),
            delta_full_camera_rgb=camera_rgb[i].tolist(),
        ))
    return dict(result, status="observed")
