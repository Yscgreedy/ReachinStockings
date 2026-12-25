#include "reachin_ffi.h"

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

static_assert(sizeof(ReachinVertex) == 80, "ReachinVertex must be 80 bytes");
static_assert(sizeof(ReachinStockingOpticalExt) == 16, "OpticalExt must be 16 bytes");
static_assert(REACHIN_ABI_MAJOR == 1u, "Expected ABI major 1");

namespace {

uint32_t crc32_u32_le(const uint32_t* data, size_t count) {
    uint32_t crc = 0xFFFFFFFFu;
    const auto* bytes = reinterpret_cast<const uint8_t*>(data);
    size_t len = count * sizeof(uint32_t);
    for (size_t i = 0; i < len; ++i) {
        crc ^= bytes[i];
        for (int b = 0; b < 8; ++b) {
            uint32_t mask = -(crc & 1u);
            crc = (crc >> 1) ^ (0xEDB88320u & mask);
        }
    }
    return ~crc;
}

std::string hex_crc32(uint32_t crc) {
    std::ostringstream oss;
    oss << std::hex << std::setfill('0') << std::setw(8) << crc;
    return oss.str();
}

std::string read_file(const std::string& path) {
    std::ifstream ifs(path, std::ios::binary);
    if (!ifs) {
        throw std::runtime_error("failed to open file: " + path);
    }
    std::ostringstream oss;
    oss << ifs.rdbuf();
    return oss.str();
}

void require(bool cond, const std::string& msg) {
    if (!cond) {
        throw std::runtime_error("CHECK FAILED: " + msg);
    }
}

void require_close(double a, double b, double tol, const std::string& label) {
    if (!std::isfinite(a) || !std::isfinite(b) || std::fabs(a - b) > tol) {
        std::ostringstream oss;
        oss << label << ": got " << std::setprecision(10) << a << ", expected " << b
            << " (tol " << tol << ")";
        throw std::runtime_error("CHECK FAILED: " + oss.str());
    }
}

ReachinGenerateRequest make_bundled_req(const std::string& json) {
    ReachinGenerateRequest req{};
    req.abi_major = REACHIN_ABI_MAJOR;
    req.abi_minor = REACHIN_ABI_MINOR;
    req.struct_size = static_cast<uint32_t>(sizeof(ReachinGenerateRequest));
    req.body_kind = REACHIN_BODY_BUNDLED;
    req.recipe_json = reinterpret_cast<const uint8_t*>(json.data());
    req.recipe_json_len = json.size();
    return req;
}

struct CornerSpec {
    const char* region;
    const char* side;
    size_t corner;
};

constexpr CornerSpec kCorners[10] = {
    {"ankle", "negative_x", 2071},
    {"ankle", "positive_x", 6812},
    {"calf", "negative_x", 1660},
    {"calf", "positive_x", 6203},
    {"knee", "negative_x", 1335},
    {"knee", "positive_x", 5874},
    {"thigh", "negative_x", 424},
    {"thigh", "positive_x", 4967},
    {"welt", "negative_x", 180},
    {"welt", "positive_x", 4719},
};

void write_report(
    const std::string& out_path,
    const ReachinLodMeshView& lod0,
    const ReachinOpenPbrSurface& mat,
    const ReachinImageView& base_tex,
    const ReachinImageView& opt_tex,
    const std::string& crc_hex
) {
    std::ofstream out(out_path, std::ios::binary);
    if (!out) {
        throw std::runtime_error("failed to write report: " + out_path);
    }
    out << std::setprecision(9);
    out << "{\n";
    out << "  \"version\": 1,\n";
    out << "  \"fixture\": \"sheer_20d_black\",\n";
    out << "  \"mannequin\": \"cc0_female_standard\",\n";
    out << "  \"body_source\": \"builtin_cc0_female_lower\",\n";
    out << "  \"fit\": \"preview_shape\",\n";
    out << "  \"space\": \"RH_Y_UP_m\",\n";
    out << "  \"pose\": \"bind\",\n";
    out << "  \"lod\": 0,\n";
    out << "  \"resolution\": " << base_tex.width << ",\n";
    out << "  \"vertex_count\": " << lod0.vertex_count << ",\n";
    out << "  \"triangles\": " << lod0.triangle_count << ",\n";
    out << "  \"index_crc32\": \"" << crc_hex << "\",\n";
    out << "  \"piece_triangles\": [" << lod0.piece_triangles[0] << ", "
        << lod0.piece_triangles[1] << "],\n";
    out << "  \"material\": {\n";
    out << "    \"glb_coat\": " << mat.coat_weight << ",\n";
    out << "    \"glb_anisotropy\": " << mat.specular_roughness_anisotropy << ",\n";
    out << "    \"glb_sheen\": [" << mat.fuzz_color[0] << ", " << mat.fuzz_color[1]
        << ", " << mat.fuzz_color[2] << "],\n";
    out << "    \"specular_ior\": " << mat.specular_ior << ",\n";
    out << "    \"specular_roughness\": " << mat.specular_roughness << ",\n";
    out << "    \"denier\": " << mat.stocking_ext.denier << ",\n";
    out << "    \"stretch_power\": " << mat.stocking_ext.stretch_power << ",\n";
    out << "    \"fresnel_beta\": " << mat.stocking_ext.fresnel_beta << ",\n";
    out << "    \"absorption_k\": " << mat.stocking_ext.absorption_k << "\n";
    out << "  },\n";
    out << "  \"samples\": [\n";
    for (size_t i = 0; i < 10; ++i) {
        const auto& c = kCorners[i];
        const auto& v = lod0.vertices[lod0.indices[c.corner]];
        float u = v.uv[0];
        float v_gltf = 1.0f - v.uv[1];
        require(std::isfinite(u) && std::isfinite(v_gltf), "non-finite report UV");
        float u_frac = u - std::floor(u);
        uint32_t px = static_cast<uint32_t>(std::floor(u_frac * static_cast<float>(base_tex.width)));
        if (px >= base_tex.width) px = base_tex.width - 1;
        int py_raw = static_cast<int>(std::floor(v_gltf * static_cast<float>(base_tex.height)));
        uint32_t py = static_cast<uint32_t>(
            py_raw < 0 ? 0 : (py_raw >= static_cast<int>(base_tex.height) ? static_cast<int>(base_tex.height) - 1 : py_raw)
        );
        size_t idx = static_cast<size_t>(px) + static_cast<size_t>(py) * base_tex.width;
        out << "    {\n";
        out << "      \"region\": \"" << c.region << "\",\n";
        out << "      \"side\": \"" << c.side << "\",\n";
        out << "      \"corner\": " << c.corner << ",\n";
        out << "      \"position_m\": [" << v.position[0] << ", " << v.position[1] << ", "
            << v.position[2] << "],\n";
        out << "      \"normal\": [" << v.normal[0] << ", " << v.normal[1] << ", " << v.normal[2]
            << "],\n";
        out << "      \"tangent\": [" << v.tangent[0] << ", " << v.tangent[1] << ", "
            << v.tangent[2] << ", " << v.tangent[3] << "],\n";
        out << "      \"uv\": [" << u << ", " << v_gltf << "],\n";
        out << "      \"pixel\": [" << px << ", " << py << "],\n";
        out << "      \"optics_rgb8\": [" << static_cast<int>(opt_tex.data[3 * idx]) << ", "
            << static_cast<int>(opt_tex.data[3 * idx + 1]) << ", "
            << static_cast<int>(opt_tex.data[3 * idx + 2]) << "],\n";
        out << "      \"alpha8\": " << static_cast<int>(base_tex.data[4 * idx + 3]) << "\n";
        out << "    }" << (i + 1 < 10 ? "," : "") << "\n";
    }
    out << "  ]\n";
    out << "}\n";
}

void run_negative_and_lifecycle_tests(const std::string& recipe_json) {
    size_t baseline = reachin_live_handle_count();
    ReachinStaticAssets* out = nullptr;

    require(reachin_generate_static_assets(nullptr, &out) == REACHIN_STATUS_INVALID_ARGUMENT,
            "null request must fail");
    require(reachin_generate_static_assets(nullptr, nullptr) == REACHIN_STATUS_INVALID_ARGUMENT,
            "null out_assets must fail");

    auto bad_major = make_bundled_req(recipe_json);
    bad_major.abi_major = 2;
    require(reachin_generate_static_assets(&bad_major, &out) == REACHIN_STATUS_INCOMPATIBLE_VERSION,
            "incompatible major must fail");
    require(out == nullptr, "out must remain null on failure");

    auto bad_minor = make_bundled_req(recipe_json);
    bad_minor.abi_minor = 99;
    require(reachin_generate_static_assets(&bad_minor, &out) == REACHIN_STATUS_INCOMPATIBLE_VERSION,
            "incompatible minor must fail");

    auto bad_size = make_bundled_req(recipe_json);
    bad_size.struct_size -= 4;
    require(reachin_generate_static_assets(&bad_size, &out) == REACHIN_STATUS_INVALID_ARGUMENT,
            "wrong struct_size must fail");

    ReachinGenerateRequest empty_req{};
    empty_req.abi_major = REACHIN_ABI_MAJOR;
    empty_req.abi_minor = REACHIN_ABI_MINOR;
    empty_req.struct_size = static_cast<uint32_t>(sizeof(ReachinGenerateRequest));
    require(reachin_generate_static_assets(&empty_req, &out) == REACHIN_STATUS_INVALID_ARGUMENT,
            "empty recipe must fail");

    std::string bad_json = "{broken";
    auto bad_json_req = make_bundled_req(bad_json);
    require(reachin_generate_static_assets(&bad_json_req, &out) == REACHIN_STATUS_INVALID_RECIPE,
            "malformed json must fail");

    const float tri_pos[9] = {0.f, 0.f, 0.f, 1.f, 0.f, 0.f, 0.f, 1.f, 0.f};
    const uint32_t tri_idx[3] = {0, 1, 2};
    auto stray_req = make_bundled_req(recipe_json);
    stray_req.body_positions = tri_pos;
    stray_req.body_position_floats = 9;
    require(reachin_generate_static_assets(&stray_req, &out) == REACHIN_STATUS_INVALID_ARGUMENT,
            "bundled with stray buffer must fail");

    auto empty_mesh = make_bundled_req(recipe_json);
    empty_mesh.body_kind = REACHIN_BODY_MESH;
    require(reachin_generate_static_assets(&empty_mesh, &out) == REACHIN_STATUS_INVALID_BODY,
            "empty explicit mesh must fail");

    auto bad_len = make_bundled_req(recipe_json);
    bad_len.body_kind = REACHIN_BODY_MESH;
    bad_len.body_positions = tri_pos;
    bad_len.body_position_floats = 5;
    bad_len.body_indices = tri_idx;
    bad_len.body_index_count = 3;
    require(reachin_generate_static_assets(&bad_len, &out) == REACHIN_STATUS_INVALID_ARGUMENT,
            "non-multiple-of-3 floats must fail");

    auto bad_idx_len = make_bundled_req(recipe_json);
    bad_idx_len.body_kind = REACHIN_BODY_MESH;
    bad_idx_len.body_positions = tri_pos;
    bad_idx_len.body_position_floats = 9;
    bad_idx_len.body_indices = tri_idx;
    bad_idx_len.body_index_count = 2;
    require(reachin_generate_static_assets(&bad_idx_len, &out) == REACHIN_STATUS_INVALID_ARGUMENT,
            "non-multiple-of-3 indices must fail");

    const float nan_pos[9] = {0.f, 0.f, 0.f, 1.f, std::nanf(""), 0.f, 0.f, 1.f, 0.f};
    auto nan_req = make_bundled_req(recipe_json);
    nan_req.body_kind = REACHIN_BODY_MESH;
    nan_req.body_positions = nan_pos;
    nan_req.body_position_floats = 9;
    nan_req.body_indices = tri_idx;
    nan_req.body_index_count = 3;
    require(reachin_generate_static_assets(&nan_req, &out) == REACHIN_STATUS_INVALID_BODY,
            "NaN body vertex must fail");

    const uint32_t oob_idx[3] = {0, 1, 9};
    auto oob_req = make_bundled_req(recipe_json);
    oob_req.body_kind = REACHIN_BODY_MESH;
    oob_req.body_positions = tri_pos;
    oob_req.body_position_floats = 9;
    oob_req.body_indices = oob_idx;
    oob_req.body_index_count = 3;
    require(reachin_generate_static_assets(&oob_req, &out) == REACHIN_STATUS_INVALID_BODY,
            "out-of-bounds index must fail");

    require(reachin_last_error_len() > 0, "last error must be populated after failure");

    // Repeated generate/free + concurrent live handles + retry after failure
    auto ok_req = make_bundled_req(recipe_json);
    for (int i = 0; i < 3; ++i) {
        ReachinStaticAssets* h1 = nullptr;
        ReachinStaticAssets* h2 = nullptr;
        require(reachin_generate_static_assets(&ok_req, &h1) == REACHIN_STATUS_OK,
                std::string("retry generate h1 failed: ") + reachin_last_error_message());
        require(reachin_last_error_len() == 0, "last error must clear on success");
        require(reachin_generate_static_assets(&ok_req, &h2) == REACHIN_STATUS_OK,
                std::string("retry generate h2 failed: ") + reachin_last_error_message());
        require(reachin_live_handle_count() == baseline + 2, "expected 2 live handles");
        reachin_static_assets_free(h1);
        reachin_static_assets_free(h2);
        require(reachin_live_handle_count() == baseline, "expected 0 leaked handles");
    }
    reachin_static_assets_free(nullptr);
    require(reachin_live_handle_count() == baseline, "free(nullptr) must be safe");
}

}  // namespace

int main(int argc, char** argv) {
    try {
        std::string fixture_path = "validation/asset-v1/black.rsk.json";
        std::string report_path;

        for (int i = 1; i < argc; ++i) {
            std::string arg = argv[i];
            if (arg == "--fixture" && i + 1 < argc) {
                fixture_path = argv[++i];
            } else if (arg == "--write-report" && i + 1 < argc) {
                report_path = argv[++i];
            } else {
                throw std::runtime_error("unknown argument: " + arg);
            }
        }

        ReachinAbiVersion ver = reachin_abi_version();
        require(ver.abi_major == 1 && ver.abi_minor == 0, "ABI version mismatch");
        require(reachin_abi_is_compatible(1, 0), "1.0 should be compatible");
        require(!reachin_abi_is_compatible(2, 0), "2.0 should be incompatible");
        require((ver.capabilities & REACHIN_CAP_BUNDLED_BODY) != 0, "missing BUNDLED_BODY cap");
        require((ver.capabilities & REACHIN_CAP_EXPLICIT_BODY) != 0, "missing EXPLICIT_BODY cap");
        require((ver.capabilities & REACHIN_CAP_OPTICS_V1) != 0, "missing OPTICS_V1 cap");
        require((ver.capabilities & REACHIN_CAP_FILAMENT_PROBE) != 0, "missing FILAMENT_PROBE cap");

        std::string recipe_json = read_file(fixture_path);
        run_negative_and_lifecycle_tests(recipe_json);

        auto req = make_bundled_req(recipe_json);
        ReachinStaticAssets* handle = nullptr;
        int32_t rc = reachin_generate_static_assets(&req, &handle);
        require(rc == REACHIN_STATUS_OK, std::string("generate failed: ") + reachin_last_error_message());
        require(handle != nullptr, "handle must be non-null");

        ReachinAssetsInfo info{};
        require(reachin_assets_get_info(handle, &info) == REACHIN_STATUS_OK, "get_info failed");
        require(info.lod_count == 3, "expected 3 LODs");
        require(info.texture_resolution == 512, "expected 512 texture");
        require(info.optics_v1_width == 512 && info.optics_v1_height == 512, "expected 512 optics");
        require((info.result_flags & REACHIN_RESULT_HAS_OPTICS_V1) != 0, "missing HAS_OPTICS_V1");

        ReachinLodMeshView lod0{};
        require(reachin_assets_get_lod_mesh(handle, 0, &lod0) == REACHIN_STATUS_OK, "get_lod_mesh failed");
        require(lod0.vertex_count == 3164, "vertex_count mismatch");
        require(lod0.triangle_count == 5306, "triangle_count mismatch");
        require(lod0.piece_count == 2, "piece_count mismatch");
        require(lod0.piece_triangles[0] == 2652 && lod0.piece_triangles[1] == 2654,
                "piece_triangles mismatch");
        require((lod0.flags & REACHIN_LOD_HAS_TANGENTS) != 0, "missing tangents flag");
        require((lod0.flags & REACHIN_LOD_TOPOLOGY_MATCHES) != 0, "topology mismatch flag");

        std::string crc_hex = hex_crc32(crc32_u32_le(lod0.indices, lod0.index_count));
        require(crc_hex == "f95bcbac", "index_crc32 mismatch: " + crc_hex);

        ReachinOpenPbrSurface mat{};
        require(reachin_assets_get_material(handle, &mat) == REACHIN_STATUS_OK, "get_material failed");
        require_close(mat.specular_ior, 1.54, 1e-6, "specular_ior");
        require_close(mat.specular_roughness, 0.34494898, 1e-6, "specular_roughness");
        require_close(mat.stocking_ext.denier, 20.0, 1e-6, "denier");

        ReachinImageView base_tex{};
        ReachinImageView opt_tex{};
        require(reachin_assets_get_texture_u8(handle, REACHIN_TEXTURE_BASE_COLOR, &base_tex) ==
                    REACHIN_STATUS_OK,
                "get base_color failed");
        require(reachin_assets_get_texture_u8(handle, REACHIN_TEXTURE_OPTICS_V1, &opt_tex) ==
                    REACHIN_STATUS_OK,
                "get optics_v1 failed");

        // Verify calf pixel (223, 405) optics V1 + filament sampling
        size_t calf_px = 223u + 405u * 512u;
        const uint8_t calf_rgb8[3] = {
            opt_tex.data[3 * calf_px + 0],
            opt_tex.data[3 * calf_px + 1],
            opt_tex.data[3 * calf_px + 2],
        };
        const float calf_rgb_f[3] = {
            calf_rgb8[0] / 255.0f,
            calf_rgb8[1] / 255.0f,
            calf_rgb8[2] / 255.0f,
        };
        float alpha_f = base_tex.data[4 * calf_px + 3] / 255.0f;
        float opacity = 0.0f;
        require(reachin_eval_opacity_v1(calf_rgb_f, alpha_f, 1.0f, mat.stocking_ext.fresnel_beta,
                                        &opacity) == REACHIN_STATUS_OK,
                "eval_opacity_v1 failed");
        require_close(opacity, alpha_f, 1.0 / 255.0 + 1e-6, "calf normal opacity vs alpha");

        ReachinFilamentInput fil_in{};
        require(reachin_filament_from_v1_rgb8(calf_rgb8, mat.specular_ior, mat.specular_roughness,
                                              0.048f, 1, 0.0f, &fil_in) == REACHIN_STATUS_OK,
                "filament_from_v1_rgb8 failed");
        const float view_tbn[3] = {-0.5f, 0.0f, std::sqrt(0.75f)};
        const float light_tbn[3] = {0.5f, 0.0f, std::sqrt(0.75f)};
        ReachinFilamentResponse fil_resp{};
        require(reachin_sample_filament(&fil_in, view_tbn, light_tbn, &fil_resp) == REACHIN_STATUS_OK,
                "sample_filament failed");
        require(fil_resp.has_directional == 1, "expected directional response");
        require_close(fil_resp.hole + fil_resp.yarn + fil_resp.reflected + fil_resp.residual, 1.0,
                      1e-5, "energy budget sum");

        // Analytical reference point from docs/OPTICAL_REFERENCE.md
        ReachinFilamentInput ref_in{};
        ref_in.coverage = 0.6f;
        ref_in.beer_normal = std::exp(-0.45f);
        ref_in.ior = 1.53f;
        ref_in.roughness = 0.32f;
        ref_in.spread = 0.048f;
        ref_in.axis_rad = 0.0f;
        ref_in.has_axis = 1;
        ReachinFilamentResponse ref_resp{};
        require(reachin_sample_filament(&ref_in, view_tbn, light_tbn, &ref_resp) == REACHIN_STATUS_OK,
                "analytical sample_filament failed");
        require_close(ref_resp.directional, 0.08644887, 1e-6, "analytical directional response");

        // Static welt pixel (213, 193) cannot decompose into filament probe
        size_t welt_px = 213u + 193u * 512u;
        const uint8_t welt_rgb8[3] = {
            opt_tex.data[3 * welt_px + 0],
            opt_tex.data[3 * welt_px + 1],
            opt_tex.data[3 * welt_px + 2],
        };
        ReachinFilamentInput dummy{};
        require(reachin_filament_from_v1_rgb8(welt_rgb8, 1.54f, 0.34f, 0.048f, 1, 0.0f, &dummy) ==
                    REACHIN_STATUS_NOT_AVAILABLE,
                "static welt pixel must return NOT_AVAILABLE");

        // Isotropic fallback
        ref_in.has_axis = 0;
        ReachinFilamentResponse iso_resp{};
        require(reachin_sample_filament(&ref_in, view_tbn, light_tbn, &iso_resp) == REACHIN_STATUS_OK,
                "isotropic sample_filament failed");
        require(iso_resp.has_directional == 0, "expected no directional response when has_axis=0");

        if (!report_path.empty()) {
            write_report(report_path, lod0, mat, base_tex, opt_tex, crc_hex);
        }

        // Invalid accessor bounds
        ReachinLodMeshView bad_lod{};
        require(reachin_assets_get_lod_mesh(handle, 9, &bad_lod) == REACHIN_STATUS_OUT_OF_RANGE,
                "lod out of range must fail");
        ReachinImageView bad_tex{};
        require(reachin_assets_get_texture_u8(handle, 99, &bad_tex) == REACHIN_STATUS_OUT_OF_RANGE,
                "texture out of range must fail");

        reachin_static_assets_free(handle);
        require(reachin_live_handle_count() == 0, "live handle count must return to 0");

        std::cout << "C++ ABI client OK: abi=" << ver.abi_major << "." << ver.abi_minor << "."
                  << ver.abi_patch << " core=" << ver.core_version
                  << " schema=" << ver.recipe_schema_version
                  << " verts=" << lod0.vertex_count << " tris=" << lod0.triangle_count
                  << " crc32=" << crc_hex << " calf_rgb8=(" << int(calf_rgb8[0]) << ","
                  << int(calf_rgb8[1]) << "," << int(calf_rgb8[2]) << ")"
                  << " ref_dir=" << std::setprecision(8) << ref_resp.directional << "\n";
        return 0;
    } catch (const std::exception& e) {
        std::cerr << e.what() << "\n";
        return 1;
    }
}
