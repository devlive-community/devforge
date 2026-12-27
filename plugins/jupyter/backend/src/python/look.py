# Looks at the code of notebooks without running it. Run by the plugin with the notebook's own
# Python: each line of the input is a question as JSON, each line of the output its answer.
# Places are a cell's index and an offset in its characters.
import ast
import builtins
import json
import re
import sys

try:
    import jedi
except Exception:
    jedi = None

MAGIC = re.compile(r"^(\s*)([%!?]|.*\?\s*$)")
ASSIGNED = re.compile(r"^(\s*[\w, ]+=\s*)([%!].*)$")
# Cells of which the rest is Python all the same.
PYTHON_CELLS = {"time", "timeit", "capture", "prun"}
# What IPython puts there.
OWN = {"In", "Out", "get_ipython", "display", "exit", "quit", "_", "__", "___", "__file__", "__name__"}


def is_magic(line):
    found = MAGIC.match(line)
    # `?` ends a question only where it is not in a text or comment.
    return bool(found) and not ("#" in line or '"' in line or "'" in line) or line.lstrip()[:1] in ("%", "!")


def plain(code):
    """`code` with what only IPython knows taken out, every character in its place."""
    lines = code.split("\n")
    first = lines[0].strip()
    if first.startswith("%%"):
        if (first[2:].split() or [""])[0] not in PYTHON_CELLS:
            return "\n".join("" for _ in lines)
        lines[0] = ""
    out = []
    for line in lines:
        assigned = ASSIGNED.match(line)
        if assigned:
            line = assigned[1] + "0"
        out.append(line)
    try:
        ast.parse("\n".join(out))
        return "\n".join(out)
    except (SyntaxError, ValueError):
        pass
    for i, line in enumerate(out):
        if is_magic(line):
            indent = line[: len(line) - len(line.lstrip())]
            out[i] = indent + "0"
    return "\n".join(out)


def magical(code):
    return bool(re.search(r"^\s*%(run|pylab|load|store|sql)\b", code, re.M))


def offset(lines, line, column):
    """The offset of a 1-based line and a 0-based column in characters."""
    line = max(1, min(line, len(lines)))
    return sum(len(text) + 1 for text in lines[: line - 1]) + max(0, min(column, len(lines[line - 1])))


def characters(line, column):
    """A column of `ast`, which counts bytes, in characters."""
    return len(line.encode("utf-8")[:column].decode("utf-8", "ignore"))


class Names(ast.NodeVisitor):
    """The names a cell binds anywhere, and those it uses."""

    def __init__(self):
        self.bound = set()
        self.used = []
        self.all = False

    def visit_Name(self, node):
        if isinstance(node.ctx, ast.Load):
            self.used.append(node)
        else:
            self.bound.add(node.id)

    def visit_FunctionDef(self, node):
        self.bound.add(node.name)
        self.generic_visit(node)

    visit_AsyncFunctionDef = visit_ClassDef = visit_FunctionDef

    def visit_arg(self, node):
        self.bound.add(node.arg)
        self.generic_visit(node)

    def visit_alias(self, node):
        if node.name == "*":
            self.all = True
        else:
            self.bound.add((node.asname or node.name).split(".")[0])

    def visit_ExceptHandler(self, node):
        if node.name:
            self.bound.add(node.name)
        self.generic_visit(node)

    def visit_Global(self, node):
        self.bound.update(node.names)

    visit_Nonlocal = visit_Global

    def generic_visit(self, node):
        # The names patterns and type parameters bind, on the versions that have them.
        for field in ("name", "rest"):
            name = getattr(node, field, None)
            if isinstance(name, str):
                self.bound.add(name)
        super().generic_visit(node)


def check(cells):
    problems = []
    seen = []
    everything = False
    for index, code in enumerate(cells):
        everything = everything or magical(code)
        text = plain(code)
        lines = text.split("\n")
        try:
            tree = compile(text, "cell", "exec", ast.PyCF_ONLY_AST | ast.PyCF_ALLOW_TOP_LEVEL_AWAIT)
        except SyntaxError as error:
            at = offset(lines, error.lineno or 1, (error.offset or 1) - 1)
            end = at
            if getattr(error, "end_lineno", None) and error.end_offset:
                end = offset(lines, error.end_lineno, error.end_offset - 1)
            problems.append({"cell": index, "from": at, "to": max(end, at), "kind": "syntax", "text": error.msg})
            # What it would have bound is not known.
            everything = True
            continue
        except ValueError as error:
            problems.append({"cell": index, "from": 0, "to": 0, "kind": "syntax", "text": str(error)})
            everything = True
            continue
        names = Names()
        names.visit(tree)
        everything = everything or names.all
        seen.append((index, lines, names))
    if everything:
        return problems
    known = set(dir(builtins)) | OWN
    for _, _, names in seen:
        known |= names.bound
    for index, lines, names in seen:
        for node in names.used:
            if node.id not in known:
                line = lines[node.lineno - 1]
                column = characters(line, node.col_offset)
                if not line.startswith(node.id, column):
                    # Python before 3.12 does not know the places in formatted strings.
                    word = re.search(r"\b%s\b" % re.escape(node.id), line)
                    column = word.start() if word else column
                at = offset(lines, node.lineno, column)
                problems.append({"cell": index, "from": at, "to": at + len(node.id), "kind": "undefined", "text": node.id})
    return problems


def together(cells):
    """The code of all cells as one text, and the line each starts on."""
    starts, lines = [], []
    for code in cells:
        starts.append(len(lines))
        lines.extend(plain(code).split("\n"))
    return "\n".join(lines), starts


def define(cells, cell, at, path, project):
    if jedi is None:
        return {"missing": "jedi"}
    code, starts = together(cells)
    before = cells[cell][:at]
    line = starts[cell] + before.count("\n") + 1
    column = len(before) - (before.rfind("\n") + 1)
    script = jedi.Script(code, path=path, project=jedi.Project(project), environment=jedi.InterpreterEnvironment())
    found = script.goto(line, column, follow_imports=True)
    for name in found:
        if name.line is None:
            continue
        there = str(name.module_path) if name.module_path else None
        if there is None or there == path:
            index = max(i for i, start in enumerate(starts) if start < name.line)
            lines = cells[index].split("\n")
            start = offset(lines, name.line - starts[index], name.column)
            return {"cell": index, "from": start, "to": start + len(name.name)}
        return {"path": there, "line": name.line, "from": name.column, "to": name.column + len(name.name)}
    return {}


def answer(asked):
    if asked["ask"] == "check":
        return check(asked["cells"])
    return define(asked["cells"], asked["cell"], asked["at"], asked["path"], asked["project"])


def main():
    # What a library prints is no answer.
    out = sys.stdout
    sys.stdout = sys.stderr
    for line in sys.stdin.buffer:
        try:
            said = {"ok": answer(json.loads(line))}
        except Exception as error:
            said = {"error": "%s: %s" % (type(error).__name__, error)}
        out.write(json.dumps(said) + "\n")
        out.flush()


main()
