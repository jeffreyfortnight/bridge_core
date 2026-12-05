#!/usr/bin/env python3
"""pe_rva.py — print a raw byte window of a PE image at a given RVA.

Read-only helper: opens the image with "rb", maps RVA -> file offset through the section
table, prints hex and an optional `E8 rel32` call-candidate scan (same idea as
`proxy/crates/rtc-proxy/src/code_scan.rs`, which is a candidate generator, not a decoder).

Usage:
    python tools/pe_rva.py <image> <rva> [--len N] [--calls]

RVAs and file paths are local measurement inputs; nothing here is written to the image.
"""

from __future__ import annotations

import argparse
import struct
import sys


class Pe:
    def __init__(self, path: str) -> None:
        with open(path, "rb") as f:
            self.data = f.read()
        d = self.data
        if d[:2] != b"MZ":
            raise SystemExit("not a PE: no MZ signature")
        e_lfanew = struct.unpack_from("<I", d, 0x3C)[0]
        if d[e_lfanew : e_lfanew + 4] != b"PE\0\0":
            raise SystemExit("not a PE: no PE signature")
        coff = e_lfanew + 4
        self.machine, self.nsect = struct.unpack_from("<HH", d, coff)
        opt_size = struct.unpack_from("<H", d, coff + 16)[0]
        opt = coff + 20
        self.magic = struct.unpack_from("<H", d, opt)[0]
        if self.magic == 0x20B:
            self.image_base = struct.unpack_from("<Q", d, opt + 24)[0]
        elif self.magic == 0x10B:
            self.image_base = struct.unpack_from("<I", d, opt + 28)[0]
        else:
            raise SystemExit(f"unknown optional-header magic {self.magic:#x}")
        self.size_of_image = struct.unpack_from("<I", d, opt + 56)[0]
        sect = opt + opt_size
        self.sections = []
        for i in range(self.nsect):
            off = sect + 40 * i
            name = d[off : off + 8].rstrip(b"\0").decode("latin-1")
            vsize, va, rawsize, rawptr = struct.unpack_from("<IIII", d, off + 8)
            self.sections.append((name, va, vsize, rawptr, rawsize))

    def describe(self) -> str:
        rows = [f"image_base={self.image_base:#x} size_of_image={self.size_of_image:#x} sections={self.nsect}"]
        for name, va, vsize, rawptr, rawsize in self.sections:
            rows.append(f"  {name:<8} rva={va:#010x} vsize={vsize:#010x} raw={rawptr:#010x}+{rawsize:#010x}")
        return "\n".join(rows)

    def offset(self, rva: int) -> int | None:
        for _name, va, vsize, rawptr, rawsize in self.sections:
            if va <= rva < va + max(vsize, rawsize):
                return rawptr + (rva - va)
        return None

    def read(self, rva: int, n: int) -> bytes:
        off = self.offset(rva)
        if off is None:
            raise SystemExit(f"rva {rva:#x} is not inside any section")
        return self.data[off : off + n]

    def function_range(self, rva: int):
        """Enclosing [Begin,End) RVA via .pdata (exception directory), PE32+ only."""
        if self.magic != 0x20B:
            return None
        d = self.data
        opt = struct.unpack_from("<I", d, 0x3C)[0] + 4 + 20
        exc_rva, exc_size = struct.unpack_from("<II", d, opt + 112 + 3 * 8)
        if exc_rva == 0:
            return None
        off = self.offset(exc_rva)
        if off is None:
            return None
        n = exc_size // 12
        lo, hi = 0, n
        while lo < hi:
            mid = (lo + hi) // 2
            begin, end, _ = struct.unpack_from("<III", d, off + mid * 12)
            if rva < begin:
                hi = mid
            elif rva >= end:
                lo = mid + 1
            else:
                return begin, end
        return None


def hexdump(rva: int, buf: bytes) -> str:
    out = []
    for i in range(0, len(buf), 16):
        chunk = buf[i : i + 16]
        hx = " ".join(f"{b:02x}" for b in chunk)
        txt = "".join(chr(b) if 32 <= b < 127 else "." for b in chunk)
        out.append(f"{rva + i:010x}  {hx:<47}  |{txt}|")
    return "\n".join(out)


def calls(rva: int, buf: bytes) -> str:
    rows = []
    for i in range(0, max(0, len(buf) - 4)):
        if buf[i] == 0xE8:
            rel = struct.unpack_from("<i", buf, i + 1)[0]
            target = rva + i + 5 + rel
            rows.append(f"  call at {rva + i:#x} -> {target:#x} (rel {rel:+#x})")
    return "\n".join(rows) if rows else "  (no E8 candidates)"


# ModRM values whose second operand is RIP-relative ([rip+disp32]) with mod=00, rm=101.
RIP_MODRM = (0x05, 0x0D, 0x15, 0x1D, 0x25, 0x2D, 0x35, 0x3D)


def xrefs(pe: "Pe", target: int) -> str:
    """All RIP-relative operand references to `target` (RVA).

    Encoding is `[REX] opcode ModRM(rm=101, mod=00) disp32`, so `next_ip == modrm_pos + 5`
    whether or not a REX prefix is present; only `disp32 == target - next_ip` is required.
    The list is a candidate set: it can miss references whose displacement is not the literal
    target (e.g. through another base register).
    """
    rows = []
    for name, va, vsize, rawptr, rawsize in pe.sections:
        if name.strip() not in (".text", ".rdata"):
            continue
        blob = pe.data[rawptr : rawptr + max(vsize, rawsize)]
        for m in RIP_MODRM:
            pos = blob.find(bytes([m]))
            while pos != -1:
                if pos + 5 <= len(blob) and pos >= 2:
                    disp = struct.unpack_from("<i", blob, pos + 1)[0]
                    if va + pos + 5 + disp == target:
                        rex = blob[pos - 2]
                        op = blob[pos - 1]
                        if 0x40 <= rex <= 0x4F:
                            insn_rva, rex_txt = va + pos - 2, f"{rex:02x}"
                        else:
                            insn_rva, rex_txt = va + pos - 1, "--"
                        kind = {0x8B: "load", 0x89: "store", 0x8D: "lea", 0x03: "add", 0x2B: "sub",
                                0x39: "cmp", 0x3B: "cmp", 0x85: "test", 0xC7: "mov-imm",
                                0xC6: "mov-imm8", 0xF6: "test8", 0xF7: "test32", 0x0F: "multi"}.get(
                            op, f"op{op:02x}")
                        rows.append(f"  {kind:<9} at {insn_rva:#x} ({name.strip()} rex={rex_txt} modrm={m:02x})")
                pos = blob.find(bytes([m]), pos + 1)
    rows.sort(key=lambda r: int(r.split(" at ")[1].split(" ")[0], 16))
    return f"RIP-relative references to {target:#x}: {len(rows)}\n" + ("\n".join(rows) if rows else "  (none)")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("image")
    ap.add_argument("rva", type=lambda s: int(s, 0))
    ap.add_argument("--len", type=lambda s: int(s, 0), default=0x60)
    ap.add_argument("--calls", action="store_true")
    ap.add_argument("--sections", action="store_true")
    ap.add_argument("--xref", action="store_true", help="scan .text for RIP-relative operands to this RVA")
    ap.add_argument("--func", action="store_true", help="resolve enclosing function via .pdata and dump it")
    a = ap.parse_args(argv)

    pe = Pe(a.image)
    if a.sections:
        print(pe.describe())
    if a.xref:
        print(xrefs(pe, a.rva))
        return 0
    if a.func:
        fr = pe.function_range(a.rva)
        if fr is None:
            print(f"no .pdata function contains rva {a.rva:#x}")
            return 1
        begin, end = fr
        print(f"function [{begin:#x}, {end:#x}) size={end-begin:#x} contains {a.rva:#x}")
        buf = pe.read(begin, end - begin)
        print(hexdump(begin, buf))
        print("E8 candidates (verify boundaries):")
        print(calls(begin, buf))
        return 0
    buf = pe.read(a.rva, a.len)
    print(hexdump(a.rva, buf))
    if a.calls:
        print("E8 candidates (candidate generator, verify boundaries):")
        print(calls(a.rva, buf))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
