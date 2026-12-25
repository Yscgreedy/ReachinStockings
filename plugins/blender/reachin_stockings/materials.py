"""Material extension seam for Issue #66 (native Blender / Cycles shader nodes).

Issue #65 deliberately leaves materials, lights, skin shaders, and unrelated
objects untouched. Issue #66 will wire OpenPBR and Optics V1 node groups here.
"""

from __future__ import annotations

from typing import Any


def on_stocking_generated(
    _stocking_obj: Any,
    _material_data: dict[str, Any],
    _asset_info: dict[str, int],
) -> None:
    """No-op hook invoked after native stocking geometry is created or rebuilt."""
    return None
