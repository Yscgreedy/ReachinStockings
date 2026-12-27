/* Standalone C11 verification client for additive Multi-Item Contract v1 ABI (#221). */

#include "reachin_ffi.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct MultiItemDispatch {
    uint32_t (*capabilities_v1)(void);
    int32_t (*generate_v1)(
        const uint8_t*, size_t, uint32_t, const float*, size_t, const uint32_t*, size_t,
        ReachinMultiItemBundle**);
    void (*free_v1)(ReachinMultiItemBundle*);
    int32_t (*get_manifest_v1)(const ReachinMultiItemBundle*, const char**, size_t*);
} MultiItemDispatch;

static int preflight_multi_item(const MultiItemDispatch* d, int* scene_mutated) {
    if (!d || !d->capabilities_v1 || !d->generate_v1 || !d->free_v1 || !d->get_manifest_v1) {
        return 0;
    }
    uint32_t required = REACHIN_MULTI_ITEM_CAP_BUNDLED | REACHIN_MULTI_ITEM_CAP_SINGLE_LEG |
                        REACHIN_MULTI_ITEM_CAP_MANIFEST_V1 |
                        REACHIN_MULTI_ITEM_CAP_TRANSACTIONAL_EDIT;
    if ((d->capabilities_v1() & required) != required) {
        return 0;
    }
    *scene_mutated = 0;
    return 1;
}

static char* read_file_all(const char* path, size_t* out_len) {
    FILE* f = fopen(path, "rb");
    if (!f) {
        return NULL;
    }
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    if (n <= 0) {
        fclose(f);
        return NULL;
    }
    char* buf = (char*)malloc((size_t)n + 1);
    if (!buf) {
        fclose(f);
        return NULL;
    }
    size_t got = fread(buf, 1, (size_t)n, f);
    fclose(f);
    if (got != (size_t)n) {
        free(buf);
        return NULL;
    }
    buf[n] = '\0';
    *out_len = (size_t)n;
    return buf;
}

static char* wrap_single_item_request(const char* recipe_json, size_t recipe_len, const char* id,
                                      const char* side, const char* req_tex_json, size_t* out_len) {
    const char* p1 =
        "{\"contract_version\":1,\"space_transform\":{"
        "\"source_units\":\"m\",\"source_up\":\"y_up\",\"source_handedness\":\"right_handed\","
        "\"canonical_from_source\":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1],"
        "\"host_units\":\"m\",\"host_up\":\"y_up\",\"host_handedness\":\"right_handed\","
        "\"host_from_canonical\":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]},"
        "\"items\":[{\"item_id\":\"";
    const char* p2 = "\",\"design_id\":\"sheer_20d_black\",\"side\":\"";
    const char* p3 = "\",\"visible\":true,\"required_textures\":";
    const char* p4 = ",\"recipe\":";
    const char* p5 = "}],\"inner_to_outer\":[\"";
    const char* p6 = "\"]}";
    size_t total = strlen(p1) + strlen(id) + strlen(p2) + strlen(side) + strlen(p3) +
                   strlen(req_tex_json) + strlen(p4) + recipe_len + strlen(p5) + strlen(id) +
                   strlen(p6);
    char* out = (char*)malloc(total + 1);
    if (!out) {
        return NULL;
    }
    char* cur = out;
#define APPEND_STR(s)                \
    do {                             \
        size_t l = strlen(s);        \
        memcpy(cur, (s), l);         \
        cur += l;                    \
    } while (0)
    APPEND_STR(p1);
    APPEND_STR(id);
    APPEND_STR(p2);
    APPEND_STR(side);
    APPEND_STR(p3);
    APPEND_STR(req_tex_json);
    APPEND_STR(p4);
    memcpy(cur, recipe_json, recipe_len);
    cur += recipe_len;
    APPEND_STR(p5);
    APPEND_STR(id);
    APPEND_STR(p6);
    *cur = '\0';
#undef APPEND_STR
    *out_len = total;
    return out;
}

static char* make_lr_request(const char* r_left, size_t l_len, const char* r_right, size_t r_len,
                             size_t* out_len) {
    const char* p1 =
        "{\"contract_version\":1,\"space_transform\":{"
        "\"source_units\":\"m\",\"source_up\":\"y_up\",\"source_handedness\":\"right_handed\","
        "\"canonical_from_source\":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1],"
        "\"host_units\":\"m\",\"host_up\":\"y_up\",\"host_handedness\":\"right_handed\","
        "\"host_from_canonical\":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]},"
        "\"items\":[{\"item_id\":\"left_black\",\"design_id\":\"shared\",\"side\":\"left\","
        "\"visible\":true,\"recipe\":";
    const char* p2 =
        "},{\"item_id\":\"right_white\",\"design_id\":\"shared\",\"side\":\"right\","
        "\"visible\":true,\"recipe\":";
    const char* p3 = "}],\"inner_to_outer\":[\"left_black\",\"right_white\"]}";
    size_t total = strlen(p1) + l_len + strlen(p2) + r_len + strlen(p3);
    char* out = (char*)malloc(total + 1);
    if (!out) {
        return NULL;
    }
    char* cur = out;
    memcpy(cur, p1, strlen(p1)); cur += strlen(p1);
    memcpy(cur, r_left, l_len); cur += l_len;
    memcpy(cur, p2, strlen(p2)); cur += strlen(p2);
    memcpy(cur, r_right, r_len); cur += r_len;
    memcpy(cur, p3, strlen(p3)); cur += strlen(p3);
    *cur = '\0';
    *out_len = total;
    return out;
}

static char* replace_once(const char* src, const char* needle, const char* repl) {
    const char* pos = strstr(src, needle);
    if (!pos) {
        return NULL;
    }
    size_t pre = (size_t)(pos - src);
    size_t nl = strlen(needle);
    size_t rl = strlen(repl);
    size_t sl = strlen(src);
    char* out = (char*)malloc(sl - nl + rl + 1);
    if (!out) {
        return NULL;
    }
    memcpy(out, src, pre);
    memcpy(out + pre, repl, rl);
    memcpy(out + pre + rl, pos + nl, sl - pre - nl + 1);
    return out;
}

static int expect_gen_fail(const char* json, const char* label) {
    ReachinMultiItemBundle* bad = NULL;
    int32_t st = reachin_generate_multi_item_v1(
        (const uint8_t*)json, strlen(json), REACHIN_BODY_BUNDLED, NULL, 0, NULL, 0, &bad);
    if (st == REACHIN_STATUS_OK || bad != NULL) {
        fprintf(stderr, "FAIL: negative control '%s' must fail closed\n", label);
        reachin_multi_item_bundle_free(bad);
        return 0;
    }
    return 1;
}

int main(void) {
    int scene_mutated = 42;
    MultiItemDispatch old_dll = {NULL, NULL, NULL, NULL};
    if (preflight_multi_item(&old_dll, &scene_mutated) != 0 || scene_mutated != 42) {
        fprintf(stderr, "FAIL: old DLL must be rejected before mutating scene\n");
        return 1;
    }

    MultiItemDispatch live_dll = {
        reachin_multi_item_capabilities_v1,
        reachin_generate_multi_item_v1,
        reachin_multi_item_bundle_free,
        reachin_multi_item_get_manifest_json_v1,
    };
    if (preflight_multi_item(&live_dll, &scene_mutated) != 1 || scene_mutated != 0) {
        fprintf(stderr, "FAIL: live DLL missing multi-item capabilities\n");
        return 1;
    }

    size_t recipe_len = 0;
    char* recipe_json = read_file_all("validation/asset-v1/black.rsk.json", &recipe_len);
    if (!recipe_json) {
        fprintf(stderr, "FAIL: could not read validation/asset-v1/black.rsk.json\n");
        return 1;
    }

    size_t baseline_multi = reachin_live_multi_item_handle_count();
    size_t baseline_single = reachin_live_handle_count();
    int rc = 1;

    /* 1. Single bilateral item + get_item_id + borrow + lod0 check. */
    size_t req_len = 0;
    char* req_json = wrap_single_item_request(recipe_json, recipe_len, "c_item", "both",
                                              "[\"base_color\",\"normal\",\"orm\"]", &req_len);
    ReachinMultiItemBundle* bundle = NULL;
    if (!req_json ||
        reachin_generate_multi_item_v1((const uint8_t*)req_json, req_len, REACHIN_BODY_BUNDLED,
                                       NULL, 0, NULL, 0, &bundle) != REACHIN_STATUS_OK ||
        !bundle) {
        fprintf(stderr, "FAIL: generate_multi_item_v1 err=%s\n", reachin_last_error_message());
        goto cleanup;
    }

    size_t count = 0;
    const char* id_ptr = NULL;
    size_t id_len = 0;
    const char* manifest_ptr = NULL;
    size_t manifest_len = 0;
    const ReachinStaticAssets* borrowed = NULL;
    ReachinLodMeshView lod0;
    memset(&lod0, 0, sizeof(lod0));
    if (reachin_multi_item_get_item_count_v1(bundle, &count) != REACHIN_STATUS_OK || count != 1 ||
        reachin_multi_item_get_item_id_v1(bundle, 0, &id_ptr, &id_len) != REACHIN_STATUS_OK ||
        id_len != 6 || memcmp(id_ptr, "c_item", 6) != 0 ||
        reachin_multi_item_get_manifest_json_v1(bundle, &manifest_ptr, &manifest_len) !=
            REACHIN_STATUS_OK ||
        manifest_len == 0 ||
        reachin_multi_item_borrow_item_assets_v1(bundle, (const uint8_t*)"c_item", 6, &borrowed) !=
            REACHIN_STATUS_OK ||
        reachin_assets_get_lod_mesh(borrowed, 0, &lod0) != REACHIN_STATUS_OK ||
        lod0.triangle_count == 0) {
        fprintf(stderr, "FAIL: single-item queries failed\n");
        goto cleanup;
    }
    reachin_multi_item_bundle_free(bundle);
    bundle = NULL;

    /* 2. Left-black / right-white two-item bundle + reorder/hide/remove + failed edit. */
    char* t1 = replace_once(recipe_json, "\"thigh_high\"", "\"over_knee\"");
    char* t2 = t1 ? replace_once(t1, "0.66", "0.62") : NULL;
    char* r_left = t2 ? replace_once(t2, "\"optics_v1\": true",
                                     "\"optics_v1\": true, \"fit_basis\": \"target_neutral\"")
                      : NULL;
    char* r_right = r_left ? replace_once(r_left, "0.055,", "0.92,") : NULL;
    free(t1);
    free(t2);
    if (!r_left || !r_right) {
        /* Fallback: base_color format might differ slightly; inspect error directly. */
        free(r_left);
        free(r_right);
        fprintf(stderr, "FAIL: could not prepare left/right recipe variants\n");
        goto cleanup;
    }
    size_t lr_len = 0;
    char* lr_req = make_lr_request(r_left, strlen(r_left), r_right, strlen(r_right), &lr_len);
    free(r_left);
    free(r_right);

    ReachinMultiItemBundle* b_lr = NULL;
    if (!lr_req ||
        reachin_generate_multi_item_v1((const uint8_t*)lr_req, lr_len, REACHIN_BODY_BUNDLED,
                                       NULL, 0, NULL, 0, &b_lr) != REACHIN_STATUS_OK ||
        !b_lr) {
        fprintf(stderr, "FAIL: left/right generate err=%s\n", reachin_last_error_message());
        free(lr_req);
        goto cleanup;
    }
    free(lr_req);

    const ReachinStaticAssets* a_left = NULL;
    const ReachinStaticAssets* a_right = NULL;
    ReachinOpenPbrSurface mat_left, mat_right;
    if (reachin_multi_item_borrow_item_assets_v1(b_lr, (const uint8_t*)"left_black", 10, &a_left) !=
            REACHIN_STATUS_OK ||
        reachin_multi_item_borrow_item_assets_v1(b_lr, (const uint8_t*)"right_white", 11,
                                                 &a_right) != REACHIN_STATUS_OK ||
        reachin_assets_get_material(a_left, &mat_left) != REACHIN_STATUS_OK ||
        reachin_assets_get_material(a_right, &mat_right) != REACHIN_STATUS_OK ||
        mat_left.base_color[0] == mat_right.base_color[0]) {
        fprintf(stderr, "FAIL: left/right materials must be distinct\n");
        reachin_multi_item_bundle_free(b_lr);
        goto cleanup;
    }

    const char* edit_reo =
        "{\"op\":\"reorder\",\"inner_to_outer\":[\"right_white\",\"left_black\"]}";
    ReachinMultiItemBundle* b_reo = NULL;
    if (reachin_multi_item_apply_edit_v1(b_lr, (const uint8_t*)edit_reo, strlen(edit_reo),
                                         REACHIN_BODY_BUNDLED, NULL, 0, NULL, 0,
                                         &b_reo) != REACHIN_STATUS_OK ||
        !b_reo) {
        fprintf(stderr, "FAIL: reorder edit err=%s\n", reachin_last_error_message());
        reachin_multi_item_bundle_free(b_lr);
        goto cleanup;
    }

    const char* edit_hide = "{\"op\":\"set_visible\",\"item_id\":\"right_white\",\"visible\":false}";
    ReachinMultiItemBundle* b_hide = NULL;
    if (reachin_multi_item_apply_edit_v1(b_reo, (const uint8_t*)edit_hide, strlen(edit_hide),
                                         REACHIN_BODY_BUNDLED, NULL, 0, NULL, 0,
                                         &b_hide) != REACHIN_STATUS_OK ||
        !b_hide) {
        fprintf(stderr, "FAIL: set_visible edit failed\n");
        reachin_multi_item_bundle_free(b_reo);
        reachin_multi_item_bundle_free(b_lr);
        goto cleanup;
    }

    const char* edit_rem = "{\"op\":\"remove\",\"item_id\":\"right_white\"}";
    ReachinMultiItemBundle* b_rem = NULL;
    if (reachin_multi_item_apply_edit_v1(b_hide, (const uint8_t*)edit_rem, strlen(edit_rem),
                                         REACHIN_BODY_BUNDLED, NULL, 0, NULL, 0,
                                         &b_rem) != REACHIN_STATUS_OK ||
        !b_rem) {
        fprintf(stderr, "FAIL: remove edit failed\n");
        reachin_multi_item_bundle_free(b_hide);
        reachin_multi_item_bundle_free(b_reo);
        reachin_multi_item_bundle_free(b_lr);
        goto cleanup;
    }

    const char* edit_bad = "{\"op\":\"remove\",\"item_id\":\"missing\"}";
    ReachinMultiItemBundle* b_bad = NULL;
    if (reachin_multi_item_apply_edit_v1(b_rem, (const uint8_t*)edit_bad, strlen(edit_bad),
                                         REACHIN_BODY_BUNDLED, NULL, 0, NULL, 0,
                                         &b_bad) == REACHIN_STATUS_OK ||
        b_bad != NULL) {
        fprintf(stderr, "FAIL: invalid edit must fail and leave out NULL\n");
        reachin_multi_item_bundle_free(b_bad);
        reachin_multi_item_bundle_free(b_rem);
        reachin_multi_item_bundle_free(b_hide);
        reachin_multi_item_bundle_free(b_reo);
        reachin_multi_item_bundle_free(b_lr);
        goto cleanup;
    }

    reachin_multi_item_bundle_free(b_rem);
    reachin_multi_item_bundle_free(b_hide);
    reachin_multi_item_bundle_free(b_reo);
    reachin_multi_item_bundle_free(b_lr);

    /* 3. Negative controls. */
    if (!expect_gen_fail("{\"contract_version\":99}", "unknown_version")) goto cleanup;
    size_t bad_id_len = 0;
    char* bad_id = wrap_single_item_request(recipe_json, recipe_len, "bad id", "both", "[]",
                                            &bad_id_len);
    int ok_neg = bad_id && expect_gen_fail(bad_id, "bad_item_id");
    free(bad_id);
    if (!ok_neg) goto cleanup;

    char* p_json = replace_once(recipe_json, "\"thigh_high\"", "\"pantyhose\"");
    if (p_json) {
        size_t cl = 0;
        char* c_req = wrap_single_item_request(p_json, strlen(p_json), "p_left", "left", "[]", &cl);
        ok_neg = c_req && expect_gen_fail(c_req, "shared_crotch_single_leg");
        free(c_req);
        free(p_json);
        if (!ok_neg) goto cleanup;
    }

    char* no_opt = replace_once(recipe_json, "\"optics_v1\": true", "\"optics_v1\": false");
    if (no_opt) {
        size_t ml = 0;
        char* m_req = wrap_single_item_request(no_opt, strlen(no_opt), "m_opt", "both",
                                               "[\"optics_v1\"]", &ml);
        ok_neg = m_req && expect_gen_fail(m_req, "missing_required_texture");
        free(m_req);
        free(no_opt);
        if (!ok_neg) goto cleanup;
    }

    char* sing = replace_once(req_json, "[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]",
                              "[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]");
    ok_neg = sing && expect_gen_fail(sing, "singular_transform");
    free(sing);
    if (!ok_neg) goto cleanup;

    reachin_multi_item_bundle_free(NULL);
    if (reachin_live_multi_item_handle_count() != baseline_multi ||
        reachin_live_handle_count() != baseline_single) {
        fprintf(stderr, "FAIL: handle leak detected\n");
        goto cleanup;
    }

    printf("multi_item_c_client: OK (items=1+2, lod0_tris=%zu, manifest_bytes=%zu, edits+negatives OK)\n",
           lod0.triangle_count, manifest_len);
    rc = 0;

cleanup:
    reachin_multi_item_bundle_free(bundle);
    free(req_json);
    free(recipe_json);
    return rc;
}
