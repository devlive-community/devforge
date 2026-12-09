package org.devlive.devforge.test;

import java.io.PrintStream;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.lang.reflect.Method;
import java.util.HashMap;
import java.util.Map;
import java.util.Optional;

import org.junit.platform.engine.TestExecutionResult;
import org.junit.platform.engine.TestSource;
import org.junit.platform.engine.support.descriptor.ClassSource;
import org.junit.platform.engine.support.descriptor.MethodSource;
import org.junit.platform.launcher.TestExecutionListener;
import org.junit.platform.launcher.TestIdentifier;

/**
 * Reports tests to the IDE as they run: a line {@code ##devforge-test <json>} for each test or
 * container that starts ({@code started}: id, parent, name, kind, location) and ends
 * ({@code finished}: status, duration, message, expected and actual values, stack trace).
 * Assumptions that do not hold make a test {@code skipped}.
 */
final class Reporter implements TestExecutionListener {
    static final String MARKER = "##devforge-test ";
    /** Stack trace lines kept per failure. */
    private static final int TRACE_LINES = 80;

    private final PrintStream out;
    private final Map<String, Long> started = new HashMap<String, Long>();
    private boolean failed;

    Reporter(PrintStream out) {
        this.out = out;
    }

    boolean failed() {
        return failed;
    }

    @Override
    public void executionStarted(TestIdentifier test) {
        started.put(test.getUniqueId(), System.nanoTime());
        start(test);
    }

    @Override
    public void executionSkipped(TestIdentifier test, String reason) {
        if (!started.containsKey(test.getUniqueId())) {
            start(test);
        }
        Json event = new Json().put("event", "finished").put("id", test.getUniqueId()).put("status", "skipped");
        if (reason != null && !reason.isEmpty()) {
            event.put("message", reason);
        }
        emit(event);
    }

    @Override
    public void executionFinished(TestIdentifier test, TestExecutionResult result) {
        Long from = started.remove(test.getUniqueId());
        Json event = new Json().put("event", "finished").put("id", test.getUniqueId());
        if (from != null) {
            event.put("millis", (System.nanoTime() - from) / 1_000_000L);
        }
        Optional<Throwable> thrown = result.getThrowable();
        switch (result.getStatus()) {
            case SUCCESSFUL:
                event.put("status", "passed");
                break;
            case ABORTED:
                event.put("status", "skipped");
                break;
            default:
                event.put("status", "failed");
                failed = true;
                break;
        }
        if (thrown.isPresent() && result.getStatus() != TestExecutionResult.Status.SUCCESSFUL) {
            Throwable problem = thrown.get();
            String message = problem.getMessage();
            event.put("message", message == null || message.isEmpty() ? problem.getClass().getName() : message);
            event.put("trace", trace(problem));
            String expected = value(problem, "getExpected");
            String actual = value(problem, "getActual");
            if (expected != null && actual != null) {
                event.put("expected", expected).put("actual", actual);
            }
        }
        emit(event);
    }

    private void start(TestIdentifier test) {
        Json event = new Json()
                .put("event", "started")
                .put("id", test.getUniqueId())
                .put("name", test.getDisplayName())
                .put("kind", test.isTest() ? "test" : "suite");
        Optional<String> parent = test.getParentId();
        if (parent.isPresent()) {
            event.put("parent", parent.get());
        }
        Optional<TestSource> source = test.getSource();
        if (source.isPresent() && source.get() instanceof MethodSource) {
            MethodSource method = (MethodSource) source.get();
            event.put("location", new Json().put("class", method.getClassName()).put("method", method.getMethodName()));
        } else if (source.isPresent() && source.get() instanceof ClassSource) {
            event.put("location", new Json().put("class", ((ClassSource) source.get()).getClassName()));
        }
        emit(event);
    }

    private synchronized void emit(Json event) {
        // On a line of its own, whatever a test left on the current one.
        out.print(MARKER + event + "\n");
        out.flush();
    }

    /**
     * What an assertion failure says it expected or got, by {@code method}: a string (JUnit 4's
     * comparison failure) or a value wrapper (opentest4j); null otherwise.
     */
    static String value(Throwable problem, String method) {
        try {
            Method getter = problem.getClass().getMethod(method);
            Object value = getter.invoke(problem);
            if (value == null || value instanceof String) {
                return (String) value;
            }
            Method shown = value.getClass().getMethod("getStringRepresentation");
            Object text = shown.invoke(value);
            return text == null ? null : text.toString();
        } catch (ReflectiveOperationException | RuntimeException e) {
            return null;
        }
    }

    /** The stack trace, at most {@link #TRACE_LINES} lines. */
    static String trace(Throwable problem) {
        StringWriter text = new StringWriter();
        problem.printStackTrace(new PrintWriter(text));
        String[] lines = text.toString().split("\r?\n");
        StringBuilder kept = new StringBuilder();
        for (int i = 0; i < lines.length && i < TRACE_LINES; i++) {
            kept.append(lines[i]).append('\n');
        }
        if (lines.length > TRACE_LINES) {
            kept.append("\t…\n");
        }
        return kept.toString();
    }
}
