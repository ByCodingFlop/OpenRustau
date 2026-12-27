//! What this engine doesn't implement: audio output and f0 estimation. Those
//! calls go to OpenUtau's own library, `worldline_original.dll` next to this one.

use std::ffi::{c_char, c_void};
use std::sync::OnceLock;

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleExW(flags: u32, name: *const c_void, module: *mut *mut c_void) -> i32;
    fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

fn module() -> Option<usize> {
    static M: OnceLock<Option<usize>> = OnceLock::new();
    // SAFETY: Win32 calls on valid buffers. The full path keeps the search
    // order from picking a library elsewhere.
    *M.get_or_init(|| unsafe {
        let mut this = std::ptr::null_mut();
        // FROM_ADDRESS | UNCHANGED_REFCOUNT
        if GetModuleHandleExW(6, module as *const c_void, &mut this) == 0 {
            return None;
        }
        let mut path = vec![0u16; 32768];
        let n = GetModuleFileNameW(this, path.as_mut_ptr(), path.len() as u32) as usize;
        path.truncate(n);
        let dir = path.iter().rposition(|c| *c == b'\\' as u16)? + 1;
        path.truncate(dir);
        path.extend("worldline_original.dll\0".encode_utf16());
        let m = LoadLibraryW(path.as_ptr());
        (!m.is_null()).then_some(m as usize)
    })
}

fn symbol(name: &'static std::ffi::CStr) -> Option<*mut c_void> {
    // SAFETY: the module is never unloaded.
    let p = unsafe { GetProcAddress(module()? as *mut c_void, name.as_ptr()) };
    (!p.is_null()).then_some(p)
}

macro_rules! forward {
    ($($name:ident($($a:ident: $t:ty),*) -> $r:ty = $missing:expr;)*) => {$(
        /// # Safety
        /// As the function of the same name in OpenUtau's worldline library.
        #[no_mangle]
        pub unsafe extern "C" fn $name($($a: $t),*) -> $r {
            static F: OnceLock<Option<usize>> = OnceLock::new();
            let name = concat!(stringify!($name), "\0");
            let f = *F.get_or_init(|| {
                symbol(std::ffi::CStr::from_bytes_with_nul(name.as_bytes()).unwrap()).map(|p| p as usize)
            });
            match f {
                Some(p) => std::mem::transmute::<usize, unsafe extern "C" fn($($t),*) -> $r>(p)($($a),*),
                None => $missing,
            }
        }
    )*};
}

type P = *mut c_void;

forward! {
    F0(samples: *const f32, length: i32, fs: i32, frame_period: f64, method: i32, f0: *mut f64) -> i32 = 0;
    ou_get_audio_device_infos(infos: P, max_count: i32) -> i32 = 0;
    ou_free_audio_device_infos(infos: P, count: i32) -> () = ();
    ou_init_audio_device(api: u32, id: u64, callback: P) -> P = std::ptr::null_mut();
    ou_init_audio_device_auto(callback: P) -> P = std::ptr::null_mut();
    ou_get_audio_device_api(context: P) -> P = std::ptr::null_mut();
    ou_get_audio_device_name(context: P) -> P = std::ptr::null_mut();
    ou_free_audio_device(context: P) -> i32 = -1;
    ou_audio_device_start(context: P) -> i32 = -1;
    ou_audio_device_stop(context: P) -> i32 = -1;
    ou_audio_get_error_message(code: i32) -> P = c"worldline_original.dll is missing".as_ptr() as P;
}
