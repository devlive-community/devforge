# Tells the variables of a running kernel. Runs in a namespace of its own, with the kernel's
# as `ns`, and leaves its answer in `said`: what a line of text can carry whatever is in it.
import json
import reprlib

short = reprlib.Repr()
short.maxstring = short.maxother = 120
MOST = 500
hidden = {}
try:
    from IPython import get_ipython

    hidden = get_ipython().user_ns_hidden
except Exception:
    pass


def size(value):
    try:
        shape = getattr(value, "shape", None)
        if isinstance(shape, tuple):
            return " × ".join(str(n) for n in shape)
        return str(len(value))
    except Exception:
        return ""


def shown(value):
    try:
        columns = getattr(value, "columns", None)
        if columns is not None and hasattr(value, "shape"):
            return ", ".join(str(column) for column in list(columns)[:20])
        return " ".join(short.repr(value).split())[:200]
    except Exception:
        return ""


found = []
for name in sorted((name for name in ns if isinstance(name, str)), key=str.lower):
    value = ns[name]
    kind = type(value).__name__
    if name.startswith("_") or name in ("In", "Out", "exit", "quit", "get_ipython", "open"):
        continue
    if kind in ("module", "function", "type", "builtin_function_or_method", "ABCMeta"):
        continue
    if name in hidden and hidden[name] is value:
        continue
    found.append({"name": name, "kind": kind, "size": size(value), "value": shown(value)})
said = json.dumps({"variables": found[:MOST], "more": max(0, len(found) - MOST)}).encode().hex()
