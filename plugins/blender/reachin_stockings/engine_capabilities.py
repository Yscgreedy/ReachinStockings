"""Read back authored graph inputs separately from engine support in Blender 5.3.

The engine assessment is based on the exact upstream 5.3.0 build, not a claim
that a mapped socket has been independently rendered or physically calibrated.
"""
from __future__ import annotations

from typing import Any

__all__ = [
    "CYCLES",
    "EEVEE",
    "PRINCIPLED_INPUTS",
    "engine_capability_receipt",
    "require_principled_contract",
]

SOURCE_COMMIT = "02f0899d78e374b63e7181d9061e1f7ab03419cc"
SOURCE_BUILD = SOURCE_COMMIT[:12]
CYCLES = "CYCLES"
EEVEE = "BLENDER_EEVEE"

# Required even when an engine ignores an input: that is an engine limitation,
# distinct from a broken host graph. Missing sockets fail staged construction.
PRINCIPLED_INPUTS = (
    "Base Color", "Roughness", "Metallic", "IOR", "Specular IOR Level", "Specular Tint",
    "Diffuse Roughness", "Anisotropic", "Anisotropic Rotation", "Tangent", "Alpha", "Normal",
    "Coat Weight", "Coat Roughness", "Coat IOR", "Coat Tint", "Sheen Weight", "Sheen Roughness",
    "Sheen Tint", "Thin Wall", "Transmission Weight", "Subsurface Weight",
)

_REQUEST_FIELDS = {
    "Base Color": "base_color", "Roughness": "specular_roughness", "Metallic": "base_metalness",
    "IOR": "specular_ior", "Specular IOR Level": "specular_weight", "Specular Tint": "specular_color",
    "Diffuse Roughness": "base_diffuse_roughness", "Anisotropic": "specular_roughness_anisotropy",
    "Alpha": "geometry_opacity", "Coat Weight": "coat_weight", "Coat Roughness": "coat_roughness",
    "Coat IOR": "coat_ior", "Coat Tint": "coat_color", "Sheen Weight": "fuzz_weight",
    "Sheen Roughness": "fuzz_roughness", "Sheen Tint": "fuzz_color", "Thin Wall": "geometry_thin_walled",
}
_EEVEE_IGNORED = {"Diffuse Roughness", "Anisotropic", "Anisotropic Rotation", "Tangent"}
_ANISOTROPIC_INPUTS = {"Anisotropic", "Anisotropic Rotation", "Tangent"}
_COAT_INPUTS = {"Coat Roughness", "Coat IOR", "Coat Tint"}
_SHEEN_INPUTS = {"Sheen Roughness", "Sheen Tint"}


def require_principled_contract(bsdf: Any) -> None:
    missing = [name for name in PRINCIPLED_INPUTS if name not in bsdf.inputs]
    if missing:
        raise RuntimeError("Blender 5.3 Principled socket contract missing: " + ", ".join(missing))


def _read_socket(socket: Any) -> dict[str, Any]:
    value = socket.default_value
    if not isinstance(value, (bool, int, float, str)):
        value = [float(component) for component in value]
    links = [{"node_type": link.from_node.bl_idname, "node_label": link.from_node.label,
              "socket": link.from_socket.name} for link in socket.links]
    return {"mode": "linked" if socket.is_linked else "constant",
            "stored_default": value, "upstream": links}


def _zero(readback: dict[str, Any]) -> bool:
    return readback["mode"] == "constant" and readback["stored_default"] == 0.0


def _status(state: str, reason: str) -> dict[str, str]:
    return {"state": state, "reason": reason}


def _effect(socket: str, engine: str, mapped: dict[str, Any], distribution: str,
            exact_build: bool) -> dict[str, str]:
    if not exact_build:
        return _status("unverified_host_build", "Engine source assessment is pinned to the official Blender 5.3.0 build")
    if engine == EEVEE and socket in _EEVEE_IGNORED:
        return _status("ignored_by_engine", "The Blender 5.3 EEVEE Principled shader ignores this socket")
    if socket in _ANISOTROPIC_INPUTS:
        if _zero(mapped["Anisotropic"]):
            return _status("inactive_zero_anisotropy", "The graph has constant zero anisotropy")
        return _status("source_consumed_conditionally", "Cycles uses nonzero anisotropy with a valid tangent; linked textures are not numerically evaluated here")
    if socket == "Thin Wall":
        zero_lobes = _zero(mapped["Transmission Weight"]) and _zero(mapped["Subsurface Weight"])
        if zero_lobes and (engine == CYCLES or distribution == "MULTI_GGX"):
            reason = "Transmission and subsurface are constant zero; Alpha visibility is used instead of native transmission"
            if engine == EEVEE:
                reason += "; multiscatter is already enabled by the MULTI_GGX distribution"
            return _status("inactive_for_current_graph", reason)
        if engine == EEVEE:
            return _status("source_consumed_conditionally", "Thin Wall can affect transmission/subsurface and forces multiscatter in EEVEE")
        return _status("source_consumed_conditionally", "Thin Wall selects transmission/subsurface branches in Cycles")
    if socket in ("Transmission Weight", "Subsurface Weight") and _zero(mapped[socket]):
        return _status("inactive_zero_weight", "The graph has constant zero lobe weight")
    if socket in _COAT_INPUTS and _zero(mapped["Coat Weight"]):
        return _status("inactive_zero_coat_weight", "The graph has constant zero coat weight")
    if socket in _SHEEN_INPUTS and _zero(mapped["Sheen Weight"]):
        return _status("inactive_zero_sheen_weight", "The graph has constant zero sheen weight")
    if socket == "Diffuse Roughness":
        return _status("source_consumed_conditionally", "Cycles selects the diffuse model when its lobe is active")
    return _status("source_consumed_conditionally", "Engine source reads this graph input; active lobes and actual linked values determine the response")


def engine_capability_receipt(mat: Any, bsdf: Any, output: Any, material_data: dict[str, Any],
                              *, has_tangents: bool, tangent_mode: str, normal_mode: str,
                              optics_mode: str, host_version: tuple[int, ...], build_hash: str,
                              active_engine: str) -> dict[str, Any]:
    """Snapshot the actual completed graph and source-conditional support, without editing it."""
    require_principled_contract(bsdf)
    mapped = {name: _read_socket(bsdf.inputs[name]) for name in PRINCIPLED_INPUTS}
    exact_build = tuple(host_version) == (5, 3, 0) and build_hash == SOURCE_BUILD
    entries = {}
    for name in PRINCIPLED_INPUTS:
        if name in _REQUEST_FIELDS:
            field = _REQUEST_FIELDS[name]
            request = {"source": "abi_field" if field in material_data else "adapter_default",
                       "field": field, "value": material_data.get(field)}
        elif name == "Anisotropic Rotation":
            request = {"source": "derived_knit_axis" if tangent_mode == "micro_knit_axis" else "shader_default", "value": None}
        elif name == "Tangent":
            request = {"source": "asset_tangent_availability", "value": has_tangents, "mode": tangent_mode}
        elif name == "Normal":
            request = {"source": "asset_normal_path", "value": normal_mode}
        elif name == "Transmission Weight":
            request = {"source": "native_optics_alpha_policy", "value": 0.0}
        else:
            request = {"source": "unconfigured_host_default", "value": None}
        entries[name] = {"requested": request, "mapped": mapped[name],
                         "effective": {engine: _effect(name, engine, mapped, bsdf.distribution, exact_build)
                                       for engine in (CYCLES, EEVEE)}}
    thickness = (_read_socket(output.inputs["Thickness"]) if "Thickness" in output.inputs
                 else {"mode": "unavailable"})
    material_options = {name: getattr(mat, name, None) for name in
                        ("surface_render_method", "thickness_mode", "use_thickness_from_shadow", "use_raytrace_refraction")}
    return {"schema": 1, "host_version": list(host_version), "build_hash": build_hash,
            "active_engine_at_build": active_engine, "assessment": "source_conditioned_not_render_measurement" if exact_build else "unverified_host_build",
            "snapshot_scope": "generated_graph_at_build_not_live_after_user_edits",
            "source_commit": SOURCE_COMMIT, "optics_mode": optics_mode,
            "distribution": bsdf.distribution, "inputs": entries,
            "material_options_readback": material_options, "output_thickness_readback": thickness,
            "unmapped_controls": {"dispersion": "not_mapped_by_adapter", "thin_film": "not_mapped_by_adapter"}}
