//! HTTPS through WinHTTP (system proxy, TLS and certificates). Blocking: call from background threads only.

use std::ffi::c_void;

#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> *mut c_void;
    fn WinHttpSetTimeouts(h: *mut c_void, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpConnect(h: *mut c_void, server: *const u16, port: u16, reserved: u32) -> *mut c_void;
    fn WinHttpOpenRequest(h: *mut c_void, verb: *const u16, obj: *const u16, ver: *const u16, referrer: *const u16, accept: *const *const u16, flags: u32) -> *mut c_void;
    fn WinHttpSendRequest(h: *mut c_void, headers: *const u16, hlen: u32, opt: *const c_void, olen: u32, total: u32, ctx: usize) -> i32;
    fn WinHttpReceiveResponse(h: *mut c_void, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(h: *mut c_void, level: u32, name: *const u16, buf: *mut c_void, len: *mut u32, index: *mut u32) -> i32;
    fn WinHttpReadData(h: *mut c_void, buf: *mut c_void, len: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(h: *mut c_void) -> i32;
}

struct H(*mut c_void);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// One request to `https://host/path`. `headers` are "Name: value\r\n" lines (may be empty).
/// Returns the status code and the body (at most 2 MB); None when the server was not reached.
pub fn request(method: &str, host: &str, path: &str, headers: &str, body: &[u8]) -> Option<(u32, String)> {
    request_bytes(method, host, path, headers, body).map(|(s, b)| (s, String::from_utf8_lossy(&b).into_owned()))
}

/// `request` with the body as bytes (pictures). WinHTTP follows redirects, except from https to http.
pub fn request_bytes(method: &str, host: &str, path: &str, headers: &str, body: &[u8]) -> Option<(u32, Vec<u8>)> {
    let w = |s: &str| crate::gfx::utf16(&format!("{s}\0"));
    unsafe {
        let agent = w(&format!("Nova/{} (https://github.com/fevka/foo_nova)", crate::VERSION));
        let s = H(WinHttpOpen(agent.as_ptr(), 4 /*automatic proxy*/, std::ptr::null(), std::ptr::null(), 0));
        if s.0.is_null() {
            return None;
        }
        WinHttpSetTimeouts(s.0, 5000, 5000, 5000, 10000);
        let c = H(WinHttpConnect(s.0, w(host).as_ptr(), 443, 0));
        let r = H(WinHttpOpenRequest(c.0, w(method).as_ptr(), w(path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0x0080_0000 /*secure*/));
        if c.0.is_null() || r.0.is_null() {
            return None;
        }
        let hw = w(headers);
        let (hp, hl) = if headers.is_empty() { (std::ptr::null(), 0) } else { (hw.as_ptr(), u32::MAX /*zero-terminated*/) };
        let bp = if body.is_empty() { std::ptr::null() } else { body.as_ptr() as *const c_void };
        if WinHttpSendRequest(r.0, hp, hl, bp, body.len() as u32, body.len() as u32, 0) == 0 || WinHttpReceiveResponse(r.0, std::ptr::null_mut()) == 0 {
            return None;
        }
        let (mut status, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, 19 | 0x2000_0000 /*status code as number*/, std::ptr::null(), &mut status as *mut u32 as *mut c_void, &mut len, std::ptr::null_mut());
        let mut out = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            let mut n = 0u32;
            if WinHttpReadData(r.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut n) == 0 {
                return None;
            }
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n as usize]);
            if out.len() > 2 << 20 {
                return None;
            }
        }
        Some((status, out))
    }
}
