//! What crosses the socket. Requests to the helper are 48 bytes (six little-endian u64), with fds beside them;
//! messages from the helper are a u32 length and text. The host reads its socket plainly, never with an ancillary
//! buffer, except where a trial measures the other way on purpose.

use std::io::{self, Read, Write};
use std::os::fd::RawFd;

pub const BYE: u64 = 0;
pub const ESCAPE: u64 = 1;
pub const FRAMES: u64 = 2;

pub fn send_text(w: &mut impl Write, s: &str) -> io::Result<()> {
    w.write_all(&(s.len() as u32).to_le_bytes())?;
    w.write_all(s.as_bytes())
}

pub fn recv_text(r: &mut impl Read) -> io::Result<String> {
    let mut n = [0u8; 4];
    r.read_exact(&mut n)?;
    let mut b = vec![0u8; u32::from_le_bytes(n) as usize];
    r.read_exact(&mut b)?;
    String::from_utf8(b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// sendmsg with `data` and, where given, fds as SCM_RIGHTS.
pub fn send_with_fds(sock: RawFd, data: &[u8], fds: &[RawFd]) -> io::Result<()> {
    let mut iov = libc::iovec { iov_base: data.as_ptr() as *mut _, iov_len: data.len() };
    let space = unsafe_cmsg_space(fds.len());
    let mut ctrl = vec![0u8; space];
    // SAFETY: msghdr is plain data; zeroed is a valid empty header.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    if !fds.is_empty() {
        msg.msg_control = ctrl.as_mut_ptr() as *mut _;
        msg.msg_controllen = space;
        // SAFETY: the control buffer is CMSG_SPACE(fds) bytes, so the first header and its data fit in it.
        unsafe {
            let c = libc::CMSG_FIRSTHDR(&msg);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN((fds.len() * 4) as u32) as usize;
            std::ptr::copy_nonoverlapping(fds.as_ptr(), libc::CMSG_DATA(c) as *mut RawFd, fds.len());
        }
    }
    // SAFETY: msg's pointers are valid for the call.
    let r = unsafe { libc::sendmsg(sock, &msg, 0) };
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// recvmsg into `data` with room for up to `max` fds; returns the bytes read and the fds received.
pub fn recv_with_fds(sock: RawFd, data: &mut [u8], max: usize) -> io::Result<(usize, Vec<RawFd>)> {
    let mut iov = libc::iovec { iov_base: data.as_mut_ptr() as *mut _, iov_len: data.len() };
    let space = unsafe_cmsg_space(max);
    let mut ctrl = vec![0u8; space];
    // SAFETY: as in send_with_fds.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = ctrl.as_mut_ptr() as *mut _;
    msg.msg_controllen = space;
    // SAFETY: msg's pointers are valid for the call.
    let n = unsafe { libc::recvmsg(sock, &mut msg, libc::MSG_CMSG_CLOEXEC) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut fds = vec![];
    // SAFETY: the kernel filled the control buffer; the CMSG walk stays inside msg_controllen.
    unsafe {
        let mut c = libc::CMSG_FIRSTHDR(&msg);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let k = ((*c).cmsg_len - libc::CMSG_LEN(0) as usize) / 4;
                let p = libc::CMSG_DATA(c) as *const RawFd;
                for i in 0..k {
                    fds.push(*p.add(i));
                }
            }
            c = libc::CMSG_NXTHDR(&msg, c);
        }
    }
    Ok((n as usize, fds))
}

fn unsafe_cmsg_space(fds: usize) -> usize {
    // SAFETY: CMSG_SPACE is arithmetic.
    unsafe { libc::CMSG_SPACE((fds.max(1) * 4) as u32) as usize }
}

pub fn request(words: [u64; 6]) -> [u8; 48] {
    let mut b = [0u8; 48];
    for (i, w) in words.iter().enumerate() {
        b[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
    }
    b
}

pub fn words(b: &[u8; 48]) -> [u64; 6] {
    let mut w = [0u64; 6];
    for (i, x) in w.iter_mut().enumerate() {
        *x = u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
    }
    w
}

/// A string as JSON.
pub fn js(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
