//! Plain requests to GitHub, with the web code of Windows. They send no name, no number and no cookie.

use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::Networking::WinHttp::*;
use wob_disk::windows::{check, wide};

use crate::{key::TEST_SERVER, release::Version};

const PROJECT: &str = "Madscientiste/windowsonbtrfs";
const HTTPS: u16 = 443;

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self> {
        check(i32::from(!handle.is_null()), "start a request")?;
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub fn list() -> Result<Vec<u8>> {
    get(
        "api.github.com",
        &format!("/repos/{PROJECT}/releases?per_page=20"),
        4_000_000,
    )
}

pub fn file(version: Version, name: &str, limit: usize) -> Result<Vec<u8>> {
    get(
        "github.com",
        &format!("/{PROJECT}/releases/download/v{version}/{name}"),
        limit,
    )
}

fn get(host: &str, path: &str, limit: usize) -> Result<Vec<u8>> {
    answer(host, path, limit).with_context(|| format!("GitHub did not give {path}"))
}

fn answer(host: &str, path: &str, limit: usize) -> Result<Vec<u8>> {
    let (host, port, secure) = match TEST_SERVER {
        Some(port) => ("127.0.0.1", port.parse()?, 0),
        None => (host, HTTPS, WINHTTP_FLAG_SECURE),
    };
    let session = Handle::new(unsafe {
        WinHttpOpen(
            wide("WoB Manager").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    })?;
    // To find the name, to connect, to send, and for each part of the answer.
    check(
        unsafe { WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 30_000) },
        "set the time limits",
    )?;
    let connection =
        Handle::new(unsafe { WinHttpConnect(session.0, wide(host).as_ptr(), port, 0) })?;
    let request = Handle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            secure,
        )
    })?;
    let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
    check(
        unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const off).cast(),
                4,
            )
        },
        "turn cookies off",
    )?;
    check(
        unsafe { WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) },
        "connect",
    )?;
    check(
        unsafe { WinHttpReceiveResponse(request.0, null_mut()) },
        "wait for the answer",
    )?;

    let (mut status, mut size) = (0u32, 4u32);
    check(
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut size,
                null_mut(),
            )
        },
        "read the answer",
    )?;
    ensure!(status == 200, "it answered with number {status}");

    let mut data = vec![];
    let mut part = vec![0u8; 1 << 16];
    loop {
        let mut got = 0;
        check(
            unsafe {
                WinHttpReadData(
                    request.0,
                    part.as_mut_ptr().cast(),
                    part.len() as u32,
                    &mut got,
                )
            },
            "read the answer",
        )?;
        if got == 0 {
            return Ok(data);
        }
        data.extend_from_slice(&part[..got as usize]);
        if data.len() > limit {
            bail!("the answer is too big");
        }
    }
}
