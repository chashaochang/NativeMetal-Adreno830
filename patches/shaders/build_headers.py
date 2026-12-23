#!/usr/bin/env python3
"""Regenerate the two A830 shader headers from stage3 IR, without writing to NativeMetal."""
import argparse
import hashlib
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
# The logical source_filename in each IR module is part of LLVM bitcode.
# It preserves the original build identity without using shared temp files.
SHADERS = (
    ("rotate_surface", "RotateSurface", ("rotate_surface",),
     "7c70b98accd27351eaed2bbd9530284706a6bce577592dedaf3a87d6f67bd220"),
    ("ycbcr_convert", "YcbcrConvert", ("ycbcr8_to_rgba8", "ycbcr10_to_rgba16f"),
     "812e517d878176665aa5ad1c7fcb99e586dc507b27569e44e477288d8d0674a1"),
)


def put_tag(rec: bytearray, tag: bytes, data: bytes):
    rec += tag
    rec += len(data).to_bytes(2, "little")
    rec += data


def build_mtlb(entries):
    bc_sec = bytearray()
    fn_recs = bytearray()
    for name, ftype, bc in entries:
        rel_off = len(bc_sec)
        mod_sz = len(bc)
        bc_sec += bc
        rec = bytearray(4)
        put_tag(rec, b"NAME", name.encode("utf-8") + b"\x00")
        put_tag(rec, b"TYPE", bytes([ftype]))
        put_tag(rec, b"HASH", hashlib.sha256(bc).digest())
        offt = bytearray(24)
        offt[16:24] = rel_off.to_bytes(8, "little")
        put_tag(rec, b"OFFT", bytes(offt))
        put_tag(rec, b"MDSZ", mod_sz.to_bytes(8, "little"))
        vers = (
            (2).to_bytes(2, "little")
            + (8).to_bytes(2, "little")
            + (3).to_bytes(2, "little")
            + (0).to_bytes(2, "little")
        )
        put_tag(rec, b"VERS", vers)
        rec += b"ENDT"
        rec[0:4] = len(rec).to_bytes(4, "little")
        fn_recs += rec

    fn_sec_off = 88
    fn_sec_len = len(fn_recs)
    bc_sec_off = fn_sec_off + 4 + fn_sec_len
    bc_sec_len = len(bc_sec)
    total_size = bc_sec_off + bc_sec_len

    out = bytearray()
    out += b"MTLB"
    out += (1).to_bytes(2, "little")
    out += (2).to_bytes(2, "little")
    out += (8).to_bytes(2, "little")
    out += bytes([0, 1])
    out += (15).to_bytes(2, "little") + (0).to_bytes(2, "little")
    out += total_size.to_bytes(8, "little")
    out += fn_sec_off.to_bytes(8, "little") + fn_sec_len.to_bytes(8, "little")
    out += bc_sec_off.to_bytes(8, "little") + (0).to_bytes(8, "little")
    out += bc_sec_off.to_bytes(8, "little") + (0).to_bytes(8, "little")
    out += bc_sec_off.to_bytes(8, "little") + bc_sec_len.to_bytes(8, "little")
    out += len(entries).to_bytes(4, "little")
    out += fn_recs
    out += bc_sec
    return bytes(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory")
    parser.add_argument("--llvm-as", default="llvm-as")
    args = parser.parse_args()
    generated = {}
    for stem, symbol, kernels, expected in SHADERS:
        entries = []
        for kernel in kernels:
            bitcode = subprocess.check_output([args.llvm_as, str(HERE / f"{kernel}.ll"), "-o", "-"])
            entries.append((kernel, 2, bitcode))
        blob = build_mtlb(entries)
        lines = ["#pragma once", "#include <cstddef>", "#include <cstdint>", "",
                 f"static const uint8_t kNm{symbol}Mtlb[{len(blob)}] = {{"]
        for offset in range(0, len(blob), 16):
            lines.append("    " + ", ".join(f"0x{b:02x}" for b in blob[offset:offset + 16]) + ",")
        data = ("\n".join(lines) + "\n};\n").encode()
        digest = hashlib.sha256(data).hexdigest()
        if digest != expected:
            raise SystemExit(f"{stem}: expected {expected}, got {digest}. Check llvm-as 17.0.6.")
        generated[f"nm_{stem}_mtlb.h"] = data
    args.output.mkdir(parents=True, exist_ok=False)
    for name, data in generated.items():
        (args.output / name).write_bytes(data)
        print(f"{name}: {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
