"""Reproduce the offline notice catalog from Cargo.lock and cached .crate archives."""

import argparse
import hashlib
import json
import re
import subprocess
import tarfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SOURCES = ROOT / "tools/notice_sources"
CATALOG = ROOT / "desktop/THIRD_PARTY_NOTICES.txt"
CHECKSUM = CATALOG.with_suffix(".sha256")
TARGETS = {
    "Windows": "x86_64-pc-windows-msvc",
    "Linux": "x86_64-unknown-linux-gnu",
    "macOS": "aarch64-apple-darwin",
}
INPUTS = ["Cargo.lock", "Cargo.toml", "core/Cargo.toml", "desktop/Cargo.toml"]
NOTICE = re.compile(
    r"^(?:licen[cs]es?|unlicense|copying|copyright|notices?|authors|third[._ -]?party(?:notices?)?)\b",
    re.I,
)
LICENSE = re.compile(r"^(?:licen[cs]es?|unlicense|copying)\b", re.I)
# SHA-256 covers the complete opening comment, including /* and */.
SOURCE_HEADERS = {
    "image": ("0.25.10", "src/codecs/jpeg/transform.rs",
              "bef8f808cf8583849854000167ff203e47e2e6373478881a48cd7f54fbc9fc7e"),
    "futures-channel": ("0.3.34", "src/mpsc/queue.rs",
                        "9aa540d518486b915a8d422db43288c62ccb11758672d7e97de4b619d3237917"),
}
HEADER_PATHS = {path for _, path, _ in SOURCE_HEADERS.values()}
# Copyright records from name ID 0 in the shipped TTFs. The icon font has
# no such record. Its copyright is in the accompanying MIT notice.
FONTS = {
    "Ubuntu-Light.ttf": ("UFL.txt", "Copyright 2011 Canonical Ltd.  Licensed under the Ubuntu Font Licence 1.0"),
    "NotoEmoji-Regular.ttf": ("OFL.txt", "Copyright 2013 Google Inc. All Rights Reserved."),
    "Hack-Regular.ttf": ("Hack-Regular.txt", "Copyright (c) 2018 Source Foundry Authors / Copyright (c) 2003 by Bitstream, Inc. All Rights Reserved."),
    "emoji-icon-font.ttf": ("emoji-icon-font-mit-license.txt", ""),
}


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, encoding="utf-8")


def tree(target, edges):
    output = cargo("tree", "--locked", "--offline", "-p", "luxogit", "--target", target,
                   "--edges", edges, "--prefix", "none", "--format", "{p}")
    return {tuple(line.split()[:2]) for line in output.splitlines() if line}


def normalize(text):
    return "\n".join(line.rstrip() for line in text.splitlines()).strip()


def is_notice(name):
    return ((NOTICE.match(Path(name).name) and not name.endswith(".rs"))
            or "/LICENSES/" in name or name == "res/unifont-license.txt")


def archive_files(root, checksum):
    archive = root.parents[2] / "cache" / root.parent.name / (root.name + ".crate")
    if hashlib.sha256(archive.read_bytes()).hexdigest() != checksum:
        raise ValueError(f"{archive.name} does not match Cargo.lock")
    files = {}
    with tarfile.open(archive, "r:gz") as crate:
        for item in crate:
            if not item.isfile():
                continue
            name = item.name.removeprefix(root.name + "/")
            if (name in {"Cargo.toml", ".cargo_vcs_info.json"}
                    or name in HEADER_PATHS
                    or is_notice(name)
                    or name.startswith("fonts/")
                    or (name.endswith(".xml") and root.name.startswith(("wayland-", "khronos_api-")))):
                files[name] = crate.extractfile(item).read()
    return files


def font_notices(files):
    if {name[6:] for name in files if name.endswith((".ttf", ".otf", ".ttc", ".woff", ".woff2"))} != set(FONTS):
        raise ValueError("Review the default font inventory")
    for font, (name, copyright_line) in FONTS.items():
        if copyright_line and copyright_line.encode("utf-16-be") not in files["fonts/" + font]:
            raise ValueError(f"Review the copyright record in {font}")
        source = "fonts/" + name
        if not files.get(source, b"").strip():
            raise ValueError(f"Missing font notice {source}")
        yield f"{font} ({source})", copyright_line + "\n" + files[source].decode()


def originals(package, files, upstream):
    for name in sorted(files):
        if name.startswith(("examples/", "tests/", "fonts/")):
            continue
        if is_notice(name):
            yield name, files[name].decode("utf-8-sig")
        # Generated Linux protocol and OpenGL bindings can carry their own notices.
        if name.endswith(".xml"):
            # EGL uses XML comments instead of the elements used by GL and Wayland.
            blocks = re.findall(rb"<(?:copyright|comment)>(.*?)</(?:copyright|comment)>",
                                files[name], re.S)
            blocks.extend(re.findall(rb"<!--(.*?)-->", files[name], re.S))
            for block in blocks:
                if b"copyright" in block.lower():
                    yield name, block.decode()
    source = json.loads(files.get(".cargo_vcs_info.json", b"{}")).get("git", {}).get("sha1")
    for url, filename in upstream.get(source, []):
        yield url, (SOURCES / filename).read_text("utf-8")
    name = package["name"]
    if name in SOURCE_HEADERS:
        version, path, expected = SOURCE_HEADERS[name]
        body, end, _ = files.get(path, b"").partition(b"*/")
        header = body + end
        if package["version"] != version or hashlib.sha256(header).hexdigest() != expected:
            raise ValueError(f"Review the source notice in {name} {package['version']}/{path}")
        yield path, header.decode()
    if name == "epaint_default_fonts":
        if package["version"] != "0.33.3":
            raise ValueError("Recheck default font licenses for the new version")
        yield from font_notices(files)
    # These archives declare terms without the full text. Supply the generic
    # terms separately. Do not infer a copyright holder from manifest authors.
    if name in {"r-efi", "winapi-x86_64-pc-windows-gnu", "winapi-i686-pc-windows-gnu"}:
        yield "Supplemental Apache-2.0 text", (SOURCES / "ndk-LICENSE-APACHE.txt").read_text("utf-8")
    if name == "dispatch" or any(file == "objc2-LICENSE.md.txt" for _, file in upstream.get(source, [])):
        yield "Supplemental MIT terms", (SOURCES / "ndk-LICENSE-MIT.txt").read_text("utf-8")
    if name == "hexf-parse":
        yield "Supplemental CC0-1.0 text", (SOURCES / "CC0-1.0.txt").read_text("utf-8")


def catalog():
    platforms = {name: (tree(triple, "normal,no-proc-macro"), tree(triple, "normal,build"))
                 for name, triple in TARGETS.items()}
    locked = tomllib.loads((ROOT / "Cargo.lock").read_text("utf-8"))["package"]
    missing = SOURCE_HEADERS.keys() - {p["name"] for p in locked if "source" in p}
    if missing:
        raise ValueError(f"Review source notices for removed packages: {sorted(missing)}")
    metadata = json.loads(cargo("metadata", "--locked", "--offline", "--format-version=1"))
    roots = {(p["name"], p["version"]): Path(p["manifest_path"]).parent
             for p in metadata["packages"] if p["source"]}
    upstream = json.loads((SOURCES / "upstream.json").read_text("utf-8"))
    lines = [
        "LuXoGit third-party notices",
        "",
        "This catalog covers all registry versions in Cargo.lock. Each entry identifies",
        "normal dependencies, build tools or procedural macros, and other locked packages.",
        "A dependency graph does not establish which code survived linking.",
        "License expressions are the upstream declarations. Shared notice texts follow",
        "the index. Find a bracketed identifier to read the corresponding full text.",
        "",
        "This software is based in part on the work of the Independent JPEG Group.",
        "",
        "Bundled fonts from epaint_default_fonts 0.33.3",
        *[f"  {font} — {name}" for font, (name, _) in FONTS.items()],
        "",
        "Source archives are available from the versioned crates.io links below.",
        "For dispatch 0.2.0 only the declared MIT terms and manifest authorship",
        "were located. The original copyright notice needs confirmation.",
        "The objc2 upstream notice discusses its Apple SDK licensing uncertainty.",
        "",
        "Package index",
    ]
    texts = {}
    for p in locked:
        if "source" not in p:
            continue
        name, version = p["name"], p["version"]
        root = roots[name, version]
        files = archive_files(root, p["checksum"])
        package = tomllib.loads(files["Cargo.toml"].decode())["package"]
        if (package["name"], package["version"]) != (name, version):
            raise ValueError(f"Wrong package at {root}")
        key = (name, "v" + version)
        normal = [target for target, (deps, _) in platforms.items() if key in deps]
        build = [target for target, (deps, all_deps) in platforms.items() if key in all_deps - deps]
        roles = []
        if normal:
            roles.append("normal " + ", ".join(normal))
        if build:
            roles.append("build " + ", ".join(build))
        lines.extend(["", f"Package {name} {version}", "  " + (" / ".join(roles) or "other locked"),
                      "  Declared " + package["license"], f"  https://crates.io/crates/{name}/{version}"])
        if name == "dispatch":
            lines.append("  Manifest authors " + ", ".join(package["authors"]))
        has_license = False
        for source, raw in originals(package, files, upstream):
            text = normalize(raw)
            if not text:
                raise ValueError(f"Empty notice for {root.name}/{source}")
            if LICENSE.match(source.split("/")[-1]) or source.startswith("Supplemental "):
                has_license = True
            ref = hashlib.sha256(text.encode()).hexdigest()[:16]
            if texts.setdefault(ref, text) != text:
                raise ValueError("Notice reference collision")
            lines.append(f"  [{ref}] {source}")
        if not has_license:
            raise ValueError(f"Review missing license texts for {root.name}")
    lines.extend(["", "Notice texts"])
    for ref, text in sorted(texts.items()):
        lines.extend(["", f"Notice [{ref}]", text])
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="replace the reviewed catalog and digest")
    args = parser.parse_args()
    text = catalog()
    parts = [(ROOT / path).read_text("utf-8") for path in INPUTS] + [text]
    digest = hashlib.sha256("\0".join(parts).encode()).hexdigest() + "\n"
    if args.write:
        CATALOG.write_text(text, encoding="utf-8", newline="\n")
        CHECKSUM.write_text(digest, encoding="utf-8", newline="\n")
    elif CATALOG.read_text("utf-8") != text or CHECKSUM.read_text("utf-8") != digest:
        raise SystemExit("Third-party notices differ. Review and regenerate with --write.")
    packages = text.partition("Package index")[2].count("\nPackage ")
    print(f"{packages} package entries and {text.count(chr(10) + 'Notice [')} texts")


if __name__ == "__main__":
    main()
