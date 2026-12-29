//! Structural contract parity checks across:
//! 1. `crates/reachin-ffi/include/reachin_ffi.h`
//! 2. `crates/reachin-ffi/src/{lib.rs,charted_pair.rs,native_attachment.rs}`
//! 3. `plugins/blender/reachin_stockings/{abi.py,multi_item_abi.py}`
//!
//! Also verifies live `reachin_abi_version()` and `#[repr(C)]` layout invariants.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    mem::{offset_of, size_of},
    path::{Path, PathBuf},
};

use reachin_ffi::{
    ReachinAbiVersion, ReachinAssetsInfo, ReachinBilateralBodyVertex, ReachinBilateralBodyView,
    ReachinBodyAlignment, ReachinFilamentInput, ReachinFilamentResponse, ReachinGenerateRequest,
    ReachinImageView, ReachinLodMeshView, ReachinOpenPbrSurface, ReachinStockingOpticalExt,
    ReachinVertex, reachin_abi_is_compatible, reachin_abi_version,
};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_file(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn parse_header_u32_macro(header: &str, name: &str) -> u32 {
    for line in header.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#define ") {
            let mut parts = rest.split_whitespace();
            if parts.next() == Some(name)
                && let Some(val) = parts.next()
            {
                let digits = val.trim_end_matches(['u', 'U']);
                return digits.parse::<u32>().unwrap_or_else(|e| {
                    panic!("invalid u32 macro {name} = {val}: {e}");
                });
            }
        }
    }
    panic!("missing #define {name} in reachin_ffi.h");
}

fn parse_header_exports(header: &str) -> BTreeSet<String> {
    let mut exports = BTreeSet::new();
    for (idx, _) in header.char_indices() {
        if header[idx..].starts_with("REACHIN_FFI_API ") {
            let line_start = header[..idx].rfind('\n').map_or(0, |p| p + 1);
            if header[line_start..idx].trim_start().starts_with('#') {
                continue;
            }
            let after = &header[idx + "REACHIN_FFI_API ".len()..];
            let Some(paren) = after.find('(') else {
                continue;
            };
            let decl = after[..paren].trim();
            let name = decl
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .rfind(|s| !s.is_empty())
                .unwrap_or_else(|| panic!("failed to extract function name from '{decl}'"));
            assert!(
                name.starts_with("reachin_"),
                "unexpected REACHIN_FFI_API export name '{name}'"
            );
            assert!(
                exports.insert(name.to_string()),
                "duplicate REACHIN_FFI_API declaration for '{name}'"
            );
        }
    }
    exports
}

fn parse_rust_exports(sources: &[(&str, String)]) -> BTreeSet<String> {
    let mut exports = BTreeSet::new();
    for (file, text) in sources {
        let mut search = text.as_str();
        while let Some(pos) = search.find("extern \"C\" fn ") {
            let after = &search[pos + "extern \"C\" fn ".len()..];
            let name_len = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            let name = &after[..name_len];
            if name.starts_with("reachin_") {
                assert!(
                    exports.insert(name.to_string()),
                    "duplicate extern \"C\" fn '{name}' in {file}"
                );
            }
            search = &after[name_len..];
        }
    }
    exports
}

fn parse_c_structs(header: &str) -> BTreeMap<String, Vec<String>> {
    let mut structs = BTreeMap::new();
    let mut search = header;
    while let Some(pos) = search.find("typedef struct ") {
        let after = &search[pos + "typedef struct ".len()..];
        let name_end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let name = after[..name_end].trim();
        let rest = after[name_end..].trim_start();
        // Skip opaque forward declarations (`typedef struct Foo Foo;`).
        if !rest.starts_with('{') {
            search = rest;
            continue;
        }
        let body_end = rest
            .find('}')
            .unwrap_or_else(|| panic!("unterminated struct {name}"));
        let body = &rest[1..body_end];
        let mut fields = Vec::new();
        for stmt in body.split(';') {
            let cleaned = stmt
                .lines()
                .map(|l| l.split("//").next().unwrap_or(l).trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if cleaned.is_empty() {
                continue;
            }
            // Strip trailing array suffix like `[3]` or `[16]`.
            let no_array = cleaned.split('[').next().unwrap_or(&cleaned).trim();
            let field_name = no_array
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .rfind(|s| !s.is_empty())
                .unwrap_or_else(|| panic!("failed to parse C field from '{cleaned}' in {name}"));
            fields.push(field_name.to_string());
        }
        assert!(
            structs.insert(name.to_string(), fields).is_none(),
            "duplicate C struct definition '{name}'"
        );
        search = &rest[body_end + 1..];
    }
    structs
}

fn parse_py_int_constant(source: &str, name: &str) -> u32 {
    let prefix = format!("{name} = ");
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&prefix) {
            return rest.trim().parse::<u32>().unwrap_or_else(|e| {
                panic!("invalid Python constant {name} = {rest}: {e}");
            });
        }
    }
    panic!("missing Python constant {name}");
}

fn parse_py_ctypes_structs(source: &str) -> BTreeMap<String, Vec<String>> {
    let mut structs = BTreeMap::new();
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if let Some(rest) = trimmed.strip_prefix("class ")
            && rest.contains("Structure):")
        {
            let name_end = rest.find('(').unwrap_or(rest.len());
            let class_name = rest[..name_end].trim().to_string();
            let mut fields = Vec::new();
            let mut in_fields = false;
            let mut j = i + 1;
            while j < lines.len() {
                let l = lines[j];
                if !l.trim().is_empty() && !l.starts_with(' ') && !l.starts_with('\t') {
                    break;
                }
                let t = l.trim();
                if t.starts_with("_fields_") {
                    in_fields = true;
                }
                if in_fields {
                    let mut scan = t;
                    while let Some(lparen) = scan.find("(\"") {
                        let after = &scan[lparen + 2..];
                        if let Some(quote_end) = after.find('"') {
                            fields.push(after[..quote_end].to_string());
                            scan = &after[quote_end + 1..];
                        } else {
                            break;
                        }
                    }
                    if t.contains(']') {
                        break;
                    }
                }
                j += 1;
            }
            assert!(
                !fields.is_empty(),
                "no _fields_ parsed for ctypes.Structure '{class_name}'"
            );
            assert!(
                structs.insert(class_name.clone(), fields).is_none(),
                "duplicate Python struct '{class_name}'"
            );
            i = j;
            continue;
        }
        i += 1;
    }
    structs
}

fn parse_py_reachin_symbols(source: &str) -> BTreeSet<String> {
    let mut symbols = BTreeSet::new();
    // 1. `lib.reachin_*` and `self._lib.reachin_*`
    let mut scan = source;
    while let Some(pos) = scan.find("reachin_") {
        let before = scan[..pos].chars().next_back();
        let after = &scan[pos..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let ident = &after[..end];
        let is_attr = before == Some('.');
        let is_quoted = before == Some('"') && after[end..].starts_with('"');
        if (is_attr || is_quoted) && ident.len() > "reachin_".len() {
            // Skip Python module name `reachin_stockings` or env var `REACHIN_FFI_LIB`.
            if ident != "reachin_stockings" && ident != "reachin_ffi" {
                symbols.insert(ident.to_string());
            }
        }
        scan = &after[end..];
    }
    symbols
}

#[test]
fn ffi_header_and_rust_exports_have_exact_parity() {
    let dir = manifest_dir();
    let header = read_file(&dir.join("include/reachin_ffi.h"));
    let rust_sources = [
        ("src/lib.rs", read_file(&dir.join("src/lib.rs"))),
        (
            "src/charted_pair.rs",
            read_file(&dir.join("src/charted_pair.rs")),
        ),
        (
            "src/native_attachment.rs",
            read_file(&dir.join("src/native_attachment.rs")),
        ),
    ];

    let header_exports = parse_header_exports(&header);
    let rust_exports = parse_rust_exports(&rust_sources);

    let missing_in_rust: Vec<_> = header_exports.difference(&rust_exports).collect();
    let extra_in_rust: Vec<_> = rust_exports.difference(&header_exports).collect();
    assert!(
        missing_in_rust.is_empty() && extra_in_rust.is_empty(),
        "FFI symbol mismatch:\n  in header but not Rust: {missing_in_rust:?}\n  in Rust but not header: {extra_in_rust:?}"
    );
    assert_eq!(
        header_exports.len(),
        37,
        "expected 37 exported REACHIN_FFI_API symbols in reachin_ffi.h, got {}",
        header_exports.len()
    );
}

#[test]
fn ffi_version_matches_header_macros_and_blender_adapter() {
    let dir = manifest_dir();
    let header = read_file(&dir.join("include/reachin_ffi.h"));
    let abi_py = read_file(&dir.join("../../plugins/blender/reachin_stockings/abi.py"));

    let major = parse_header_u32_macro(&header, "REACHIN_ABI_MAJOR");
    let minor = parse_header_u32_macro(&header, "REACHIN_ABI_MINOR");
    let patch = parse_header_u32_macro(&header, "REACHIN_ABI_PATCH");

    let live = reachin_abi_version();
    assert_eq!(live.abi_major, major);
    assert_eq!(live.abi_minor, minor);
    assert_eq!(live.abi_patch, patch);
    assert!(reachin_abi_is_compatible(major, minor));
    assert!(!reachin_abi_is_compatible(major + 1, 0));

    assert_eq!(parse_py_int_constant(&abi_py, "EXPECTED_ABI_MAJOR"), major);
    assert_eq!(parse_py_int_constant(&abi_py, "EXPECTED_ABI_MINOR"), minor);

    for status in [
        "REACHIN_STATUS_OK",
        "REACHIN_STATUS_INVALID_ARGUMENT",
        "REACHIN_STATUS_INCOMPATIBLE_VERSION",
        "REACHIN_STATUS_INVALID_RECIPE",
        "REACHIN_STATUS_INVALID_BODY",
        "REACHIN_STATUS_GENERATION_FAILED",
        "REACHIN_STATUS_OUT_OF_RANGE",
        "REACHIN_STATUS_NOT_AVAILABLE",
        "REACHIN_STATUS_INTERNAL_PANIC",
    ] {
        assert_eq!(
            parse_py_int_constant(&abi_py, status),
            parse_header_u32_macro(&header, status),
            "status code mismatch for {status}"
        );
    }
}

#[test]
fn blender_ctypes_structs_and_symbols_match_header() {
    let dir = manifest_dir();
    let header = read_file(&dir.join("include/reachin_ffi.h"));
    let abi_py = read_file(&dir.join("../../plugins/blender/reachin_stockings/abi.py"));
    let multi_py = read_file(&dir.join("../../plugins/blender/reachin_stockings/multi_item_abi.py"));

    let header_exports = parse_header_exports(&header);
    let c_structs = parse_c_structs(&header);

    let abi_structs = parse_py_ctypes_structs(&abi_py);
    assert!(
        !abi_structs.is_empty(),
        "expected ctypes.Structure definitions in abi.py"
    );
    for (name, py_fields) in &abi_structs {
        let c_fields = c_structs
            .get(name)
            .unwrap_or_else(|| panic!("abi.py struct '{name}' not found in reachin_ffi.h"));
        assert_eq!(
            py_fields, c_fields,
            "struct field mismatch for {name}: abi.py={py_fields:?}, header={c_fields:?}"
        );
    }

    let multi_structs = parse_py_ctypes_structs(&multi_py);
    let multi_aliases = [
        ("BodyVertex", "ReachinBilateralBodyVertex"),
        ("BodyView", "ReachinBilateralBodyView"),
    ];
    for (py_name, c_name) in multi_aliases {
        let py_fields = multi_structs
            .get(py_name)
            .unwrap_or_else(|| panic!("missing '{py_name}' in multi_item_abi.py"));
        let c_fields = c_structs
            .get(c_name)
            .unwrap_or_else(|| panic!("missing '{c_name}' in reachin_ffi.h"));
        assert_eq!(
            py_fields, c_fields,
            "struct field mismatch for {py_name} <-> {c_name}"
        );
    }

    let mut py_symbols = parse_py_reachin_symbols(&abi_py);
    py_symbols.extend(parse_py_reachin_symbols(&multi_py));
    assert!(
        !py_symbols.is_empty(),
        "expected reachin_* symbol references in Blender ABI adapters"
    );
    let unknown: Vec<_> = py_symbols.difference(&header_exports).collect();
    assert!(
        unknown.is_empty(),
        "Blender ABI references symbols missing from reachin_ffi.h: {unknown:?}"
    );
}

#[test]
fn repr_c_ffi_structs_have_expected_layout() {
    // Prefix invariant required for ABI version/size gating.
    assert_eq!(offset_of!(ReachinGenerateRequest, abi_major), 0);
    assert_eq!(offset_of!(ReachinGenerateRequest, abi_minor), 4);
    assert_eq!(offset_of!(ReachinGenerateRequest, struct_size), 8);
    assert_eq!(offset_of!(ReachinGenerateRequest, body_kind), 12);

    assert_eq!(size_of::<ReachinAbiVersion>(), 16 + 2 * size_of::<usize>());
    assert_eq!(size_of::<ReachinAssetsInfo>(), 40);
    assert_eq!(size_of::<ReachinStockingOpticalExt>(), 16);
    assert_eq!(size_of::<ReachinOpenPbrSurface>(), 128);
    assert_eq!(size_of::<ReachinFilamentInput>(), 28);
    assert_eq!(size_of::<ReachinFilamentResponse>(), 24);
    assert_eq!(size_of::<ReachinBilateralBodyVertex>(), 24);
    assert_eq!(size_of::<ReachinBilateralBodyView>(), 4 * size_of::<usize>());
    assert_eq!(size_of::<ReachinVertex>(), 80);
    assert_eq!(
        size_of::<ReachinLodMeshView>(),
        16 + 6 * size_of::<usize>()
    );
    assert_eq!(size_of::<ReachinBodyAlignment>(), 256 + 20 + 4);
    assert_eq!(size_of::<ReachinImageView>(), 16 + 2 * size_of::<usize>());
}
