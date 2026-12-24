#!/usr/bin/env python3
"""Generate arm64e Mach-O stub dylibs from user-supplied Apple iOS SDK .tbd files."""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
from pathlib import Path

DATA_RE = re.compile(
    r"^(__ZTI|__ZTV|___stack_chk_guard|___std(in|out|err)p|_environ|_mach_task_self_|___progname"
    r"|_optarg|_optind|_opterr|_optopt|_suboptarg|__DefaultRuneLocale|__CurrentRuneLocale"
    r"|_tzname|_timezone|_daylight|_sys_errlist|_sys_nerr|_sys_siglist|_sys_signame"
    r"|___crashreporter_info__|__dispatch_main_q|__dispatch_queue_attr_|__dispatch_source_type_"
    r"|__NSConcreteGlobalBlock|__NSConcreteStackBlock"
    r"|_OBJC_CLASS_\$_|_OBJC_METACLASS_\$_|_OBJC_IVAR_\$_|_OBJC_EHTYPE_\$_"
    r"|___CFConstantStringClassReference|_objc_empty_cache|_objc_empty_vtable"
    r"|_kCF|_kIOSurface|_kCI|_kCG|_kIOMainPortDefault|_kIOMasterPortDefault)"
    r"|.*(ErrorDomain|Exception|Notification|Key)$"
)


def parse_tbd_symbols(tbd_paths: list[Path], extra_objc_classes: tuple[str, ...] = ()) -> list[str]:
    try:
        import yaml
    except ModuleNotFoundError as exc:
        raise SystemExit("ERROR: PyYAML is required to parse Apple .tbd files (install python3-yaml / pyyaml).") from exc
    syms: set[str] = set()
    for p in tbd_paths:
        txt = re.sub(r"!tapi-tbd\S*", "", p.read_text(encoding="utf-8"))
        for doc in yaml.safe_load_all(txt):
            if not isinstance(doc, dict):
                continue
            for sec in ("exports", "reexports"):
                for exp in doc.get(sec, []) or []:
                    targets = exp.get("targets", []) or []
                    if not any(t in targets for t in ("arm64e-ios", "arm64-ios")):
                        continue
                    for key in ("symbols", "weak-symbols", "thread-local-symbols"):
                        for s in exp.get(key, []) or []:
                            if isinstance(s, str) and not s.startswith("$ld$"):
                                syms.add(s)
                    for cls in exp.get("objc-classes", []) or []:
                        if isinstance(cls, str) and cls:
                            syms.add(f"_OBJC_CLASS_$_{cls}")
                            syms.add(f"_OBJC_METACLASS_$_{cls}")
                    for eh in exp.get("objc-eh-types", []) or []:
                        if isinstance(eh, str) and eh:
                            syms.add(f"_OBJC_EHTYPE_$_{eh}")
                    for iv in exp.get("objc-ivars", []) or []:
                        if isinstance(iv, str) and iv:
                            syms.add(f"_OBJC_IVAR_$_{iv}")
    for cls in extra_objc_classes:
        syms.add(f"_OBJC_CLASS_$_{cls}")
        syms.add(f"_OBJC_METACLASS_$_{cls}")
    return sorted(syms)


def asm_escape(sym: str) -> str:
    if re.fullmatch(r"[A-Za-z0-9_$.]+", sym) and not ("$" in sym or "." in sym):
        return sym
    escaped = sym.replace("\\", "\\\\").replace('"', '\\"')
    return f'"{escaped}"'


def build_stub_dylib(
    work: Path,
    clang: str,
    ld: str,
    name: str,
    install_name: str,
    out_path: Path,
    syms: list[str],
    extra_ld: list[str],
) -> None:
    asm_path = work / f"{name}.s"
    obj_path = work / f"{name}.o"
    lines: list[str] = []
    for s in syms:
        q = asm_escape(s)
        if DATA_RE.match(s):
            lines += [".data", ".p2align 3", f".globl {q}", f"{q}:", "  .quad 0"]
        else:
            lines += [".text", ".p2align 2", f".globl {q}", f"{q}:", "  ret"]
    asm_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    subprocess.run(
        [clang, "-target", "arm64e-apple-ios26.0", "-c", str(asm_path), "-o", str(obj_path)],
        check=True,
    )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            ld,
            "-dylib",
            "-arch",
            "arm64e",
            "-platform_version",
            "ios",
            "26.0",
            "26.0",
            "-install_name",
            install_name,
            *extra_ld,
            str(obj_path),
            "-o",
            str(out_path),
        ],
        check=True,
    )


def parse_args() -> argparse.Namespace:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--sdk",
        type=Path,
        default=Path(os.environ["NX789J_SDK"]) if os.environ.get("NX789J_SDK") else None,
        help="Path to Apple iPhoneOS SDK (or env NX789J_SDK)",
    )
    ap.add_argument(
        "--sysroot",
        type=Path,
        default=Path(os.environ["NX789J_SYSROOT"]) if os.environ.get("NX789J_SYSROOT") else None,
        help="Output syslibroot directory (or env NX789J_SYSROOT)",
    )
    ap.add_argument(
        "--work",
        type=Path,
        default=Path(os.environ.get("NX789J_WORK", "/tmp/nm-stub-gen")),
        help="Scratch directory for stub assembly/objects (or env NX789J_WORK)",
    )
    ap.add_argument(
        "--clang",
        default=os.environ.get("NX789J_CLANG", "/opt/unixnu-linux/llvm/bin/clang"),
        help="Path to clang (or env NX789J_CLANG)",
    )
    ap.add_argument(
        "--ld",
        default=os.environ.get("NX789J_LD", "/opt/unixnu-linux/CommandLineTools/usr/bin/ld"),
        help="Path to Darwin ld64 (or env NX789J_LD)",
    )
    return ap.parse_args()


def main() -> int:
    args = parse_args()
    if args.sdk is None or args.sysroot is None:
        raise SystemExit("ERROR: Provide --sdk and --sysroot (or set NX789J_SDK and NX789J_SYSROOT).")
    sdk: Path = args.sdk.resolve()
    sysroot: Path = args.sysroot.resolve()
    work: Path = args.work.resolve()
    clang: str = args.clang
    ld: str = args.ld

    if not (sdk / "usr/lib/libSystem.B.tbd").is_file():
        raise SystemExit(f"ERROR: Invalid iPhoneOS SDK (missing usr/lib/libSystem.B.tbd): {sdk}")
    work.mkdir(parents=True, exist_ok=True)

    stubbed_fws = {
        "IOKit": (),
        "CoreFoundation": (),
        "Foundation": (),
        "Metal": ("MTLFunctionReflection", "MTLResidencySetDescriptor"),
        "IOSurface": (),
        "CoreGraphics": (),
        "CoreImage": (),
    }
    sys_dir = sysroot / "System"
    if sys_dir.is_symlink():
        sys_dir.unlink()
    fw_dir = sys_dir / "Library" / "Frameworks"
    fw_dir.mkdir(parents=True, exist_ok=True)
    for item in (sdk / "System/Library/Frameworks").iterdir():
        fw_base = item.stem if item.name.endswith(".framework") else item.name
        dst = fw_dir / item.name
        if fw_base in stubbed_fws:
            if dst.is_symlink():
                dst.unlink()
            elif dst.exists():
                shutil.rmtree(dst)
            continue
        if dst.exists() or dst.is_symlink():
            if dst.is_dir() and not dst.is_symlink():
                shutil.rmtree(dst)
            else:
                dst.unlink()
        dst.symlink_to(item)

    lib_sys_syms = parse_tbd_symbols([sdk / "usr/lib/libSystem.B.tbd"])
    if "_dyld_stub_binder" not in lib_sys_syms:
        lib_sys_syms.append("_dyld_stub_binder")
        lib_sys_syms.sort()
    kernel_dylib = sysroot / "usr/lib/system/libsystem_kernel.dylib"
    build_stub_dylib(
        work,
        clang,
        ld,
        "libsystem_kernel",
        "/usr/lib/system/libsystem_kernel.dylib",
        kernel_dylib,
        lib_sys_syms,
        ["-umbrella", "System"],
    )

    anchor_s = work / "anchor.s"
    anchor_o = work / "anchor.o"
    anchor_s.write_text(".text\n.p2align 2\n.globl __libsystem_anchor\n__libsystem_anchor:\n  ret\n", encoding="utf-8")
    subprocess.run([clang, "-target", "arm64e-apple-ios26.0", "-c", str(anchor_s), "-o", str(anchor_o)], check=True)
    libsys_b = sysroot / "usr/lib/libSystem.B.dylib"
    subprocess.run(
        [
            ld,
            "-dylib",
            "-arch",
            "arm64e",
            "-platform_version",
            "ios",
            "26.0",
            "26.0",
            "-syslibroot",
            str(sysroot),
            "-install_name",
            "/usr/lib/libSystem.B.dylib",
            "-reexport_library",
            str(kernel_dylib),
            str(anchor_o),
            "-o",
            str(libsys_b),
        ],
        check=True,
    )
    libsys_link = sysroot / "usr/lib/libSystem.dylib"
    if libsys_link.exists() or libsys_link.is_symlink():
        libsys_link.unlink()
    libsys_link.symlink_to("libSystem.B.dylib")

    sys_flags = ["-syslibroot", str(sysroot), f"-L{sysroot / 'usr/lib'}", "-lSystem"]

    libcxx_syms = parse_tbd_symbols([sdk / "usr/lib/libc++.1.tbd", sdk / "usr/lib/libc++abi.tbd"])
    build_stub_dylib(work, clang, ld, "libcxx", "/usr/lib/libc++.1.dylib", sysroot / "usr/lib/libc++.1.dylib", libcxx_syms, sys_flags)
    for alias in ("libc++.dylib", "libc++abi.dylib"):
        p = sysroot / "usr/lib" / alias
        if p.exists() or p.is_symlink():
            p.unlink()
        p.symlink_to("libc++.1.dylib")

    libz_syms = parse_tbd_symbols([sdk / "usr/lib/libz.1.tbd"])
    build_stub_dylib(work, clang, ld, "libz", "/usr/lib/libz.1.dylib", sysroot / "usr/lib/libz.1.dylib", libz_syms, sys_flags)
    libz_link = sysroot / "usr/lib/libz.dylib"
    if libz_link.exists() or libz_link.is_symlink():
        libz_link.unlink()
    libz_link.symlink_to("libz.1.dylib")

    libobjc_syms = parse_tbd_symbols([sdk / "usr/lib/libobjc.A.tbd"])
    build_stub_dylib(work, clang, ld, "libobjc", "/usr/lib/libobjc.A.dylib", sysroot / "usr/lib/libobjc.A.dylib", libobjc_syms, sys_flags)
    libobjc_link = sysroot / "usr/lib/libobjc.dylib"
    if libobjc_link.exists() or libobjc_link.is_symlink():
        libobjc_link.unlink()
    libobjc_link.symlink_to("libobjc.A.dylib")

    counts: dict[str, int] = {}
    for fw_name, extra_classes in stubbed_fws.items():
        sdk_fw = sdk / f"System/Library/Frameworks/{fw_name}.framework"
        tbd_path = sdk_fw / f"{fw_name}.tbd"
        fw_syms = parse_tbd_symbols([tbd_path], extra_objc_classes=extra_classes)
        counts[fw_name] = len(fw_syms)
        local_fw = fw_dir / f"{fw_name}.framework"
        local_fw.mkdir(parents=True, exist_ok=True)
        if fw_name == "IOKit":
            install_name = "/System/Library/Frameworks/IOKit.framework/Versions/A/IOKit"
            fw_bin = local_fw / "Versions/A/IOKit"
            build_stub_dylib(work, clang, ld, "iokit", install_name, fw_bin, fw_syms, sys_flags)
            link_map = [("IOKit", "Versions/A/IOKit")]
        else:
            install_name = f"/System/Library/Frameworks/{fw_name}.framework/{fw_name}"
            fw_bin = local_fw / fw_name
            build_stub_dylib(work, clang, ld, fw_name.lower(), install_name, fw_bin, fw_syms, sys_flags)
            link_map = []
        for sub in ("Headers", "Modules"):
            src_sub = sdk_fw / sub
            if src_sub.exists():
                link_map.append((sub, str(src_sub)))
        for rel_link, target in link_map:
            lp = local_fw / rel_link
            if lp.exists() or lp.is_symlink():
                if lp.is_dir() and not lp.is_symlink():
                    shutil.rmtree(lp)
                else:
                    lp.unlink()
            lp.symlink_to(target)

    print(
        f"SYSLIBROOT_STUBS_OK libSystem={len(lib_sys_syms)} libcxx={len(libcxx_syms)} libz={len(libz_syms)} "
        f"libobjc={len(libobjc_syms)} " + " ".join(f"{k}={v}" for k, v in counts.items())
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
