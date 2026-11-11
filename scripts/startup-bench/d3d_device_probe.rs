//! Standalone diagnostic: native device creation only, no windows or application settings.
//! Build with rustc -O --edition 2024; no Cargo dependencies.
use std::{ffi::c_void, ptr, time::Instant};

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
const IID_DEVICE12: Guid = Guid(
    0x189819f1,
    0x1db6,
    0x4b57,
    [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
);
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}
type Create12 = unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32;
type Create11 = unsafe extern "system" fn(
    *mut c_void,
    u32,
    *mut c_void,
    u32,
    *const u32,
    u32,
    u32,
    *mut *mut c_void,
    *mut u32,
    *mut *mut c_void,
) -> i32;

unsafe fn release(object: *mut c_void) {
    if !object.is_null() {
        // All returned interfaces derive from IUnknown; Release is vtable slot 2.
        let table = unsafe { *(object as *mut *mut *mut c_void) };
        let release: unsafe extern "system" fn(*mut c_void) -> u32 =
            unsafe { std::mem::transmute(*table.add(2)) };
        unsafe {
            release(object);
        }
    }
}
fn main() {
    let api = std::env::args().nth(1).unwrap_or_else(|| "d3d12".into());
    assert!(api == "d3d12" || api == "d3d11");
    let module_name: Vec<u16> = format!("{api}.dll\0").encode_utf16().collect();
    let time = Instant::now();
    let module = unsafe { LoadLibraryW(module_name.as_ptr()) };
    assert!(!module.is_null(), "LoadLibraryW failed");
    let load_ms = time.elapsed().as_secs_f64() * 1000.0;
    let symbol = if api == "d3d12" {
        c"D3D12CreateDevice"
    } else {
        c"D3D11CreateDevice"
    };
    let proc = unsafe { GetProcAddress(module, symbol.as_ptr().cast()) };
    assert!(!proc.is_null(), "GetProcAddress failed");
    let create = || {
        let mut device = ptr::null_mut();
        let hr = if api == "d3d12" {
            let call: Create12 = unsafe { std::mem::transmute(proc) };
            unsafe { call(ptr::null_mut(), 0xb000, &IID_DEVICE12, &mut device) }
        } else {
            let call: Create11 = unsafe { std::mem::transmute(proc) };
            let feature_level = 0xb000;
            unsafe {
                call(
                    ptr::null_mut(),
                    1,
                    ptr::null_mut(),
                    0,
                    &feature_level,
                    1,
                    7,
                    &mut device,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            }
        };
        assert!(
            hr >= 0 && !device.is_null(),
            "CreateDevice failed HRESULT {hr:#x}"
        );
        device
    };
    let time = Instant::now();
    let first = create();
    let first_ms = time.elapsed().as_secs_f64() * 1000.0;
    let time = Instant::now();
    let second = create();
    let repeated_ms = time.elapsed().as_secs_f64() * 1000.0;
    let same = first == second;
    unsafe {
        release(second);
        release(first);
        FreeLibrary(module);
    }
    println!(
        "{{\"api\":\"{api}\",\"load_library_ms\":{load_ms:.6},\"first_device_ms\":{first_ms:.6},\"second_device_while_first_alive_ms\":{repeated_ms:.6},\"same_interface_pointer\":{same},\"pid\":{}}}",
        std::process::id()
    );
}
