//! Python runtime helpers emitted into generated v10 modules.

pub const PY_RUNTIME: &str = r#"
import math
import os


class _PrismCallGuard:
    _depth = 0

    def __enter__(self):
        _PrismCallGuard._depth += 1
        if _PrismCallGuard._depth > 64:
            _PrismCallGuard._depth -= 1
            raise RuntimeError("Prism-IR call depth exceeded (max_call_depth = 64)")
        return self

    def __exit__(self, exc_type, exc, tb):
        _PrismCallGuard._depth -= 1
        return False


def _prism_charge(fuel, n, site):
    if fuel[0] < n:
        fuel[0] = 0
        raise RuntimeError("Prism-IR fuel exhausted at " + site)
    fuel[0] -= n


def _prism_fuel_charge(fuel, site):
    _prism_charge(fuel, 1, site)


class _PrismArr:
    __slots__ = ("data", "len", "cap", "default")

    def __init__(self, data, cap, default):
        self.cap = cap
        self.len = len(data)
        self.default = default
        self.data = list(data) + [default] * (cap - len(data))

    def __eq__(self, other):
        return (isinstance(other, _PrismArr) and self.len == other.len
                and self.cap == other.cap and self.data == other.data)

    def __ne__(self, other):
        return not self.__eq__(other)


def _prism_array(items, cap, default):
    return _PrismArr(items, cap, default)


def _prism_len(a, fuel):
    _prism_charge(fuel, 1, "len")
    return a.len


def _prism_get_or(a, idx, default, fuel):
    _prism_charge(fuel, 1, "get-or")
    if idx < a.len:
        return a.data[idx]
    return default


def _prism_set_or(a, idx, val, fuel):
    _prism_charge(fuel, 1, "set-or")
    out = _PrismArr(a.data[:a.len], a.cap, a.default)
    if idx < out.len:
        out.data[idx] = val
    elif idx == out.len and out.len < out.cap:
        out.data[out.len] = val
        out.len += 1
    return out


def _prism_map(a, cb, fuel, default_u):
    _prism_charge(fuel, 1, "map")
    out = []
    for i in range(a.len):
        _prism_charge(fuel, 1, "map")
        out.append(cb(a.data[i], fuel))
    return _PrismArr(out, a.cap, default_u)


def _prism_filter(a, pred, fuel):
    _prism_charge(fuel, 1, "filter")
    out = []
    for i in range(a.len):
        _prism_charge(fuel, 1, "filter")
        if pred(a.data[i], fuel):
            out.append(a.data[i])
    return _PrismArr(out, a.cap, a.default)


def _prism_fold(f, init, a, fuel):
    _prism_charge(fuel, 1, "fold")
    acc = init
    for i in range(a.len):
        _prism_charge(fuel, 1, "fold")
        acc = f(acc, a.data[i], fuel)
    return acc


def _prism_loop(start, end, init, step, max_steps, fuel):
    if end > start and end - start > max_steps:
        raise RuntimeError("Loop bound exceeded")
    _prism_charge(fuel, 1, "loop")
    i = start
    acc = init
    while i < end:
        _prism_charge(fuel, 1, "loop")
        acc = step(i, acc)
        i += 1
    return acc


def _prism_bytes_len(b, fuel):
    _prism_charge(fuel, 1, "bytes-len")
    return len(b)


def _prism_byte_at_or(b, idx, default, fuel):
    _prism_charge(fuel, 1, "byte-at-or")
    if idx < len(b):
        return b[idx]
    return default


_PRISM_RANGES = {
    "u8": (0, 255),
    "u16": (0, 65535),
    "u32": (0, 4294967295),
    "u64": (0, 18446744073709551615),
    "i32": (-2147483648, 2147483647),
    "i64": (-9223372036854775808, 9223372036854775807),
}


def _prism_in_range(v, ty):
    lo, hi = _PRISM_RANGES[ty]
    if v < lo or v > hi:
        raise RuntimeError("Prism-IR overflow")
    return v


def _prism_bin(op, a, b, ty):
    if ty == "f64":
        if op == "+":
            return a + b
        if op == "-":
            return a - b
        if op == "*":
            return a * b
        if b == 0.0:
            if a == 0.0 or math.isnan(a):
                return float("nan")
            same = math.copysign(1.0, a) == math.copysign(1.0, b)
            return float("inf") if same else float("-inf")
        return a / b
    if op == "+":
        r = a + b
    elif op == "-":
        r = a - b
    elif op == "*":
        r = a * b
    else:
        if b == 0:
            raise RuntimeError("Prism-IR division by zero")
        q = abs(a) // abs(b)
        r = -q if (a < 0) != (b < 0) else q
    return _prism_in_range(r, ty)


def _prism_cast(v, ty):
    if ty == "f64":
        return float(v)
    if isinstance(v, float):
        if math.isnan(v) or math.isinf(v):
            raise RuntimeError("Prism-IR cast overflow")
        v = math.trunc(v)
    else:
        v = int(v)
    lo, hi = _PRISM_RANGES[ty]
    if v < lo or v > hi:
        raise RuntimeError("Prism-IR cast overflow")
    return v


def _prism_safe_path(path):
    if not path or "\\" in path or ":" in path or path.startswith("/"):
        return None
    parts = [p for p in path.split("/") if p not in ("", ".")]
    if any(p == ".." for p in parts):
        return None
    for p in parts:
        low = p.lower()
        if (low in ("cargo.toml", "package.json", "prism-tools.json", ".ssh", ".git")
                or low.startswith(".env") or low.endswith(".pem")):
            return None
    return os.path.join("sandbox", *parts)


def _prism_read_file(path):
    p = _prism_safe_path(path)
    if p is None:
        return ""
    try:
        if os.path.getsize(p) > 1048576:
            return ""
        with open(p, "r", encoding="utf-8") as f:
            return f.read()
    except Exception:
        return ""


def _prism_write_file(path, content, append):
    p = _prism_safe_path(path)
    if p is None:
        return False
    try:
        parent = os.path.dirname(p)
        if parent:
            os.makedirs(parent, exist_ok=True)
        mode = "a" if append else "w"
        with open(p, mode, encoding="utf-8") as f:
            f.write(content)
        return True
    except Exception:
        return False


def _prism_file_exists(path):
    p = _prism_safe_path(path)
    return bool(p is not None and os.path.isfile(p))
"#;
