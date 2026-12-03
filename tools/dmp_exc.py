#!/usr/bin/env python3
"""Print the exception a minidump recorded, plus the module that raised it.

Why this exists: the image's own crash reporter writes a dump and a state log without the fault
address, and WER does not always record the run. Reading the dump is the only local way to learn
where the process stopped.

Usage:
    python tools/dmp_exc.py <file.dmp>

Reads only the file named on the command line; writes nothing. Dumps are never committed.
"""
import struct
import sys

STREAM_MODULE_LIST = 4
STREAM_EXCEPTION = 6
STREAM_THREAD_LIST = 3
STREAM_MEMORY_LIST = 5
STREAM_MEMORY64_LIST = 9
_MAX_FRAMES = 14


def memory_ranges(buf, streams):
    ranges = []
    for _size, rva in streams.get(STREAM_MEMORY_LIST, []):
        (count,) = struct.unpack_from("<I", buf, rva)
        for i in range(count):
            start, size, data_rva = struct.unpack_from("<QII", buf, rva + 4 + i * 16)
            ranges.append((start, size, data_rva))
    for _size, rva in streams.get(STREAM_MEMORY64_LIST, []):
        count, base_rva = struct.unpack_from("<QQ", buf, rva)
        cursor = base_rva
        for i in range(count):
            start, size = struct.unpack_from("<QQ", buf, rva + 16 + i * 16)
            ranges.append((start, size, cursor))
            cursor += size
    return ranges


def read_va(ranges, buf, va, length):
    for start, size, rva in ranges:
        if start <= va and va + length <= start + size:
            offset = rva + (va - start)
            return buf[offset:offset + length]
    return None


def scan_stack(ranges, buf, mods, rsp, depth=0x800):
    """Return addresses on the stack, in order: each a candidate frame."""
    raw = read_va(ranges, buf, rsp, depth)
    if not raw:
        return []
    hits = []
    for i in range(0, len(raw) - 8, 8):
        (value,) = struct.unpack_from("<Q", raw, i)
        for base, size, name in mods:
            if base <= value < base + size:
                hits.append((rsp + i, value, name, value - base))
                break
    return hits


def read_header(buf):
    if buf[:4] != b"MDMP":
        raise SystemExit("not a minidump (bad signature)")
    _sig, _ver, count, dir_rva = struct.unpack_from("<IIII", buf, 0)
    streams = {}
    for i in range(count):
        kind, size, rva = struct.unpack_from("<III", buf, dir_rva + i * 12)
        streams.setdefault(kind, []).append((size, rva))
    return streams


def read_string(buf, rva):
    (length,) = struct.unpack_from("<I", buf, rva)
    raw = buf[rva + 4: rva + 4 + length]
    return raw.decode("utf-16-le", "replace")


def modules(buf, streams):
    out = []
    for _size, rva in streams.get(STREAM_MODULE_LIST, []):
        (count,) = struct.unpack_from("<I", buf, rva)
        for i in range(count):
            base = rva + 4 + i * 108  # sizeof(MINIDUMP_MODULE) is 108 on x64 dumps
            base_of_image, size_of_image = struct.unpack_from("<QI", buf, base)
            (name_rva,) = struct.unpack_from("<I", buf, base + 20)
            name = read_string(buf, name_rva).replace("\\", "/").rsplit("/", 1)[-1]
            out.append((base_of_image, size_of_image, name))
    return out


def describe(address, mods, image_base):
    if image_base and address and image_base <= address < image_base + 0x4000000:
        return "IMG+0x%x" % (address - image_base)
    for base, size, name in mods:
        if base <= address < base + size:
            return "%s+0x%x" % (name, address - base)
    return "0x%x" % address if address else "0x0"


def main(argv):
    if len(argv) != 2:
        raise SystemExit(__doc__)
    with open(argv[1], "rb") as handle:
        buf = handle.read()
    streams = read_header(buf)
    mods = modules(buf, streams)
    image_base = None
    for base, _size, name in mods:
        if name.lower().endswith(".exe"):
            image_base = base
            break

    if STREAM_EXCEPTION not in streams:
        print("no exception stream in this dump")
        return 1
    _size, rva = streams[STREAM_EXCEPTION][0]
    thread_id = struct.unpack_from("<I", buf, rva)[0]
    code, flags, _rec, address, nparams = struct.unpack_from("<IIQQI", buf, rva + 8)
    params = struct.unpack_from("<15Q", buf, rva + 40)
    print("thread   %d" % thread_id)
    print("code     0x%08x" % code)
    print("flags    0x%08x" % flags)
    print("address  %s" % describe(address, mods, image_base))
    print("params   " + ", ".join("0x%x" % p for p in params[:nparams]))
    if code == 0xC0000005 and nparams >= 2:
        access, target = params[0], params[1]
        print("access   %s %s" % ("write" if access == 1 else "read", describe(target, mods, image_base)))

    # ThreadContext follows the 152-byte MINIDUMP_EXCEPTION, so it starts at rva+160.
    ctx_size, ctx_rva = struct.unpack_from("<II", buf, rva + 160)
    if ctx_size >= 0x100 and ctx_rva:
        names = ["Rax", "Rcx", "Rdx", "Rbx", "Rsp", "Rbp", "Rsi", "Rdi",
                 "R8", "R9", "R10", "R11", "R12", "R13", "R14", "R15", "Rip"]
        for index, name in enumerate(names):
            (value,) = struct.unpack_from("<Q", buf, ctx_rva + 0x78 + index * 8)
            print("%-8s 0x%x" % (name.lower(), value))

    # Stack scan: a dump is the only local way to see whose frame called into D3D12Core.
    ranges = memory_ranges(buf, streams)
    ctx = {}
    if ctx_size >= 0x100 and ctx_rva:
        names = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi"]
        for index, name in enumerate(names):
            (ctx[name],) = struct.unpack_from("<Q", buf, ctx_rva + 0x78 + index * 8)
    stack = scan_stack(ranges, buf, mods, ctx.get("rsp", 0)) if ctx.get("rsp") else []
    print("stack    %d candidate frame(s)" % len(stack))
    for slot, value, name, offset in stack[:_MAX_FRAMES]:
        print("  [rsp+0x%-4x] %s+0x%x" % (slot - ctx["rsp"], name, offset))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
