"""A loopback host for the browser: the blur served over HTTP on 127.0.0.1, for a page's worker to call.

    host [--port P]          (P = 0, the default, takes a free port; the line printed says which)

    POST /blur?size=S&threads=N   body: the image, RGBA16 little-endian, S*S*4 values
      -> 200, body: the blurred image; header X-Kernel-Ms: the kernel's own time

Mojo's standard library has no sockets or HTTP, so the host speaks HTTP/1.1 itself
over the system's sockets through `external_call`: one connection at a time, kept
alive, and only what a browser's fetch sends (a CORS preflight, then the POST).
Its answers carry the headers a cross-origin-isolated page needs (CORS, and
Cross-Origin-Resource-Policy: cross-origin). It listens on 127.0.0.1 only.
"""

from std.ffi import external_call, c_int
from std.memory.alloc import unsafe_alloc
from std.sys import argv, exit, stderr
from std.time import perf_counter_ns

from rocket.blur import blur, blur_weights, TAPS


comptime BytePtr = Pointer[UInt8, MutUntrackedOrigin]
comptime HEAD_MAX = 16384
comptime MSG_NOSIGNAL = 0x4000


def _send_all(fd: c_int, data: BytePtr, n: Int) -> Bool:
    var sent = 0
    while sent < n:
        var r = external_call["send", Int](fd, data.unsafe_offset(sent), n - sent, c_int(MSG_NOSIGNAL))
        if r <= 0:
            return False
        sent += r
    return True


def _send_text(fd: c_int, text: String) -> Bool:
    var b = text.as_bytes()
    return _send_all(fd, b.unsafe_ptr().unsafe_mut_cast[True]().unsafe_origin_cast[MutUntrackedOrigin](), len(b))


def _recv_some(fd: c_int, into: BytePtr, n: Int) -> Int:
    return external_call["recv", Int](fd, into, n, c_int(0))


def _lower(c: UInt8) -> UInt8:
    return c + 32 if c >= 65 and c <= 90 else c


def _starts(p: BytePtr, n: Int, at: Int, word: StringSpan) -> Bool:
    """Whether the bytes at `at` begin with `word`, case aside."""
    var w = word.as_bytes()
    if at + len(w) > n:
        return False
    for i in range(len(w)):
        if _lower(p[unsafe_offset=at + i]) != _lower(w[i]):
            return False
    return True


def _number_after(p: BytePtr, n: Int, from_: Int, to: Int, key: StringSpan) -> Int:
    """The decimal number after the first `key` in bytes from_ ..< to, or -1."""
    for i in range(from_, to):
        if _starts(p, n, i, key):
            var at = i + key.byte_length()
            while at < to and p[unsafe_offset=at] == 32:
                at += 1
            var v = -1
            while at < to and p[unsafe_offset=at] >= 48 and p[unsafe_offset=at] <= 57:
                v = (0 if v < 0 else v * 10) + Int(p[unsafe_offset=at] - 48)
                at += 1
            return v
    return -1


def _contains(p: BytePtr, n: Int, from_: Int, to: Int, word: StringSpan) -> Bool:
    for i in range(from_, to):
        if _starts(p, n, i, word):
            return True
    return False


comptime CORS = String(
    "Access-Control-Allow-Origin: *\r\n"
    "Access-Control-Allow-Methods: POST, OPTIONS\r\n"
    "Access-Control-Allow-Headers: content-type\r\n"
    "Access-Control-Expose-Headers: X-Kernel-Ms\r\n"
    "Access-Control-Max-Age: 600\r\n"
    "Cross-Origin-Resource-Policy: cross-origin\r\n"
)


def _answer(fd: c_int, status: String, body: String) -> Bool:
    return _send_text(
        fd,
        String("HTTP/1.1 ", status, "\r\n", CORS, "Content-Type: text/plain\r\nContent-Length: ", body.byte_length(), "\r\n\r\n", body),
    )


struct Host:
    var weights: Pointer[Float32, MutUntrackedOrigin]
    var head: BytePtr

    def __init__(out self):
        self.weights = unsafe_alloc[Float32](TAPS)
        blur_weights(self.weights)
        self.head = unsafe_alloc[UInt8](HEAD_MAX)

    def __deinit__(deinit self):
        self.weights.unsafe_free()
        self.head.unsafe_free()

    def serve(self, fd: c_int):
        """One connection: requests until the browser closes it."""
        var have = 0  # bytes of the next request already read
        while True:
            # The head: up to the blank line.
            var end = -1
            while end < 0:
                for i in range(have - 3):
                    if self.head[unsafe_offset=i] == 13 and self.head[unsafe_offset=i + 1] == 10 and self.head[unsafe_offset=i + 2] == 13 and self.head[unsafe_offset=i + 3] == 10:
                        end = i + 4
                        break
                if end >= 0:
                    break
                if have == HEAD_MAX:
                    _ = _answer(fd, "431 Request Header Fields Too Large", "the request's head is too long\n")
                    return
                var r = _recv_some(fd, self.head.unsafe_offset(have), HEAD_MAX - have)
                if r <= 0:
                    return
                have += r
            var line_end = 0
            while self.head[unsafe_offset=line_end] != 13:
                line_end += 1
            var length = max(_number_after(self.head, end, line_end, end, "\r\ncontent-length:"), 0)
            if _starts(self.head, end, 0, "OPTIONS "):
                if not _answer(fd, "204 No Content", ""):
                    return
            elif _starts(self.head, end, 0, "POST /blur"):
                var size = _number_after(self.head, end, 0, line_end, "size=")
                var threads = max(_number_after(self.head, end, 0, line_end, "threads="), 1)
                if size < 256 or size % 256 != 0 or length != size * size * 8:
                    _ = _answer(fd, "400 Bad Request", "POST /blur?size=S&threads=N with S a multiple of 256 and S*S*8 bytes\n")
                    return
                if _contains(self.head, end, line_end, end, "\r\nexpect: 100-continue"):
                    if not _send_text(fd, "HTTP/1.1 100 Continue\r\n\r\n"):
                        return
                if not self._blur(fd, size, threads, length, end, have):
                    return
                have = 0
                continue
            else:
                _ = _answer(fd, "404 Not Found", "only POST /blur is served\n")
                return
            # A request with no body done: keep what followed its head.
            var rest = have - end
            for i in range(rest):
                self.head[unsafe_offset=i] = self.head[unsafe_offset=end + i]
            have = rest

    def _blur(self, fd: c_int, size: Int, threads: Int, length: Int, end: Int, have: Int) -> Bool:
        var src = unsafe_alloc[UInt16](size * size * 4, alignment=64)
        var dst = unsafe_alloc[UInt16](size * size * 4, alignment=64)
        var body = src.unsafe_bitcast[UInt8]()
        var got = min(have - end, length)
        for i in range(got):
            body[unsafe_offset=i] = self.head[unsafe_offset=end + i]
        var ok = True
        var r0 = perf_counter_ns()
        while got < length:
            var r = _recv_some(fd, body.unsafe_offset(got), length - got)
            if r <= 0:
                ok = False
                break
            got += r
        if ok:
            var t0 = perf_counter_ns()
            var recv_ms = Float64(t0 - r0) / 1e6
            blur(src, dst, size, self.weights, threads)
            var us = (perf_counter_ns() - t0) // 1000
            var frac = String(us % 1000)
            while frac.byte_length() < 3:
                frac = "0" + frac
            ok = _send_text(
                fd,
                String(
                    "HTTP/1.1 200 OK\r\n", CORS, "X-Kernel-Ms: ", us // 1000, ".", frac,
                    "\r\nContent-Type: application/octet-stream\r\nContent-Length: ", length, "\r\n\r\n",
                ),
            ) and _send_all(fd, dst.unsafe_bitcast[UInt8](), length)
            var s1 = perf_counter_ns()
            # One line a request on stderr: where the time went.
            print("blur size", size, "threads", threads, "receive ms", recv_ms, "kernel ms", Float64(us) / 1000,
                  "send ms", Float64(s1 - t0 - us * 1000) / 1e6, file=stderr)
        dst.unsafe_free()
        src.unsafe_free()
        return ok


def main():
    var port = 0
    var a = argv()
    try:
        if len(a) == 3 and String(a[1]) == "--port":
            port = Int(String(a[2]))
        elif len(a) != 1:
            raise Error("usage: host [--port P]")
    except e:
        print("host:", e, file=stderr)
        exit(2)
    var fd = external_call["socket", c_int](c_int(2), c_int(1), c_int(0))  # AF_INET, SOCK_STREAM
    var one = c_int(1)
    _ = external_call["setsockopt", c_int](fd, c_int(1), c_int(2), Pointer(to=one), c_int(4))  # SOL_SOCKET, SO_REUSEADDR
    # sockaddr_in: family, port (network order), 127.0.0.1, zero padding.
    var addr = unsafe_alloc[UInt8](16)
    for i in range(16):
        addr[unsafe_offset=i] = 0
    addr[unsafe_offset=0] = 2
    addr[unsafe_offset=2] = UInt8(port >> 8)
    addr[unsafe_offset=3] = UInt8(port & 0xFF)
    addr[unsafe_offset=4] = 127
    addr[unsafe_offset=7] = 1
    if external_call["bind", c_int](fd, addr, c_int(16)) != 0 or external_call["listen", c_int](fd, c_int(16)) != 0:
        print("host: could not listen on 127.0.0.1:", port, file=stderr)
        exit(1)
    var len16 = c_int(16)
    _ = external_call["getsockname", c_int](fd, addr, Pointer(to=len16))
    var bound = (Int(addr[unsafe_offset=2]) << 8) | Int(addr[unsafe_offset=3])
    addr.unsafe_free()
    print("listening on http://127.0.0.1:", bound, sep="", flush=True)
    var host = Host()
    while True:
        var c = external_call["accept", c_int](fd, Int(0), Int(0))
        if c < 0:
            continue
        # No Nagle: the head and the body go out as written.
        _ = external_call["setsockopt", c_int](c, c_int(6), c_int(1), Pointer(to=one), c_int(4))  # IPPROTO_TCP, TCP_NODELAY
        host.serve(c)
        _ = external_call["close", c_int](c)
