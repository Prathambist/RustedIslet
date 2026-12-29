//! Windows' own HTTPS.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_FILE_TOO_LARGE, ERROR_TIMEOUT};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{Error, HSTRING, PCWSTR, Result, w};

/// A WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(made: *mut c_void) -> Result<Self> {
        if made.is_null() { Err(Error::from_thread()) } else { Ok(Self(made)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: made by WinHTTP and closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub struct Web(Handle);

/// How far to go for an answer.
pub struct Limits {
    pub bytes: usize,
    pub time: Duration,
}

impl Web {
    /// `name` is what the services are told is asking.
    pub fn open(name: PCWSTR) -> Result<Self> {
        // SAFETY: the name is live, and so is the handle.
        unsafe {
            let made = WinHttpOpen(name, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
            let session = Handle::new(made)?;
            WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 8000)?;
            Ok(Self(session))
        }
    }

    /// The status and the text.
    pub fn text(&self, host: &str, path: &str) -> Result<(u32, String)> {
        let (status, answer) = self.get(host, path, Limits { bytes: 4 << 20, time: Duration::from_secs(20) })?;
        Ok((status, String::from_utf8_lossy(&answer).into_owned()))
    }

    /// The status and the bytes. Always over HTTPS, and Windows checks who answers.
    pub fn get(&self, host: &str, path: &str, limits: Limits) -> Result<(u32, Vec<u8>)> {
        let started = Instant::now();
        // SAFETY: the handles are live, and the buffer is as long as said.
        self.ask(host, path, true, |request| unsafe {
            let (mut status, mut size) = (0u32, 4);
            let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
            WinHttpQueryHeaders(request.0, what, PCWSTR::null(), Some((&raw mut status).cast()), &mut size, null_mut())?;
            let mut answer = vec![];
            let mut part = [0u8; 8192];
            loop {
                let mut read = 0;
                WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read)?;
                if read == 0 {
                    return Ok((status, answer));
                }
                answer.extend_from_slice(&part[..read as usize]);
                if answer.len() > limits.bytes {
                    return Err(ERROR_FILE_TOO_LARGE.into());
                }
                if started.elapsed() > limits.time {
                    return Err(ERROR_TIMEOUT.into());
                }
            }
        })
    }

    /// The address a page sends browsers on to, without going there.
    pub fn leads_to(&self, host: &str, path: &str) -> Result<String> {
        self.ask(host, path, false, |request| {
            let mut to = [0u16; 1024];
            let mut size = size_of_val(&to) as u32;
            // SAFETY: the buffer is live and that long; a longer address is an error.
            unsafe {
                let to = Some(to.as_mut_ptr().cast());
                WinHttpQueryHeaders(request.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), to, &mut size, null_mut())?;
            }
            Ok(String::from_utf16_lossy(to.get(..size as usize / 2).unwrap_or_default()))
        })
    }

    fn ask<T>(&self, host: &str, path: &str, follow: bool, read: impl FnOnce(&Handle) -> Result<T>) -> Result<T> {
        let (host, path) = (HSTRING::from(host), HSTRING::from(path));
        // SAFETY: each handle outlives the ones made from it, and the option is a DWORD.
        let (request, _host) = unsafe {
            let host = Handle::new(WinHttpConnect(self.0.0, &host, 443, 0))?;
            let none = PCWSTR::null();
            let request = WinHttpOpenRequest(host.0, w!("GET"), &path, none, none, null(), WINHTTP_FLAG_SECURE);
            let request = Handle::new(request)?;
            if !follow {
                let stay = WINHTTP_DISABLE_REDIRECTS.to_ne_bytes();
                WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&stay))?;
            }
            WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(request.0, null_mut())?;
            (request, host)
        };
        read(&request)
    }
}
