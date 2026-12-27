"""Writes THIRD-PARTY-LICENSES.txt: the licence texts of everything that a released core contains, unchanged. That is every
crate at the version in Cargo.lock, Rust's own standard library, and what Rust links into a Linux program. A crate can
leave out a notice that its own repository has. notices/upstream.json says which repository was checked for each crate, and
which texts in notices/ were added. With --check it writes nothing, and fails when the file is out of date.

Needs the exact Rust below with its component rust-src, and the crates that `cargo fetch --locked` downloads. Standard
library only."""
import hashlib
import itertools
import json
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "THIRD-PARTY-LICENSES.txt"
NOTICES = HERE / "notices"
HOLDER = re.compile(r"copyright(text)?\b|\N{COPYRIGHT SIGN}|\(c\) *[0-9]{4}", re.I)
SOURCES = (".rs", ".c", ".h", ".s", ".S", ".asm")
TAKEN = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "AUTHORS", "PATENTS", "UNLICENSE")
RUST = "1.88.0"
COMMIT = "6b00bc3880198600130e1cf62b8f8a93494488cc"
TARGETS = ("x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl")
# Rust's own page about its standard library leaves these out, although they are compiled into it.
LEFT_OUT = ("addr2line-0.24.2", "adler2-2.0.0", "memchr-2.7.4", "miniz_oxide-0.8.8", "object-0.36.7")
# These are on that page, and are linked into a released core.
IN_PAGE = ("cfg-if-1.0.0", "compiler_builtins-0.1.158", "gimli-0.31.1", "hashbrown-0.15.3", "libc-0.2.172",
           "rustc-demangle-0.1.24")
MUSL = "1.2.3"
MUSL_TEXT = "f9bc4423732350eb0b3f7ed7e91d530298476f8fec0c6c427a1c04ade22655af"
MUSL_FROM = f"""musl {MUSL}, COPYRIGHT, sha256 {MUSL_TEXT}
from https://deb.debian.org/debian/pool/main/m/musl/musl_1.2.3.orig.tar.gz
with sha256 7d5b0b6062521e4627e099e4c9dc8248d32a30285e959b7eecaa780cf8cfd4a4 and
sha1 3b6b673196c2dc96b24c5d6028c5fa922457dd26, which musl-cross-make states for the archive of musl itself"""


def run(*words):
    return subprocess.run(words, cwd=HERE, stdout=subprocess.PIPE, check=True).stdout.decode()


def cargo(*words):
    return run("cargo", f"+{RUST}", *words, "--locked", "--offline")


def notice(name, sha256):
    text = (NOTICES / name).read_bytes()
    if hashlib.sha256(text).hexdigest() != sha256:
        sys.exit(f"notices/{name} isn't the text with sha256 {sha256}")
    return text.decode()


def header(file):
    """The comment that a source file starts with, when it names a copyright holder."""
    lines = file.read_text(encoding="utf-8").splitlines()
    first = "\n".join(itertools.takewhile(lambda line: line.startswith("//") and line[:3] not in ("//!", "///"), lines))
    return first if HOLDER.search(first) else None


def unseen(folder):
    """A licence file or a copyright line of a crate that this script wouldn't take along."""
    named = re.compile(r"^(UN)?LICEN[CS]E|^(COPYING|COPYRIGHT|AUTHORS|PATENTS)|NOTICE|THIRD.?PARTY|^LEGAL$", re.I)
    for file in sorted(folder.rglob("*")):
        inside = file.relative_to(folder)
        if file.is_dir() or inside.parts[0] in ("tests", "benches", "examples"):
            continue
        if file.suffix != ".rs" and any(map(named.search, inside.parts)) and not (len(inside.parts) == 1 and file.name.upper().startswith(TAKEN)):
            yield inside
        elif file.suffix in SOURCES:
            rest = file.read_text(encoding="utf-8")
            if inside.parts[0] == "src" and file.suffix == ".rs":
                rest = rest.replace(header(file) or "", "", 1)
            if HOLDER.search(rest):
                yield inside


def upstream(part_of, linked):
    """What the repositories of these crates have and the crates leave out. Every crate has to be in the record."""
    record = [own for own in json.loads((NOTICES / "upstream.json").read_text(encoding="utf-8")) if own["part_of"] == part_of]
    checked = {(own["crate"], own["version"]) for own in record}
    if checked != linked:
        sys.exit(f"notices/upstream.json and {part_of} differ in {sorted(checked ^ linked)}: check the repository of each")
    for own in record:
        whole = own["repository"].startswith("https://") and re.fullmatch("(?!0{40})[0-9a-f]{40}", own["commit"])
        if not whole or not own["files"] or not all(re.fullmatch("[0-9a-f]{64}", sha256) for sha256 in own["files"].values()):
            sys.exit(f"notices/upstream.json lacks the repository, commit or licence files of {own['crate']}")
    return [(f"{own['crate']} {own['version']}, a text that its licence files leave out, sha256 {added['sha256']}\n"
             f"{added['from']} from {own['repository']} at {own['commit']}", notice(added["file"], added["sha256"]))
            for own in record for added in own["added"]]


def crates():
    known = {own["id"]: own for own in json.loads(cargo("metadata", "--format-version", "1"))["packages"]}
    # `metadata` also lists crates that no build uses. `tree` follows the features that are on.
    lines = cargo("tree", "--edges", "normal", "--target", "all", "--prefix", "none", "--format", "{p}").splitlines()
    built = {tuple(line.split()[:2]) for line in lines if line}
    found = sorted((own for own in known.values() if (own["name"], "v" + own["version"]) in built and own["source"]),
                   key=lambda own: own["name"])
    if len(found) != len(built) - 1:
        sys.exit("not every crate in `cargo tree` is in `cargo metadata`")
    texts, headers = {}, []
    for own in found:
        folder = Path(own["manifest_path"]).parent
        files = [file for file in sorted(folder.iterdir())
                 if file.is_file() and file.name.upper().startswith(TAKEN)]
        files = [file for file in files if file.read_text(encoding="utf-8").strip()]
        if not files:
            sys.exit(f"{own['name']} {own['version']} has no licence text")
        if missed := next(unseen(folder), None):
            sys.exit(f"{own['name']} {own['version']} names a holder or licence in {missed}, which this script doesn't take along")
        for file in files:
            text = file.read_text(encoding="utf-8").strip("\n")
            texts.setdefault(text, []).append(f"{own['name']} {own['version']} ({own['license']}), {file.name}")
        for file in sorted(folder.glob("src/**/*.rs")):
            if text := header(file):
                headers.append((f"{own['name']} {own['version']}, the start of {file.relative_to(folder)}", text))
    return ([("\n".join(names), text) for text, names in texts.items()] + headers
            + upstream("Cargo.lock", {(own["name"], own["version"]) for own in found}))


def rust():
    if f"commit-hash: {COMMIT}\n" not in run("rustc", f"+{RUST}", "-vV"):
        sys.exit(f"rustc {RUST} isn't built from {COMMIT}")
    root = Path(run("rustc", f"+{RUST}", "--print", "sysroot").strip())
    pages = root / "share/doc/rust"
    whole = (pages / "COPYRIGHT.html").read_text(encoding="utf-8")
    page = (pages / "COPYRIGHT-library.html").read_text(encoding="utf-8")
    parts = [(f"Rust {RUST}, standard library, COPYRIGHT-library.html", page)]
    for name in LEFT_OUT:
        own = re.findall(rf"^    <h3>📦 {re.escape(name)}</h3>\n.*?(?=^    <h3>|^</body>)", whole, re.M | re.S)
        if len(own) != 1 or "<pre>" not in own[0]:
            sys.exit(f"COPYRIGHT.html of Rust {RUST} has no licence text for {name}")
        parts.append((f"{name}, in the standard library, from COPYRIGHT.html of Rust {RUST}", own[0]))
    parts += upstream("the standard library", {tuple(name.rsplit("-", 1)) for name in (*IN_PAGE, *LEFT_OUT)})
    if missing := [name for name in IN_PAGE if f"<h3>📦 {name}</h3>" not in page]:
        sys.exit(f"COPYRIGHT-library.html of Rust {RUST} doesn't have {missing}")
    source = root / "lib/rustlib/src/rust/src/llvm-project/libunwind/LICENSE.TXT"
    if not source.exists():
        sys.exit(f"run: rustup component add rust-src --toolchain {RUST}")
    memchr = "library/core/src/slice/memchr.rs"
    parts.append((f"Rust {RUST}, the start of {memchr}", header(root / "lib/rustlib/src/rust" / memchr)))
    linux = "in the programs for Linux only"
    parts.append((f"LLVM's libunwind, {linux}, LICENSE.TXT", source.read_text(encoding="utf-8")))
    parts.append((f"GCC's crtbeginS.o and crtendS.o, {linux}, under the GPL 3.0 or later with this exception",
                  (pages / "licenses/GCC-exception-3.1.txt").read_text(encoding="utf-8")))
    for target in TARGETS:
        library = root / "lib/rustlib" / target / "lib/self-contained/libc.a"
        if not library.exists():
            sys.exit(f"run: rustup target add {target} --toolchain {RUST}")
        if MUSL.encode() not in library.read_bytes():
            sys.exit(f"Rust {RUST} doesn't link musl {MUSL} for {target}")
    parts.append((f"{MUSL_FROM}\n{linux}", notice(f"musl-{MUSL}-COPYRIGHT.txt", MUSL_TEXT)))
    return parts


def main():
    own = crates()
    parts = own + rust()
    page = f"A released core contains the parts below. Each text is the part's own, unchanged.\nBuilt with Rust {RUST} ({COMMIT}).\n"
    line = "=" * 80
    page += "".join(f"\n{line}\n{names}\n{line}\n\n{text.strip(chr(10))}\n" for names, text in parts)
    if sys.argv[1:] == ["--check"]:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != page:
            sys.exit(f"{OUT.name} is out of date: run python3 rust/licences.py")
    elif sys.argv[1:]:
        sys.exit("usage: licences.py [--check]")
    else:
        OUT.write_text(page, encoding="utf-8")
    print(f"Rust {RUST}, {len(parts)} texts")


main()
