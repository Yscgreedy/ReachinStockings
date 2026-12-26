//! Test DLL for the UE adapter's clean incompatible-version path. Not for distribution.

#[repr(C)]
pub struct Version {
    abi_major: u32,
    abi_minor: u32,
    abi_patch: u32,
    capabilities: u32,
    core_version: *const core::ffi::c_char,
    recipe_schema_version: *const core::ffi::c_char,
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_abi_version() -> Version {
    Version {
        abi_major: 99,
        abi_minor: 0,
        abi_patch: 0,
        capabilities: 3,
        core_version: core::ptr::null(),
        recipe_schema_version: core::ptr::null(),
    }
}
