//! Request heads by `httparse`, and what a server has to read from the headers.

use std::mem::MaybeUninit;

pub const MAX_HEADERS: usize = 64;

pub struct Request<'a> {
    pub method: &'a str,
    pub target: &'a str,
    pub minor_version: u8,
    pub keep_alive: bool,
    pub total_len: usize,
    pub has_one_host: bool,
}

fn has_token(value: &[u8], token: &str) -> bool {
    value.split(|&b| b == b',').any(|t| t.trim_ascii().eq_ignore_ascii_case(token.as_bytes()))
}

fn parse_length(value: &[u8]) -> Option<usize> {
    if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n = std::str::from_utf8(value).ok()?.parse::<usize>().ok()?;
    (n < 1 << 60).then_some(n)
}

/// True if an empty line ends after the first `seen` bytes, which had none.
fn has_head_end(buf: &[u8], seen: usize) -> bool {
    let tail = &buf[seen.saturating_sub(2)..];
    tail.windows(2).any(|w| w == b"\n\n") || tail.windows(3).any(|w| w == b"\n\r\n")
}

/// The request at the start of `buf`, `None` if its head is not all there, or the status to refuse
/// it with.
pub fn parse(buf: &[u8], seen: usize) -> Result<Option<Request<'_>>, u16> {
    if seen > 0 && !has_head_end(buf, seen) {
        return Ok(None);
    }
    let mut headers = [const { MaybeUninit::uninit() }; MAX_HEADERS];
    let mut req = httparse::Request::new(&mut []);
    let head_len = match req.parse_with_uninit_headers(buf, &mut headers) {
        Ok(httparse::Status::Complete(n)) => n,
        Ok(httparse::Status::Partial) => return Ok(None),
        Err(httparse::Error::TooManyHeaders) => return Err(431),
        Err(_) => return Err(400),
    };
    let minor_version = req.version.ok_or(400u16)?;
    let (mut length, mut hosts) = (None, 0);
    let (mut wants_close, mut wants_keep_alive) = (false, false);
    for h in req.headers.iter() {
        match h.name.len() {
            4 if h.name.eq_ignore_ascii_case("host") => hosts += 1,
            10 if h.name.eq_ignore_ascii_case("connection") => {
                wants_close |= has_token(h.value, "close");
                wants_keep_alive |= has_token(h.value, "keep-alive");
            }
            14 if h.name.eq_ignore_ascii_case("content-length") => {
                let n = parse_length(h.value).ok_or(400u16)?;
                if length.is_some_and(|other| other != n) {
                    return Err(400);
                }
                length = Some(n);
            }
            17 if h.name.eq_ignore_ascii_case("transfer-encoding") => return Err(501),
            _ => {}
        }
    }
    Ok(Some(Request {
        method: req.method.ok_or(400u16)?,
        target: req.path.ok_or(400u16)?,
        minor_version,
        keep_alive: !wants_close && (minor_version == 1 || wants_keep_alive),
        total_len: head_len + length.unwrap_or(0),
        has_one_host: hosts == 1 || (hosts == 0 && minor_version == 0),
    }))
}
