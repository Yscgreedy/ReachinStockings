use std::sync::{Mutex, MutexGuard};

static FFI_HANDLE_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn lock_ffi_handles() -> MutexGuard<'static, ()> {
    FFI_HANDLE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

mod abi_contract_parity;
mod ffi_lifecycle;
mod multi_item_ffi;
