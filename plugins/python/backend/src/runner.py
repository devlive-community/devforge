"""Runs tests with pytest or unittest and tells DevForge's test tree about each: a line of
``##devforge-test`` and JSON.

    python runner.py pytest|unittest COUNT TARGET... ARGUMENT...

The COUNT targets are files, or tests as ``file.py::Class::test``; without any, every test of
the working folder runs. The arguments are the runner's own.
"""

import json
import os
import re
import sys
import time

ROOT = os.environ.get("DEVFORGE_ROOT") or os.getcwd()
REAL = os.path.realpath(ROOT)
# The runners put files of their own in place of standard output while a test runs.
OUT = os.fdopen(os.dup(1), "w", encoding="utf-8")


def tell(**event):
    sys.stdout.flush()
    OUT.write("##devforge-test " + json.dumps({k: v for k, v in event.items() if v is not None}) + "\n")
    OUT.flush()


def known(path):
    """The path as the IDE knows it, whose project may be reached through a link."""
    real = os.path.realpath(path)
    if real.startswith(REAL + os.sep):
        return os.path.join(ROOT, real[len(REAL) + 1 :])
    return os.path.abspath(path)


class Tree:
    """What was told so far."""

    def __init__(self):
        self.suites = []
        self.failed = set()

    def parent(self, path, names):
        """Opens the file's node, and those of the classes a test is in."""
        node = None
        for depth, name in enumerate([os.path.relpath(path, ROOT)] + names):
            above, node = node, path if node is None else node + "::" + name
            if node not in self.suites:
                self.suites.append(node)
                where = {"path": path, "names": names[:depth]}
                tell(event="started", id=node, parent=above, name=name, kind="suite", location=where)
        return node

    def start(self, path, names, name):
        parent = self.parent(path, names)
        node = parent + "::" + name
        # The values a test runs with are not part of its place.
        where = {"path": path, "names": names + [name.split("[")[0]]}
        tell(event="started", id=node, parent=parent, name=name, kind="test", location=where)
        return node

    def finish(self, node, status, seconds, **more):
        if status == "failed":
            above = node
            while "::" in above:
                above = above.rsplit("::", 1)[0]
                self.failed.add(above)
        tell(event="finished", id=node, status=status, millis=int(seconds * 1000), **more)

    def broken(self, path, text):
        """A file whose tests could not be read."""
        node = self.start(path, [], os.path.basename(path))
        lines = text.strip().splitlines() or [""]
        self.finish(node, "failed", 0, message=lines[-1].strip(), trace=text)

    def end(self):
        for node in reversed(self.suites):
            tell(event="finished", id=node, status="failed" if node in self.failed else "passed")


class Plugin:
    """What pytest calls."""

    def __init__(self, pytest):
        self.pytest = pytest
        self.tree = Tree()
        self.running = {}
        self.compared = None
        self.quiet = False
        self.root = os.getcwd()
        # The hooks are marked here, as pytest is imported only when it is used.
        wrap = pytest.hookimpl(hookwrapper=True)
        Plugin.pytest_report_teststatus = wrap(Plugin.pytest_report_teststatus)

    def pytest_sessionstart(self, session):
        config = session.config
        self.root = str(getattr(config, "rootpath", None) or config.rootdir)
        terminal = config.pluginmanager.get_plugin("terminalreporter")
        # The tree shows how it goes; dots would be on the lines the tree is told with.
        self.quiet = terminal is not None and terminal.verbosity == 0
        if self.quiet:
            terminal.showfspath = False

    def pytest_report_teststatus(self, report):
        outcome = yield
        if self.quiet:
            status = outcome.get_result()
            if status:
                outcome.force_result((status[0], "", ""))

    def place(self, nodeid):
        file, _, rest = nodeid.partition("::")
        rest, bracket, values = rest.partition("[")
        names = [name for name in rest.split("::") if name != "()"]
        return known(os.path.join(self.root, file)), names[:-1], names[-1] + bracket + values

    def pytest_collectreport(self, report):
        if report.failed:
            path = os.path.join(self.root, report.nodeid.split("::")[0])
            self.tree.broken(known(path), report.longreprtext)

    def pytest_runtest_logstart(self, nodeid, location):
        self.compared = None
        if nodeid not in self.running:
            self.running[nodeid] = {"node": self.tree.start(*self.place(nodeid)), "status": "passed", "seconds": 0, "more": {}}

    def pytest_assertrepr_compare(self, op, left, right):
        self.compared = (repr(right), repr(left)) if op == "==" else None

    def pytest_runtest_logreport(self, report):
        test = self.running.get(report.nodeid)
        if test is None:
            return
        test["seconds"] += report.duration
        if report.skipped and test["status"] == "passed":
            test["status"] = "skipped"
        elif report.failed and test["status"] != "failed":
            test["status"] = "failed"
            crash = getattr(report.longrepr, "reprcrash", None)
            text = report.longreprtext
            message = (crash.message if crash else text).strip()
            test["more"] = {"message": message.split("\n")[0], "trace": text}
            if self.compared and " == " in message:
                test["more"]["expected"], test["more"]["actual"] = self.compared

    def pytest_runtest_logfinish(self, nodeid):
        test = self.running.pop(nodeid, None)
        if test:
            self.tree.finish(test["node"], test["status"], test["seconds"], **test["more"])

    def pytest_sessionfinish(self):
        self.tree.end()


def run_pytest(targets, arguments):
    import pytest

    return pytest.main(arguments + targets, plugins=[Plugin(pytest)])


def run_unittest(targets, arguments):
    import argparse
    import unittest

    parser = argparse.ArgumentParser(prog="unittest")
    parser.add_argument("-f", "--failfast", action="store_true")
    parser.add_argument("-b", "--buffer", action="store_true")
    parser.add_argument("-p", "--pattern", default="test*.py")
    parser.add_argument("-k", dest="patterns", action="append")
    options = parser.parse_args(arguments)
    tree = Tree()
    # The files by the names unittest imports them as, for those that cannot be.
    files = {}

    def file_of(name):
        """The file of the module that ``name``, of it or something in it, begins with."""
        while name:
            path = getattr(sys.modules.get(name), "__file__", None)
            if path:
                return known(path)
            name = name.rpartition(".")[0]
        return None

    def path_of(test):
        module = sys.modules.get(type(test).__module__)
        return known(getattr(module, "__file__", None) or os.getcwd())

    class Result(unittest.TextTestResult):
        node = None

        def startTest(self, test):
            super().startTest(test)
            self.at = time.time()
            self.outcome = ("passed", {})
            if type(test).__name__ == "_FailedTest":
                name = test.id().rsplit(".", 1)[-1]
                self.node = tree.start(files.get(test._testMethodName) or files.get(name) or known(name + ".py"), [], name)
                return
            names = type(test).__qualname__.split(".")
            self.node = tree.start(path_of(test), names, getattr(test, "_testMethodName", str(test)))

        def stopTest(self, test):
            status, more = self.outcome
            tree.finish(self.node, status, time.time() - self.at, **more)
            self.node = None
            super().stopTest(test)

        def failure(self, test, error):
            kind, value, _ = error
            lines = (str(value) or kind.__name__).split("\n")
            more = {"message": lines[0], "trace": self._exc_info_to_string(error, test)}
            compared = re.match(r"(.+) != (.+?)(?: : .*)?$", lines[0])
            if issubclass(kind, AssertionError) and compared:
                more["actual"], more["expected"] = compared.groups()
            if self.node:
                self.outcome = ("failed", more)
                return
            # Of a class or a module, before its tests.
            place = re.search(r"\(([\w.]+)\)$", str(test))
            path = place and file_of(place.group(1))
            node = tree.start(path or next(iter(files.values()), known(os.getcwd())), [], str(test))
            tree.finish(node, "failed", 0, **more)

        def addError(self, test, err):
            super().addError(test, err)
            self.failure(test, err)

        def addFailure(self, test, err):
            super().addFailure(test, err)
            self.failure(test, err)

        def addSubTest(self, test, subtest, err):
            super().addSubTest(test, subtest, err)
            if err is not None:
                self.failure(test, err)

        def addSkip(self, test, reason):
            super().addSkip(test, reason)
            if self.node:
                self.outcome = ("skipped", {"message": reason})

        def addExpectedFailure(self, test, err):
            super().addExpectedFailure(test, err)
            self.outcome = ("skipped", {})

        def addUnexpectedSuccess(self, test):
            super().addUnexpectedSuccess(test)
            self.outcome = ("failed", {"message": "Unexpected success"})

    def each(suite):
        for test in suite:
            if isinstance(test, unittest.TestSuite):
                yield from each(test)
            else:
                yield test

    def names_of(test):
        return type(test).__qualname__.split(".") + [getattr(test, "_testMethodName", "")]

    suite = unittest.TestSuite()
    if not targets:
        suite.addTest(new_loader(unittest, options).discover(os.getcwd(), options.pattern))
    wanted = {}
    for target in targets:
        file, _, names = target.partition("::")
        wanted.setdefault(file, []).append(names.split("::") if names else [])
    for file, choices in wanted.items():
        folder, name = os.path.split(os.path.abspath(file))
        top = os.path.abspath(file) if os.path.isdir(file) else folder
        while os.path.isfile(os.path.join(top, "__init__.py")) and os.path.dirname(top) != top:
            top = os.path.dirname(top)
        module = os.path.relpath(os.path.join(folder, name), top)[: -len(".py")].replace(os.sep, ".")
        if os.path.isdir(file):
            found = new_loader(unittest, options).discover(os.path.abspath(file), options.pattern, top)
            for test in each(found):
                if type(test).__name__ == "_FailedTest":
                    name = test._testMethodName
                    files[name] = known(os.path.join(top, *name.split(".")) + ".py")
                suite.addTest(test)
            continue
        files[module.rsplit(".", 1)[-1]] = files[module] = known(file)
        found = new_loader(unittest, options).discover(folder, glob_of(name), top)
        for test in each(found):
            failed = type(test).__name__ == "_FailedTest"
            if failed or any(names_of(test)[: len(names)] == names for names in choices):
                suite.addTest(test)
    runner = unittest.TextTestRunner(resultclass=Result, verbosity=0, failfast=options.failfast, buffer=options.buffer)
    result = runner.run(suite)
    tree.end()
    return 0 if result.wasSuccessful() else 1


def new_loader(unittest, options):
    loader = unittest.TestLoader()
    if options.patterns:
        loader.testNamePatterns = [p if "*" in p else "*" + p + "*" for p in options.patterns]
    return loader


def glob_of(name):
    """The pattern that only the file ``name`` matches."""
    return re.sub(r"([*?\[])", r"[\1]", name)


def main():
    framework, count = sys.argv[1], int(sys.argv[2])
    targets, arguments = sys.argv[3 : 3 + count], sys.argv[3 + count :]
    sys.argv = [framework] + arguments
    # As with `python -m`: what is in the working folder is imported, not what is beside this file.
    sys.path[0] = os.getcwd()
    run = run_pytest if framework == "pytest" else run_unittest
    sys.exit(int(run(targets, arguments)))


if __name__ == "__main__":
    main()
