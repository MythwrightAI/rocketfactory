"""The trial's command line, as BRIEF.md gives it.

    run <composite|blur|colour|colour-lut|path> --size S --threads N [--reps R] [--out FILE] [--scene FILE]

Makes the kernel's inputs, runs it R times timing only the kernel, prints one
JSON line a run, and writes the last run's output as raw RGBA16.
"""

from std.memory.alloc import unsafe_alloc
from std.sys import argv, exit, stderr
from std.time import perf_counter_ns

from rocket.common import U16Ptr
from rocket.common import make_test_image, touch
from rocket.colour import colour, colour_lut, colour_tables, build_lut, LIN_N, ENC_N, N3
from rocket.composite import Document, composite, untile_rows, TILE
from rocket.path import Scene, path_fill
from rocket.blur import blur, blur_weights, TAPS


struct Args:
    var kernel: String
    var size: Int
    var threads: Int
    var reps: Int
    var out: String
    var scene: String

    def __init__(out self) raises:
        var a = argv()
        if len(a) < 2:
            raise Error("usage: run <composite|blur|colour|colour-lut|path> --size S --threads N [--reps R] [--out FILE] [--scene FILE]")
        self.kernel = String(a[1])
        self.size = 8192
        self.threads = 1
        self.reps = 1
        self.out = String("")
        self.scene = String("")
        var i = 2
        while i + 1 < len(a):
            var k = String(a[i])
            var v = String(a[i + 1])
            if k == "--size":
                self.size = Int(v)
            elif k == "--threads":
                self.threads = Int(v)
            elif k == "--reps":
                self.reps = Int(v)
            elif k == "--out":
                self.out = v
            elif k == "--scene":
                self.scene = v
            else:
                raise Error("unknown option " + k)
            i += 2
        if self.size < 256 or self.size % 256 != 0:
            raise Error("the size must be a multiple of 256")
        if self.threads < 1 or self.reps < 1:
            raise Error("--threads and --reps must be at least 1")


def report(args: Args, rep: Int, ns: Int):
    var us = ns // 1000
    var frac = String(us % 1000)
    while frac.byte_length() < 3:
        frac = "0" + frac
    print(
        '{"lang":"mojo","kernel":"', args.kernel, '","size":', args.size, ',"threads":', args.threads,
        ',"rep":', rep, ',"ms":', us // 1000, ".", frac, "}", sep="",
    )


def write_raw(path: String, img: U16Ptr, values: Int) raises:
    var f = open(path, "w")
    f.write_all(Span(unsafe_ptr=img.unsafe_bitcast[UInt8](), length=values * 2))
    f.close()


def run_composite(args: Args) raises:
    var s = args.size
    var doc = Document(s, args.threads)
    var out = unsafe_alloc[UInt16](s * s * 4, alignment=64)
    touch(out, s * s * 4, args.threads)
    for rep in range(args.reps):
        var t0 = perf_counter_ns()
        composite(doc, out, args.threads)
        report(args, rep, perf_counter_ns() - t0)
    _ = doc^
    if args.out != "":
        # Untiled a band of tile rows at a time, so the row-major image is never whole in memory.
        var rows = unsafe_alloc[UInt16](TILE * s * 4, alignment=64)
        var f = open(args.out, "w")
        for band in range(s // TILE):
            untile_rows(out, s, band, rows)
            f.write_all(Span(unsafe_ptr=rows.unsafe_bitcast[UInt8](), length=TILE * s * 4 * 2))
        f.close()
        rows.unsafe_free()
    out.unsafe_free()


def run_blur(args: Args) raises:
    var s = args.size
    var src = unsafe_alloc[UInt16](s * s * 4, alignment=64)
    var dst = unsafe_alloc[UInt16](s * s * 4, alignment=64)
    var weights = unsafe_alloc[Float32](TAPS)
    make_test_image(src, s, args.threads)
    touch(dst, s * s * 4, args.threads)
    blur_weights(weights)
    for rep in range(args.reps):
        var t0 = perf_counter_ns()
        blur(src, dst, s, weights, args.threads)
        report(args, rep, perf_counter_ns() - t0)
    if args.out != "":
        write_raw(args.out, dst, s * s * 4)
    weights.unsafe_free()
    dst.unsafe_free()
    src.unsafe_free()


def run_colour(args: Args, use_lut: Bool) raises:
    var s = args.size
    var src = unsafe_alloc[UInt16](s * s * 4, alignment=64)
    var dst = unsafe_alloc[UInt16](s * s * 4, alignment=64)
    var lin_table = unsafe_alloc[Float32](LIN_N, alignment=64)
    var enc_table = unsafe_alloc[Float32](ENC_N + 1, alignment=64)
    var lut = unsafe_alloc[Float32](N3 * N3 * N3 * 3, alignment=64)
    make_test_image(src, s, args.threads)
    touch(dst, s * s * 4, args.threads)
    if use_lut:
        build_lut(lut)
    else:
        colour_tables(lin_table, enc_table)
    for rep in range(args.reps):
        var t0 = perf_counter_ns()
        if use_lut:
            colour_lut(src, dst, s, lut, args.threads)
        else:
            colour(src, dst, s, lin_table, enc_table, args.threads)
        report(args, rep, perf_counter_ns() - t0)
    if args.out != "":
        write_raw(args.out, dst, s * s * 4)
    lut.unsafe_free()
    enc_table.unsafe_free()
    lin_table.unsafe_free()
    dst.unsafe_free()
    src.unsafe_free()


def run_path(args: Args) raises:
    var s = args.size
    if args.scene == "":
        raise Error("--scene is needed")
    var scene = Scene(args.scene)
    if scene.size != s:
        raise Error("the scene was made for another size")
    var dst = unsafe_alloc[UInt16](s * s * 4, alignment=64)
    touch(dst, s * s * 4, args.threads)
    for rep in range(args.reps):
        var t0 = perf_counter_ns()
        path_fill(scene, dst, args.threads)
        report(args, rep, perf_counter_ns() - t0)
    if args.out != "":
        write_raw(args.out, dst, s * s * 4)
    dst.unsafe_free()


def main():
    try:
        var args = Args()
        if args.kernel == "composite":
            run_composite(args)
        elif args.kernel == "blur":
            run_blur(args)
        elif args.kernel == "colour":
            run_colour(args, False)
        elif args.kernel == "colour-lut":
            run_colour(args, True)
        elif args.kernel == "path":
            run_path(args)
        else:
            raise Error("unknown or not yet written kernel " + args.kernel)
    except e:
        print("run:", e, file=stderr)
        exit(2)
