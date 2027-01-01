//! Python filesystem runtime fragment shared by legacy and v1.0 backends (parity).
//! Hardlink policy (same as generated Rust): `write-file` atomically replaces
//! the sandbox name and returns true; read/exists/append reject hardlinks first.

pub(crate) const PY_FS_RUNTIME: &str = r#"
import os, pathlib, stat, tempfile

PRISM_MAX_FILE_BYTES = 1_048_576
PRISM_MAX_TOTAL_WRITE_BYTES = 5_242_880
_PRISM_TOTAL_WRITTEN = [0]


def __prism_is_reparse(path: pathlib.Path) -> bool:
    try:
        st = os.lstat(path)
    except (FileNotFoundError, NotADirectoryError):
        return False
    except OSError:
        return True
    if stat.S_ISLNK(st.st_mode):
        return True
    return bool(getattr(st, "st_file_attributes", 0) & 0x400)


def __prism_has_extra_links(path: pathlib.Path, allow_hardlink: bool = False) -> bool:
    try:
        st = os.lstat(path)
    except FileNotFoundError:
        return False
    except OSError:
        return True
    if stat.S_ISLNK(st.st_mode) or stat.S_ISDIR(st.st_mode) or (getattr(st, "st_file_attributes", 0) & 0x400):
        return True
    return not allow_hardlink and st.st_nlink > 1


def __prism_sandbox_root() -> pathlib.Path:
    cwd_path = pathlib.Path.cwd()
    cwd = cwd_path.resolve(strict=True)
    root = cwd_path / "sandbox"
    st = None
    try:
        st = os.lstat(root)
    except FileNotFoundError:
        try:
            root.mkdir(parents=False, exist_ok=False)
        except FileExistsError:
            st = os.lstat(root)
        except OSError:
            raise ValueError("Sandbox root rejected")
    except OSError:
        raise ValueError("Sandbox root rejected")
    if st is not None:
        if (
            stat.S_ISLNK(st.st_mode)
            or (getattr(st, "st_file_attributes", 0) & 0x400)
            or not stat.S_ISDIR(st.st_mode)
        ):
            raise ValueError("Sandbox root rejected")
    real = root.resolve(strict=True)
    if real == cwd:
        raise ValueError("Sandbox root rejected")
    try:
        real.relative_to(cwd)
    except ValueError:
        raise ValueError("Sandbox root rejected")
    return real


_PRISM_RESERVED_NAMES = {"CON", "PRN", "AUX", "NUL"} | {f"COM{i}" for i in range(1, 10)}
_PRISM_RESERVED_NAMES |= {f"LPT{i}" for i in range(1, 10)}


def __prism_reserved_name(part: str) -> bool:
    return part.split(".", 1)[0].upper() in _PRISM_RESERVED_NAMES


def __prism_protected_name(part: str) -> bool:
    low = part.lower()
    protected = ("cargo.toml", "package.json", "prism-tools.json", ".ssh", ".git", ".prism_backup", ".prism_mcp")
    return low in protected or low.startswith(".env") or low.endswith(".pem")


def __prism_component_rejected(part: str) -> bool:
    # Windows 8.3 short names (`CARGOT~1.TOM`, `CA8A3~1.TOM`) may alias a
    # protected name; reject the `~` form outright.
    return (
        part in ("", ".", "..")
        or part.endswith(".")
        or part.endswith(" ")
        or "~" in part
        or __prism_reserved_name(part)
        or __prism_protected_name(part)
    )


def __prism_sandbox_path(rel: str) -> pathlib.Path:
    if (
        not isinstance(rel, str)
        or rel == ""
        or "\\" in rel
        or ":" in rel
        or "\x00" in rel
        or rel.startswith("/")
        or rel.endswith("/")
    ):
        raise ValueError("Sandbox path rejected")
    parts = rel.split("/")
    if any(__prism_component_rejected(part) for part in parts):
        raise ValueError("Sandbox path rejected")
    root = __prism_sandbox_root()
    candidate = root.joinpath(*parts)
    probe = root
    for part in parts:
        probe = probe / part
        if __prism_is_reparse(probe):
            raise ValueError("Sandbox escape rejected")
    ancestor = candidate
    while not ancestor.exists():
        parent = ancestor.parent
        if parent == ancestor:
            raise ValueError("Sandbox path rejected")
        ancestor = parent
    real = ancestor.resolve()
    try:
        resolved_rel = real.relative_to(root)
    except ValueError:
        raise ValueError("Sandbox escape rejected")
    if any(__prism_component_rejected(part) for part in resolved_rel.parts):
        raise ValueError("Sandbox path rejected")
    suffix = candidate.relative_to(ancestor)
    return real.joinpath(*suffix.parts) if suffix.parts else real


def __prism_reserve_write(size: int) -> bool:
    total = _PRISM_TOTAL_WRITTEN[0] + size
    if total > PRISM_MAX_TOTAL_WRITE_BYTES:
        return False
    _PRISM_TOTAL_WRITTEN[0] = total
    return True


def __prism_validate_parent(root: pathlib.Path, parent: pathlib.Path) -> bool:
    try:
        rel = parent.relative_to(root)
    except ValueError:
        return False
    probe = root
    for part in rel.parts:
        if __prism_component_rejected(part):
            return False
        probe = probe / part
        try:
            st = os.lstat(probe)
        except FileNotFoundError:
            try:
                probe.mkdir(parents=False, exist_ok=False)
            except FileExistsError:
                try:
                    st = os.lstat(probe)
                except OSError:
                    return False
            except OSError:
                return False
            else:
                continue
        except OSError:
            return False
        if (
            stat.S_ISLNK(st.st_mode)
            or (getattr(st, "st_file_attributes", 0) & 0x400)
            or not stat.S_ISDIR(st.st_mode)
        ):
            return False
    try:
        resolved_rel = parent.resolve(strict=True).relative_to(root)
    except Exception:
        return False
    return not any(__prism_component_rejected(part) for part in resolved_rel.parts)


def __prism_atomic_write(path: pathlib.Path, data: bytes, allow_hardlink: bool = False) -> bool:
    try:
        root = __prism_sandbox_root()
    except Exception:
        return False
    parent = path.parent
    if __prism_has_extra_links(path, allow_hardlink) or not __prism_validate_parent(root, parent):
        return False
    try:
        fd, tmp = tempfile.mkstemp(prefix=".prism_tmp_", dir=str(parent))
    except Exception:
        return False
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
        if __prism_has_extra_links(path, allow_hardlink) or not __prism_validate_parent(root, parent):
            raise ValueError("Sandbox escape rejected")
        os.replace(tmp, path)
        return True
    except Exception:
        try:
            os.unlink(tmp)
        except Exception:
            pass
        return False


def __prism_read_file(rel: str) -> str:
    try:
        path = __prism_sandbox_path(rel)
        if __prism_has_extra_links(path):
            return ""
        st = os.lstat(path)
        if not stat.S_ISREG(st.st_mode) or st.st_size > PRISM_MAX_FILE_BYTES:
            return ""
        with open(path, "rb") as handle:
            data = handle.read(PRISM_MAX_FILE_BYTES + 1)
        if len(data) > PRISM_MAX_FILE_BYTES:
            return ""
        return data.decode("utf-8")
    except Exception:
        return ""


def __prism_write_file(rel: str, content: str) -> bool:
    try:
        data = content.encode("utf-8")
    except Exception:
        return False
    if len(data) > PRISM_MAX_FILE_BYTES:
        return False
    try:
        path = __prism_sandbox_path(rel)
        # Atomic rename replaces a hardlinked name (Rust parity); links/dirs reject.
        if __prism_has_extra_links(path, allow_hardlink=True):
            return False
    except Exception:
        return False
    if not __prism_reserve_write(len(data)):
        return False
    return __prism_atomic_write(path, data, allow_hardlink=True)


def __prism_append_file(rel: str, content: str) -> bool:
    try:
        data = content.encode("utf-8")
    except Exception:
        return False
    if len(data) > PRISM_MAX_FILE_BYTES:
        return False
    try:
        path = __prism_sandbox_path(rel)
        if __prism_has_extra_links(path):
            return False
        st = os.lstat(path) if os.path.lexists(path) else None
        if st is not None and not stat.S_ISREG(st.st_mode):
            return False
        existing = st.st_size if st is not None else 0
        if existing > PRISM_MAX_FILE_BYTES:
            return False
        if not data:
            # Validated no-op (hardlink/protected checks above still apply):
            # no rewrite and no quota charge for an existing file.
            return True if st is not None else __prism_atomic_write(path, b"")
        previous = b""
        if existing:
            with open(path, "rb") as handle:
                previous = handle.read(PRISM_MAX_FILE_BYTES + 1)
            if len(previous) > PRISM_MAX_FILE_BYTES:
                return False
    except Exception:
        return False
    if len(previous) + len(data) > PRISM_MAX_FILE_BYTES:
        return False
    # Append rewrites the whole file atomically; charge the full physical
    # rewritten length against the total write quota.
    if not __prism_reserve_write(len(previous) + len(data)):
        return False
    return __prism_atomic_write(path, previous + data)


def __prism_file_exists(rel: str) -> bool:
    try:
        path = __prism_sandbox_path(rel)
        if __prism_has_extra_links(path):
            return False
        return stat.S_ISREG(os.lstat(path).st_mode)
    except Exception:
        return False


prism_sandbox_root = __prism_sandbox_root
prism_sandbox_path = __prism_sandbox_path
prism_read_file = __prism_read_file
prism_write_file = __prism_write_file
prism_append_file = __prism_append_file
prism_file_exists = __prism_file_exists
"#;
