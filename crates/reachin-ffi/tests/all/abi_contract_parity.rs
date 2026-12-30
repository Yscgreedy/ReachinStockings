//! Structural contract parity checks across:
//! 1. `crates/reachin-ffi/include/reachin_ffi.h`
//! 2. `crates/reachin-ffi/src/{lib.rs,types.rs,handle.rs,multi_item.rs,charted_pair.rs,native_attachment.rs}`
//! 3. `plugins/blender/reachin_stockings/{abi.py,multi_item_abi.py}`
//!
//! Checks literal shared struct field names/types/order (including arrays and
//! pointer targets), `repr(C)`/`no_mangle` annotations and symbol names. Rust/C
//! pointer constness is compared; ctypes cannot represent it. This is bounded
//! source parity, not compiler/loader ABI conformance. Also retain the live
//! `reachin_abi_version()` and selected Rust layout invariants below.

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
        let lines: Vec<_> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let line = line.trim();
            let Some((prefix, after)) = line.split_once("extern \"C\" fn ") else {
                continue;
            };
            let name = after.split('(').next().unwrap_or(after).trim();
            if !line.starts_with("//") && name.starts_with("reachin_") {
                assert!(
                    matches!(prefix, "pub " | "pub unsafe "),
                    "{file}: unexpected export declaration for {name}"
                );
                assert!(
                    i > 0 && lines[i - 1].trim() == "#[unsafe(no_mangle)]",
                    "{file}: {name} lacks the adjacent #[unsafe(no_mangle)] export annotation"
                );
                assert_ident(name);
                assert!(
                    exports.insert(name.to_string()),
                    "duplicate extern \"C\" fn '{name}' in {file}"
                );
            }
        }
    }
    exports
}

// This is deliberately a source-contract checker for the literal declarations
// below, not a Rust/C/Python parser. Unsupported type/field syntax fails closed.
// In particular it cannot prove compiler or ctypes field offsets, conditional
// compilation, dynamic export tables, function signatures or pointer lifetimes.
type Fields = Vec<(String, String)>;
type Structs = BTreeMap<String, Fields>;

fn assert_ident(name: &str) {
    assert!(
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        "invalid field or symbol identifier '{name}'"
    );
}

fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn array_type(ty: String, count: &str) -> String {
    let count = count.trim().parse::<usize>().expect("literal array length");
    assert!(count > 0, "zero-length array is outside this ABI contract");
    format!("[{ty};{count}]")
}

fn named_type(name: &str) -> String {
    match name {
        "ReachinVertex" | "ReachinStockingOpticalExt" | "ReachinBilateralBodyVertex" => {
            name.to_string()
        }
        _ => panic!("unsupported named field type '{name}'"),
    }
}

fn c_value_type(ty: &str) -> String {
    match ty.trim() {
        "uint8_t" => "u8".into(),
        "uint16_t" => "u16".into(),
        "uint32_t" => "u32".into(),
        "size_t" => "usize".into(),
        "float" => "f32".into(),
        "double" => "f64".into(),
        "char" => "char".into(),
        name => named_type(name),
    }
}

fn c_type(ty: &str) -> String {
    let ty = ty.trim();
    if let Some(pointee) = ty.strip_suffix('*') {
        let pointee = pointee.trim();
        if let Some(value) = pointee.strip_prefix("const ") {
            format!("*const {}", c_value_type(value))
        } else {
            format!("*mut {}", c_value_type(pointee))
        }
    } else {
        c_value_type(ty)
    }
}

fn parse_c_structs(header: &str) -> Structs {
    let mut structs = BTreeMap::new();
    let mut search = header;
    while let Some(pos) = search.find("typedef struct ") {
        let after = &search[pos + "typedef struct ".len()..];
        let name_end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let name = &after[..name_end];
        assert_ident(name);
        let rest = after[name_end..].trim_start();
        // Skip opaque forward declarations, which have no by-value layout.
        if !rest.starts_with('{') {
            search = rest;
            continue;
        }
        let body_end = rest
            .find('}')
            .unwrap_or_else(|| panic!("unterminated struct {name}"));
        let body = &rest[1..body_end];
        let typedef_end = rest[body_end + 1..].find(';').expect("typedef terminator");
        assert_eq!(
            rest[body_end + 1..body_end + 1 + typedef_end].trim(),
            name,
            "typedef alias mismatch for {name}"
        );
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
            let (decl, count) = if let Some((head, tail)) = cleaned.split_once('[') {
                (
                    head.trim(),
                    Some(tail.trim().strip_suffix(']').expect("C array suffix")),
                )
            } else {
                (cleaned.as_str(), None)
            };
            let split = decl
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .expect("C field needs a type");
            // The split character may be '*' immediately before the name.
            let (ty, field_name) = decl.split_at(split + 1);
            assert_ident(field_name);
            let ty = c_type(ty);
            let ty = match count {
                Some(n) => array_type(ty, n),
                None => ty,
            };
            fields.push((field_name.into(), ty));
        }
        assert!(
            structs.insert(name.into(), fields).is_none(),
            "duplicate C struct definition '{name}'"
        );
        search = &rest[body_end + 1 + typedef_end + 1..];
    }
    structs
}

fn rust_type(ty: &str) -> String {
    let ty = compact(ty);
    if let Some(value) = ty.strip_prefix("*const") {
        format!("*const {}", rust_type(value))
    } else if let Some(value) = ty.strip_prefix("*mut") {
        format!("*mut {}", rust_type(value))
    } else if let Some(inner) = ty.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let (value, count) = inner.split_once(';').expect("Rust array type");
        array_type(rust_type(value), count)
    } else {
        match ty.as_str() {
            "u8" | "u16" | "u32" | "usize" | "f32" | "f64" => ty,
            "c_char" => "char".into(),
            name => named_type(name),
        }
    }
}

fn parse_rust_structs(sources: &[(&str, String)], c_structs: &Structs) -> Structs {
    let mut structs = BTreeMap::new();
    for (file, text) in sources {
        let lines: Vec<_> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let Some(name) = line
                .trim()
                .strip_prefix("pub struct ")
                .and_then(|s| s.strip_suffix(" {"))
            else {
                continue;
            };
            if !c_structs.contains_key(name) {
                continue;
            }
            let attrs: Vec<_> = lines[..i]
                .iter()
                .rev()
                .map(|s| s.trim())
                .take_while(|s| s.starts_with("#["))
                .filter(|s| s.starts_with("#[repr"))
                .collect();
            assert_eq!(
                attrs,
                ["#[repr(C)]"],
                "{file}: {name} requires literal repr(C)"
            );
            let mut fields = Vec::new();
            let mut ended = false;
            for line in &lines[i + 1..] {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if line == "}" {
                    ended = true;
                    break;
                }
                let declaration = line
                    .strip_prefix("pub ")
                    .and_then(|s| s.strip_suffix(','))
                    .unwrap_or_else(|| panic!("{file}: unsupported {name} field '{line}'"));
                let (field, ty) = declaration.split_once(':').expect("Rust field declaration");
                assert_ident(field.trim());
                fields.push((field.trim().into(), rust_type(ty)));
            }
            assert!(ended, "{file}: unterminated struct {name}");
            assert!(
                structs.insert(name.into(), fields).is_none(),
                "duplicate Rust struct {name}"
            );
        }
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

fn py_type(ty: &str, aliases: &BTreeMap<String, String>) -> String {
    let ty = compact(ty);
    if let Some((value, count)) = ty.rsplit_once('*') {
        return array_type(py_type(value, aliases), count);
    }
    if let Some(value) = ty
        .strip_prefix("ctypes.POINTER(")
        .or_else(|| ty.strip_prefix("C.POINTER("))
        .and_then(|s| s.strip_suffix(')'))
    {
        return format!("*{}", py_type(value, aliases));
    }
    if let Some(value) = aliases.get(&ty) {
        return value.clone();
    }
    if let Some(value) = ty.strip_prefix("ctypes.").or_else(|| ty.strip_prefix("C.")) {
        return match value {
            "c_uint8" => "u8".into(),
            "c_uint16" => "u16".into(),
            "c_uint32" => "u32".into(),
            "c_size_t" => "usize".into(),
            "c_float" => "f32".into(),
            "c_double" => "f64".into(),
            "c_char" => "char".into(),
            "c_char_p" => "*char".into(),
            _ => panic!("unsupported ctypes field type '{ty}'"),
        };
    }
    match ty.as_str() {
        "ReachinVertex" | "ReachinStockingOpticalExt" => ty,
        "BodyVertex" if !aliases.is_empty() => "ReachinBilateralBodyVertex".into(),
        _ => panic!("unsupported Python field type '{ty}'"),
    }
}

fn multi_py_aliases(source: &str) -> BTreeMap<String, String> {
    let mut aliases = BTreeMap::new();
    for name in ["U32", "SIZE"] {
        let prefix = format!("{name} = ");
        let assignments: Vec<_> = source
            .lines()
            .filter_map(|line| line.strip_prefix(&prefix))
            .collect();
        assert_eq!(
            assignments.len(),
            1,
            "expected one literal Python alias {name}"
        );
        aliases.insert(name.into(), py_type(assignments[0], &BTreeMap::new()));
    }
    aliases
}

fn parse_py_ctypes_structs(source: &str, aliases: &BTreeMap<String, String>) -> Structs {
    let mut structs = BTreeMap::new();
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if let Some(rest) = trimmed.strip_prefix("class ")
            && rest.contains("Structure):")
        {
            let (class_name, base) = rest.split_once('(').expect("ctypes class name");
            assert_ident(class_name);
            assert!(matches!(base, "ctypes.Structure):" | "C.Structure):"));
            let mut j = i + 1;
            while j < lines.len() {
                let l = lines[j];
                if !l.trim().is_empty() && !l.starts_with(' ') && !l.starts_with('\t') {
                    break;
                }
                j += 1;
            }
            // These classes have only a literal _fields_ list; reject layout
            // overrides such as _pack_, _align_ or non-literal declarations.
            let body = lines[i + 1..j].join("\n");
            let mut fields_text = body
                .trim()
                .strip_prefix("_fields_ =")
                .and_then(|s| s.trim().strip_prefix('['))
                .and_then(|s| s.trim_end().strip_suffix(']'))
                .unwrap_or_else(|| panic!("unsupported ctypes class body for {class_name}"))
                .trim();
            let mut fields = Vec::new();
            while !fields_text.is_empty() {
                let tuple = fields_text.strip_prefix('(').expect("ctypes field tuple");
                let (name, rest) = tuple.split_once(',').expect("ctypes field/type separator");
                let name = name
                    .trim()
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .expect("literal ctypes field name");
                assert_ident(name);
                let mut depth = 0;
                let end = rest
                    .char_indices()
                    .find_map(|(idx, c)| match c {
                        '(' => {
                            depth += 1;
                            None
                        }
                        ')' if depth == 0 => Some(idx),
                        ')' => {
                            depth -= 1;
                            None
                        }
                        _ => None,
                    })
                    .expect("ctypes field tuple terminator");
                fields.push((name.into(), py_type(&rest[..end], aliases)));
                fields_text = rest[end + 1..].trim();
                if !fields_text.is_empty() {
                    fields_text = fields_text
                        .strip_prefix(',')
                        .expect("ctypes field separator")
                        .trim();
                }
            }
            assert!(!fields.is_empty(), "no fields for {class_name}");
            assert!(
                structs.insert(class_name.into(), fields).is_none(),
                "duplicate Python struct '{class_name}'"
            );
            i = j;
            continue;
        }
        i += 1;
    }
    structs
}

fn py_projection(fields: &Fields) -> Fields {
    // ctypes pointers do not spell C/Rust pointee constness. Check it in
    // C <-> Rust, and compare the same pointer level and target in Python.
    fields
        .iter()
        .map(|(name, ty)| {
            (
                name.clone(),
                ty.replace("*const ", "*").replace("*mut ", "*"),
            )
        })
        .collect()
}

fn assert_struct_parity(
    header: &str,
    rust_sources: &[(&str, String)],
    abi_py: &str,
    multi_py: &str,
) {
    let c = parse_c_structs(header);
    assert_eq!(c.len(), 13, "expected 13 concrete shared ABI structs");
    assert_eq!(
        c.values().map(Vec::len).sum::<usize>(),
        99,
        "expected 99 ABI fields"
    );
    assert_eq!(
        parse_rust_structs(rust_sources, &c),
        c,
        "ordered C/Rust field contract mismatch"
    );

    let mut py = parse_py_ctypes_structs(abi_py, &BTreeMap::new());
    let mut multi = parse_py_ctypes_structs(multi_py, &multi_py_aliases(multi_py));
    for (py_name, c_name) in [
        ("BodyVertex", "ReachinBilateralBodyVertex"),
        ("BodyView", "ReachinBilateralBodyView"),
    ] {
        let fields = multi
            .remove(py_name)
            .unwrap_or_else(|| panic!("missing {py_name}"));
        assert!(
            py.insert(c_name.into(), fields).is_none(),
            "duplicate Python ABI struct {c_name}"
        );
    }
    assert!(
        multi.is_empty(),
        "unexpected extra multi-item ctypes structs: {multi:?}"
    );
    let projected: Structs = c
        .iter()
        .map(|(name, fields)| (name.clone(), py_projection(fields)))
        .collect();
    assert_eq!(py, projected, "ordered C/Python field contract mismatch");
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

fn read_rust_sources(dir: &Path) -> [(&'static str, String); 6] {
    [
        ("src/lib.rs", read_file(&dir.join("src/lib.rs"))),
        ("src/types.rs", read_file(&dir.join("src/types.rs"))),
        ("src/handle.rs", read_file(&dir.join("src/handle.rs"))),
        (
            "src/multi_item.rs",
            read_file(&dir.join("src/multi_item.rs")),
        ),
        (
            "src/charted_pair.rs",
            read_file(&dir.join("src/charted_pair.rs")),
        ),
        (
            "src/native_attachment.rs",
            read_file(&dir.join("src/native_attachment.rs")),
        ),
    ]
}

#[test]
fn ffi_header_and_rust_exports_have_exact_parity() {
    let dir = manifest_dir();
    let header = read_file(&dir.join("include/reachin_ffi.h"));
    let rust_sources = read_rust_sources(&dir);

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
    let multi_py =
        read_file(&dir.join("../../plugins/blender/reachin_stockings/multi_item_abi.py"));

    let header_exports = parse_header_exports(&header);
    let rust_sources = read_rust_sources(&dir);
    assert_struct_parity(&header, &rust_sources, &abi_py, &multi_py);

    let mut py_symbols = parse_py_reachin_symbols(&abi_py);
    py_symbols.extend(parse_py_reachin_symbols(&multi_py));
    // Textual references are a subset: five C exports are intentionally not
    // referenced by these two Blender modules. This is not a loader test.
    assert_eq!(py_symbols.len(), 32, "expected 32 referenced C exports");
    let unknown: Vec<_> = py_symbols.difference(&header_exports).collect();
    assert!(
        unknown.is_empty(),
        "Blender ABI references symbols missing from reachin_ffi.h: {unknown:?}"
    );
}

// A Git checkout may use CRLF on Windows, while mutation targets have literal
// LF line breaks. Normalize only CRLF at the mutation boundary: no trimming,
// BOM removal, lone CR removal or changes to the structural parsers.
fn normalize_crlf(source: &str) -> String {
    source.replace("\r\n", "\n")
}

fn mutate_once(source: &str, old: &str, new: &str) -> String {
    let source = normalize_crlf(source);
    assert_eq!(
        source.matches(old).count(),
        1,
        "ambiguous mutation target {old}"
    );
    source.replacen(old, new, 1)
}

fn assert_rejected(label: &str, check: impl FnOnce() + std::panic::UnwindSafe) {
    assert!(
        std::panic::catch_unwind(check).is_err(),
        "mutation escaped: {label}"
    );
}

#[test]
fn ffi_source_parity_rejects_field_and_annotation_drift() {
    let dir = manifest_dir();
    let header = read_file(&dir.join("include/reachin_ffi.h"));
    let rust_sources = read_rust_sources(&dir);
    let abi_py = read_file(&dir.join("../../plugins/blender/reachin_stockings/abi.py"));
    let multi_py =
        read_file(&dir.join("../../plugins/blender/reachin_stockings/multi_item_abi.py"));
    // Run the complete baseline and all thirteen mutation controls on both
    // newline styles, independent of the checkout's actual core.autocrlf.
    for ending in ["\n", "\r\n"] {
        let variant = |source: &str| normalize_crlf(source).replace('\n', ending);
        let header = variant(&header);
        let rust_sources = rust_sources
            .clone()
            .map(|(file, source)| (file, variant(&source)));
        let abi_py = variant(&abi_py);
        let multi_py = variant(&multi_py);
        assert_source_parity_and_mutations(&header, &rust_sources, &abi_py, &multi_py);
    }
}

#[test]
fn ffi_mutation_boundary_preserves_non_crlf_characters() {
    assert_eq!(
        mutate_once("\u{feff}a\r\nb\rc\n", "b", "changed"),
        "\u{feff}a\nchanged\rc\n"
    );
}

fn assert_source_parity_and_mutations(
    header: &str,
    rust_sources: &[(&str, String); 6],
    abi_py: &str,
    multi_py: &str,
) {
    assert_struct_parity(header, rust_sources, abi_py, multi_py);
    assert_eq!(
        parse_rust_exports(rust_sources),
        parse_header_exports(header)
    );

    for (label, old, new) in [
        (
            "same-size C scalar",
            "uint32_t body_kind;",
            "float body_kind;",
        ),
        ("C array length", "float tangent[4];", "float tangent[3];"),
        (
            "C pointer target",
            "const float* body_positions;",
            "const uint32_t* body_positions;",
        ),
        (
            "C pointer constness",
            "const float* body_positions;",
            "float* body_positions;",
        ),
    ] {
        let changed = mutate_once(header, old, new);
        assert_rejected(label, || {
            assert_struct_parity(&changed, rust_sources, abi_py, multi_py)
        });
    }
    for (label, old, new) in [
        (
            "same-size Rust field reorder",
            "pub lod_count: u32,\n    pub result_flags: u32,",
            "pub result_flags: u32,\n    pub lod_count: u32,",
        ),
        (
            "Rust array length",
            "pub tangent: [f32; 4],",
            "pub tangent: [f32; 3],",
        ),
        (
            "Rust pointer constness",
            "pub body_positions: *const f32,",
            "pub body_positions: *mut f32,",
        ),
        (
            "Rust missing repr(C)",
            "#[repr(C)]\n#[derive(Debug, Clone, Copy)]\npub struct ReachinVertex {",
            "#[derive(Debug, Clone, Copy)]\npub struct ReachinVertex {",
        ),
    ] {
        let mut changed = (*rust_sources).clone();
        let target = changed
            .iter_mut()
            .find(|(_, src)| normalize_crlf(src).contains(old))
            .unwrap_or_else(|| panic!("missing Rust mutation target for {label}"));
        target.1 = mutate_once(&target.1, old, new);
        assert_rejected(label, || {
            assert_struct_parity(header, &changed, abi_py, multi_py)
        });
    }
    for (label, old, new) in [
        (
            "same-size Python scalar",
            "(\"body_kind\", ctypes.c_uint32)",
            "(\"body_kind\", ctypes.c_float)",
        ),
        (
            "Python array length",
            "(\"tangent\", ctypes.c_float * 4)",
            "(\"tangent\", ctypes.c_float * 3)",
        ),
        (
            "Python pointer target",
            "(\"body_positions\", ctypes.POINTER(ctypes.c_float))",
            "(\"body_positions\", ctypes.POINTER(ctypes.c_uint32))",
        ),
    ] {
        let changed = mutate_once(abi_py, old, new);
        assert_rejected(label, || {
            assert_struct_parity(header, rust_sources, &changed, multi_py)
        });
    }
    let changed = mutate_once(multi_py, "U32 = C.c_uint32", "U32 = C.c_float");
    assert_rejected("multi-item alias drift", || {
        assert_struct_parity(header, rust_sources, abi_py, &changed)
    });

    let mut changed = (*rust_sources).clone();
    changed[0].1 = mutate_once(
        &changed[0].1,
        "#[unsafe(no_mangle)]\npub extern \"C\" fn reachin_abi_version(",
        "pub extern \"C\" fn reachin_abi_version(",
    );
    assert_rejected("missing no_mangle", || {
        parse_rust_exports(&changed);
    });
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
    assert_eq!(
        size_of::<ReachinBilateralBodyView>(),
        4 * size_of::<usize>()
    );
    assert_eq!(size_of::<ReachinVertex>(), 80);
    assert_eq!(size_of::<ReachinLodMeshView>(), 16 + 6 * size_of::<usize>());
    assert_eq!(size_of::<ReachinBodyAlignment>(), 256 + 20 + 4);
    assert_eq!(size_of::<ReachinImageView>(), 16 + 2 * size_of::<usize>());
}
