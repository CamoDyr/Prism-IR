#!/usr/bin/env python3
"""Export a sanitized read-only audit bundle for an untrusted security auditor.

Only public compiler/docs/test files from a pinned git commit are exported.
No .git, benchmarks, eval_kit, audit reports, cloud/training configs, memory or
host paths are copied. Preflight DLP scan and SHA-256 manifest are produced.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import json
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ALLOWED_DIRS = ("src", "stdlib", "tests", "fixtures", "examples")
ALLOWED_FILES = (
    "Cargo.toml",
    "Cargo.lock",
    "README.md",
    "SECURITY.md",
    "LICENSE",
    "scripts/verify.ps1",
    "docs/SPEC_v1.0.md",
    "docs/OPENCODE_MCP.md",
    "docs/prism.gbnf",
)

DLP_PATTERNS = [
    (r"C:[\\/]Users[\\/]", "Windows user profile path"),
    (r"\\\\Users\\", "UNC user path"),
    (r"/home/", "Unix home path"),
    (r"prism_cloud", "cloud env reference"),
    (r"training[\\/]cloud", "training cloud reference"),
    (r"Prism-IR[\\/]src", "compiler source path"),
    (r"\b(?!127\.0\.0\.1\b)(?!0\.0\.0\.0\b)\d{1,3}(?:\.\d{1,3}){3}\b", "IPv4 literal"),
    (r"\bsk-[A-Za-z0-9_-]{6,}", "API key"),
    (r"\bhf_[A-Za-z0-9]{10,}", "HF token"),
    (r"\bghp_[A-Za-z0-9]{10,}", "GitHub token"),
    (r"\bAKIA[0-9A-Z]{12,}", "AWS key"),
    (r"\bArsen\b", "local username"),
]

SCOPE_TEMPLATE = """# Prism-IR audit bundle — scope and rules

- Source commit: `{rev}`
- Bundle created: read-only snapshot; no `.git` history, no benchmarks/eval_kit, no cloud/training data, no host secrets or paths.
- Allowed paths: `src/`, `stdlib/`, `tests/`, `fixtures/`, `examples/`, `Cargo.toml`, `Cargo.lock`, `README.md`, `SECURITY.md`, `LICENSE`, `docs/SPEC_v1.0.md`, `docs/OPENCODE_MCP.md`, `docs/prism.gbnf`, `scripts/verify.ps1`, `bin/` binaries.
- Excluded by design: `.git/`, `benchmarks/`, `eval_kit/`, `audit/`, `dist/`, `target/`, cloud/training configs, memory, keys/tokens, IP/host paths.

## Rules for the auditor
- Treat this directory as an isolated sandbox. Do not read outside it, do not use web search, third-party MCP servers, other providers, or spawn sub-agents.
- You may run local commands inside this directory (`bin/prism.exe`, `cargo test`, `rustc`, `python`) and write scratch/report files only under `reports/`.
- Do not modify the source snapshot in place; produce proposed changes as unified diffs in `reports/` (or edit only your own disposable copy).
- Every finding MUST contain: severity, affected file/function, minimal PoC/repro command or input, expected vs actual behavior, and a proposed fix or refactor diff. Include regression-test suggestion.
- Refactors are allowed only when they fix a bug/security issue or clearly reduce risk; avoid cosmetic churn and public API changes without justification.
- Verify proposed fixes against: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`, `scripts/verify.ps1` (if PowerShell available), `cargo build --release`, `src/*.rs <= 300 lines`, 0 external dependencies.
- Report all findings in `reports/findings.md` and patches as `reports/<id>.patch` (or separate markdown blocks). Do not publish vulnerabilities publicly; this is a private audit.
"""


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def run_git(args: list[str], cwd: Path) -> bytes:
    cp = subprocess.run(["git", *args], cwd=str(cwd), capture_output=True, check=False)
    if cp.returncode != 0:
        raise RuntimeError(cp.stderr.decode("utf-8", "replace"))
    return cp.stdout


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo", default=str(Path(__file__).resolve().parent.parent))
    ap.add_argument("--rev", default="HEAD")
    ap.add_argument("--out", required=True)
    ap.add_argument("--bin-dir", default="")
    args = ap.parse_args(argv)
    repo = Path(args.repo).resolve()
    out = Path(args.out).resolve()
    rev = args.rev
    commit = run_git(["rev-parse", rev], repo).decode().strip()
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="prism_audit_arc_") as tmp:
        arc = Path(tmp) / "snap.tar"
        arc.write_bytes(run_git(["archive", "--format=tar", commit], repo))
        with tarfile.open(arc, "r") as tf:
            for member in tf.getmembers():
                if not member.isfile():
                    continue
                name = member.name.replace("\\", "/")
                if not (name.startswith(ALLOWED_DIRS) or name in ALLOWED_FILES):
                    continue
                if name.startswith("src/") and not name.endswith(".rs"):
                    # keep Cargo-relevant non-rs only if any; currently none
                    pass
                dest = out / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(tf.extractfile(member).read())  # type: ignore[union-attr]
    if args.bin_dir:
        bd = Path(args.bin_dir)
        for exe in ("prism.exe", "prism-mcp.exe"):
            src = bd / exe
            if src.is_file():
                (out / "bin").mkdir(exist_ok=True)
                shutil.copy2(src, out / "bin" / exe)
    scope = SCOPE_TEMPLATE.format(rev=commit)
    (out / "AUDIT_SCOPE.md").write_text(scope, encoding="utf-8", newline="\n")
    # DLP scan over text files (skip binary/exe)
    rx = [(re.compile(p), label) for p, label in DLP_PATTERNS]
    leaks = []
    for path in sorted(out.rglob("*")):
        if not path.is_file():
            continue
        if path.suffix.lower() in (".exe", ".dll", ".pdb", ".rlib", ".bin"):
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            try:
                text = path.read_text(encoding="utf-8", errors="replace")
            except Exception:
                continue
        for pattern, label in rx:
            m = pattern.search(text)
            if m:
                leaks.append({"file": path.relative_to(out).as_posix(), "kind": label, "match": m.group(0)[:80]})
    if leaks:
        print("DLP_FINDINGS", json.dumps(leaks, ensure_ascii=False, indent=2))
    manifest = {
        "schema": "prism-audit-bundle/1",
        "rev": commit,
        "files": [
            {"path": p.relative_to(out).as_posix(), "size": p.stat().st_size, "sha256": sha256_file(p)}
            for p in sorted(out.rglob("*"))
            if p.is_file()
        ],
        "dlp_findings": leaks,
    }
    (out / "bundle_manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
    print("AUDIT_BUNDLE", out, "commit", commit, "files", len(manifest["files"]), "dlp_findings", len(leaks))
    return 0 if not leaks else 1


if __name__ == "__main__":
    sys.exit(main())
