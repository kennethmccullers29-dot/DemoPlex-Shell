//! Web requests and web sockets through Windows, which checks the certificates and knows the proxy.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Networking::WinHttp::*;
use windows::core::{Error, HSTRING, PCWSTR, w};

struct Handle(*mut c_void);

// SAFETY: the handles of WinHTTP can be used and closed on any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    fn new(h: *mut c_void) -> Result<Handle, String> {
        if h.is_null() { Err(why(Error::from_thread())) } else { Ok(Handle(h)) }
    }

    fn set(&self, option: u32, value: u32) -> Result<(), String> {
        // SAFETY: the handle is open, and the number lives until the call returns.
        unsafe { WinHttpSetOption(Some(self.0), option, Some(&value.to_ne_bytes())) }.map_err(why)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: closed only here.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn why(e: Error) -> String {
    match e.code().0 as u32 & 0xFFFF {
        12002 | 12007 | 12029 | 12030 | 12152 => "There is no connection.".into(),
        12175 => "The connection isn\u{2019}t safe: Windows doesn\u{2019}t trust the certificate.".into(),
        n => format!("The connection failed (error {n})."),
    }
}

/// Whether it is encrypted, the host, the port, and the rest. Only tests may do without encryption.
fn split(url: &str) -> Option<(bool, &str, u16, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let safe = match scheme {
        "https" | "wss" => true,
        "http" | "ws" if cfg!(test) => false,
        _ => return None,
    };
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let (host, port) = host.split_once(':').map_or(Some((host, if safe { 443 } else { 80 })), |(h, p)| Some((h, p.parse().ok()?)))?;
    let plain = |c: char| c.is_ascii_graphic();
    (!host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || "-.".contains(c)) && path.chars().all(plain)).then_some((safe, host, port, path))
}

/// Whether this can be opened as an address of the web, which also may be on another computer.
pub fn is_link(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && url.len() < 2000 && !url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"')
}

/// Sends a request, and waits for the beginning of the answer.
fn begin(method: &str, url: &str, headers: &str, body: &[u8], socket: bool) -> Result<(u16, [Handle; 2]), String> {
    static ALL: OnceLock<Result<Handle, String>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        // SAFETY: plain texts.
        let h = Handle::new(unsafe { WinHttpOpen(w!("unofficial-client/0.1"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0) })?;
        // Windows unpacks gzip and deflate by itself.
        h.set(WINHTTP_OPTION_DECOMPRESSION, 3)?;
        Ok(h)
    });
    let all = all.as_ref().map_err(Clone::clone)?;
    let (safe, host, port, path) = split(url).ok_or("The address isn\u{2019}t valid.")?;
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    // SAFETY: all texts and buffers live until the calls return, and `to` outlives the request, for it is dropped last.
    unsafe {
        let to = Handle::new(WinHttpConnect(all.0, &HSTRING::from(host), port, 0))?;
        let flags = if safe { WINHTTP_FLAG_SECURE } else { Default::default() };
        let r = Handle::new(WinHttpOpenRequest(to.0, &HSTRING::from(method), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        // The key of the user must not go along to another address.
        r.set(WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER)?;
        r.set(WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES)?;
        // Through a socket, something comes at least every 42 seconds.
        // A file may take a while on a slow line.
        WinHttpSetTimeouts(r.0, 10_000, 10_000, 20_000 + (body.len() / 50) as i32, if socket { 90_000 } else { 20_000 }).map_err(why)?;
        if socket {
            WinHttpSetOption(Some(r.0), WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, None).map_err(why)?;
        }
        let headers: Vec<u16> = headers.encode_utf16().collect();
        let body_at = (!body.is_empty()).then_some(body.as_ptr().cast());
        WinHttpSendRequest(r.0, (!headers.is_empty()).then_some(&headers[..]), body_at, body.len() as u32, body.len() as u32, 0).map_err(why)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(why)?;
        let status = number(&r, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0) as u16;
        Ok((status, [r, to]))
    }
}

fn number(r: &Handle, what: u32) -> Option<u32> {
    let (mut n, mut size) = (0u32, 4u32);
    // SAFETY: the number has the size that the call is told.
    unsafe { WinHttpQueryHeaders(r.0, what | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut n).cast()), &mut size, std::ptr::null_mut()) }.ok()?;
    Some(n)
}

fn other(r: &Handle) -> Option<String> {
    let mut text = [0u16; 2048];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the buffer has the size that the call is told.
    unsafe { WinHttpQueryHeaders(r.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), Some(text.as_mut_ptr().cast()), &mut size, std::ptr::null_mut()) }.ok()?;
    String::from_utf16(text.get(..size as usize / 2)?).ok()
}

pub struct Answer {
    pub status: u16,
    /// How many seconds the server wants to be left alone.
    pub wait: Option<u32>,
    /// The address that has it instead. Nobody goes there by itself, for the headers may hold a secret.
    pub other: Option<String>,
    pub body: Vec<u8>,
}

/// Asks for something. An answer with more than `most` bytes is an error.
pub fn ask(method: &str, url: &str, headers: &str, body: &[u8], most: usize) -> Result<Answer, String> {
    let (status, r) = begin(method, url, headers, body, false)?;
    let mut all = Vec::new();
    let mut some = vec![0u8; 65536];
    loop {
        let mut n = 0;
        // SAFETY: the buffer has the size that the call is told.
        unsafe { WinHttpReadData(r[0].0, some.as_mut_ptr().cast(), some.len() as u32, &mut n) }.map_err(why)?;
        if n == 0 {
            break;
        }
        all.extend_from_slice(&some[..n as usize]);
        if all.len() > most {
            return Err("The answer is too large.".into());
        }
    }
    Ok(Answer { status, wait: number(&r[0], WINHTTP_QUERY_RETRY_AFTER), other: other(&r[0]), body: all })
}

/// One thread may read from it while another one sends.
pub struct Socket(Handle, #[expect(dead_code, reason = "the connection it goes through")] Handle);

impl Socket {
    pub fn open(url: &str) -> Result<Socket, String> {
        let (status, [r, to]) = begin("GET", url, "", &[], true)?;
        if status != 101 {
            return Err(format!("The server gave the answer {status}."));
        }
        // SAFETY: the request was answered, and is closed after this.
        Ok(Socket(Handle::new(unsafe { WinHttpWebSocketCompleteUpgrade(r.0, None) })?, to))
    }

    pub fn send(&self, text: &str) -> bool {
        // SAFETY: the text lives until the call returns.
        unsafe { WinHttpWebSocketSend(self.0.0, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, Some(text.as_bytes())) == 0 }
    }

    /// Waits for the next message. Fails with the code of the end, or with 0 if the connection broke.
    pub fn receive(&self) -> Result<Vec<u8>, u16> {
        const MOST: usize = 128 << 20;
        let mut all = Vec::new();
        let mut some = vec![0u8; 65536];
        loop {
            let (mut n, mut kind) = (0, WINHTTP_WEB_SOCKET_BUFFER_TYPE::default());
            // SAFETY: the buffer has the size that the call is told.
            let failed = unsafe { WinHttpWebSocketReceive(self.0.0, some.as_mut_ptr().cast(), some.len() as u32, &mut n, &mut kind) };
            if failed != 0 || all.len() > MOST {
                return Err(0);
            }
            if kind == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE {
                let (mut code, mut said) = (0, 0);
                // SAFETY: both numbers live until the call returns, and the reason isn't asked for.
                unsafe { WinHttpWebSocketQueryCloseStatus(self.0.0, &mut code, None, 0, &mut said) };
                return Err(code);
            }
            all.extend_from_slice(&some[..n as usize]);
            if kind == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE || kind == WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE {
                return Ok(all);
            }
        }
    }

    /// Says goodbye. The thread that reads gets the answer to that.
    pub fn end(&self, code: u16) {
        // SAFETY: a plain call.
        unsafe { WinHttpWebSocketShutdown(self.0.0, code, None, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_addresses() {
        assert_eq!(split("https://a.example/api/v1?x=1"), Some((true, "a.example", 443, "/api/v1?x=1")));
        assert_eq!(split("wss://a.example?v=1"), Some((true, "a.example", 443, "?v=1")));
        assert_eq!(split("http://127.0.0.1:80/"), Some((false, "127.0.0.1", 80, "/")));
        for bad in ["ftp://a.example/", "https:///x", "https://user@a.example/", "https://a.example/a b", "https://a.example:x/", "nothing"] {
            assert_eq!(split(bad), None, "{bad}");
        }
        assert!(is_link("https://a.example/x") && !is_link("file:///C:/x") && !is_link("https://a.example/\" x"));
    }
}
