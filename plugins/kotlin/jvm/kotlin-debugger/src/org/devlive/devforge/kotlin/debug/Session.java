package org.devlive.devforge.kotlin.debug;

import com.sun.jdi.AbsentInformationException;
import com.sun.jdi.Bootstrap;
import com.sun.jdi.IncompatibleThreadStateException;
import com.sun.jdi.LocalVariable;
import com.sun.jdi.Location;
import com.sun.jdi.ObjectReference;
import com.sun.jdi.ReferenceType;
import com.sun.jdi.StackFrame;
import com.sun.jdi.StringReference;
import com.sun.jdi.ThreadReference;
import com.sun.jdi.VMDisconnectedException;
import com.sun.jdi.Value;
import com.sun.jdi.VirtualMachine;
import com.sun.jdi.connect.AttachingConnector;
import com.sun.jdi.connect.Connector;
import com.sun.jdi.event.BreakpointEvent;
import com.sun.jdi.event.ClassPrepareEvent;
import com.sun.jdi.event.Event;
import com.sun.jdi.event.EventSet;
import com.sun.jdi.event.ExceptionEvent;
import com.sun.jdi.event.LocatableEvent;
import com.sun.jdi.event.StepEvent;
import com.sun.jdi.event.VMDeathEvent;
import com.sun.jdi.event.VMDisconnectEvent;
import com.sun.jdi.event.VMStartEvent;
import com.sun.jdi.request.BreakpointRequest;
import com.sun.jdi.request.ClassPrepareRequest;
import com.sun.jdi.request.EventRequest;
import com.sun.jdi.request.EventRequestManager;
import com.sun.jdi.request.ExceptionRequest;
import com.sun.jdi.request.StepRequest;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.BiConsumer;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** A debugged program: what the IDE asks of it, and what happens in it. All of it stops at once. */
final class Session {
    /** Code that Step Into does not go into. */
    private static final String[] LIBRARIES = {
        "java.*", "javax.*", "jdk.*", "sun.*", "com.sun.*", "kotlin.*", "kotlinx.*",
    };
    /** A step ends after so many lines of inlined code, wherever it is. */
    private static final int MOST_STEPS = 5_000;
    private static final Pattern INSERT = Pattern.compile("\\{([^{}]*)}");

    private static final class Breakpoint {
        final long id;
        final Path path;
        final int line;
        final String condition;
        final String hitCondition;
        final String log;
        final List<BreakpointRequest> requests = new ArrayList<>();
        int hits;

        Breakpoint(long id, Path path, Map<String, Object> asked) {
            this.id = id;
            this.path = path;
            this.line = ((Number) asked.get("line")).intValue();
            this.condition = text(asked.get("condition"));
            this.hitCondition = text(asked.get("hitCondition"));
            this.log = text(asked.get("logMessage"));
        }

        Map<String, Object> told() {
            Map<String, Object> told = new LinkedHashMap<>();
            told.put("id", id);
            told.put("verified", !requests.isEmpty());
            told.put("line", line);
            return told;
        }
    }

    /** A frame is gone once the program's code ran for a value; this finds it again. */
    private static final class Frame {
        final ThreadReference thread;
        final int depth;

        Frame(ThreadReference thread, int depth) {
            this.thread = thread;
            this.depth = depth;
        }

        StackFrame now() throws IncompatibleThreadStateException {
            return thread.frame(depth);
        }
    }

    /** Something with children: a frame's variables, or a value. */
    private static final class Holder {
        final Frame frame;
        final Value value;

        Holder(Frame frame, Value value) {
            this.frame = frame;
            this.value = value;
        }
    }

    /** Where a step began. */
    private static final class Step {
        final int depth;
        final int frames;
        final int line;
        final int inlined;
        int count;

        Step(int depth, int frames, StackFrame from) {
            this.depth = depth;
            this.frames = frames;
            this.line = from.location().lineNumber();
            this.inlined = inlined(from);
        }
    }

    private interface Work<T> {
        T run() throws Exception;
    }

    private final BiConsumer<String, Map<String, Object>> events;
    private final Map<Path, List<Breakpoint>> breakpoints = new HashMap<>();
    private final Map<Path, ClassPrepareRequest> prepares = new HashMap<>();
    private final List<Frame> frames = new ArrayList<>();
    private final List<Holder> holders = new ArrayList<>();
    private VirtualMachine vm;
    private Sources sources = new Sources(List.of());
    private boolean configured;
    private boolean ended;
    private boolean caught;
    private boolean uncaught;
    private long ids;
    private ExceptionEvent thrown;

    Session(BiConsumer<String, Map<String, Object>> events) {
        this.events = events;
    }

    private static String text(Object value) {
        return value == null || value.toString().isBlank() ? null : value.toString();
    }

    synchronized Object answer(String command, Map<String, Object> args) throws Exception {
        switch (command) {
            case "initialize":
                return Map.of(
                        "supportsConfigurationDoneRequest", true,
                        "supportsConditionalBreakpoints", true,
                        "supportsHitConditionalBreakpoints", true,
                        "supportsLogPoints", true,
                        "supportsExceptionInfoRequest", true,
                        "supportsTerminateRequest", true,
                        "supportsEvaluateForHovers", true);
            case "attach":
                attach(args);
                return null;
            case "configurationDone":
                return null;
            case "disconnect":
                if (vm != null && !ended) {
                    end(Boolean.TRUE.equals(args.get("terminateDebuggee")));
                }
                return null;
            default:
        }
        if (vm == null || ended) {
            throw new IllegalStateException("the program has ended");
        }
        switch (command) {
            case "setBreakpoints":
                return setBreakpoints(args);
            case "setExceptionBreakpoints":
                setExceptions(Values.list(args.get("filters")));
                return null;
            case "threads":
                return threads();
            case "stackTrace":
                return stack(args);
            case "scopes":
                holders.add(new Holder(frames.get(index(args.get("frameId"))), null));
                return Map.of("scopes", List.of(Map.of("name", "Locals", "variablesReference", holders.size(), "expensive", false)));
            case "variables":
                return quiet(() -> variables(holders.get(index(args.get("variablesReference")))));
            case "evaluate":
                return quiet(() -> evaluate(args));
            case "exceptionInfo":
                return quiet(this::exception);
            case "continue":
                running();
                vm.resume();
                return Map.of("allThreadsContinued", true);
            case "next":
                return step(args, StepRequest.STEP_OVER);
            case "stepIn":
                return step(args, StepRequest.STEP_INTO);
            case "stepOut":
                return step(args, StepRequest.STEP_OUT);
            case "pause":
                vm.suspend();
                stopped("pause", thread(args), null);
                return null;
            case "terminate":
                end(true);
                return null;
            default:
                throw new UnsupportedOperationException(command);
        }
    }

    /** What follows once the IDE has the answer to {@code command}. */
    synchronized void answered(String command) {
        if (command.equals("attach") && vm != null && !configured) {
            events.accept("initialized", Map.of());
        } else if (command.equals("configurationDone") && !configured && !ended) {
            configured = true;
            vm.resume();
        }
    }

    synchronized void close() {
        if (vm != null && !ended) {
            end(false);
        }
    }

    private void end(boolean stop) {
        ended = true;
        try {
            if (stop) {
                vm.exit(143);
            } else {
                vm.dispose();
            }
        } catch (VMDisconnectedException e) {
            // It ended by itself.
        }
    }

    private void attach(Map<String, Object> args) throws Exception {
        List<Path> roots = new ArrayList<>();
        for (Object root : Values.list(args.get("sources"))) {
            roots.add(Paths.get(root.toString()));
        }
        sources = new Sources(roots);
        AttachingConnector socket = null;
        for (AttachingConnector connector : Bootstrap.virtualMachineManager().attachingConnectors()) {
            if (connector.name().equals("com.sun.jdi.SocketAttach")) {
                socket = connector;
            }
        }
        if (socket == null) {
            throw new IllegalStateException("this JDK cannot attach");
        }
        Map<String, Connector.Argument> how = socket.defaultArguments();
        how.get("hostname").setValue(String.valueOf(args.getOrDefault("hostName", "127.0.0.1")));
        how.get("port").setValue(String.valueOf(args.get("port")));
        how.get("timeout").setValue(String.valueOf(args.getOrDefault("timeout", 30_000)));
        vm = socket.attach(how);
        Thread reader = new Thread(this::listen, "events");
        reader.setDaemon(true);
        reader.start();
    }

    // What happens in the program.

    private void listen() {
        try {
            while (true) {
                EventSet set = vm.eventQueue().remove();
                synchronized (this) {
                    if (!handle(set)) {
                        set.resume();
                    }
                }
            }
        } catch (VMDisconnectedException | InterruptedException e) {
            synchronized (this) {
                ended = true;
            }
            events.accept("terminated", Map.of());
        }
    }

    /** Whether the program stays stopped. */
    private boolean handle(EventSet set) {
        boolean start = false;
        LocatableEvent why = null;
        for (Event event : set) {
            try {
                if (event instanceof VMStartEvent) {
                    start = !configured;
                } else if (event instanceof ClassPrepareEvent) {
                    prepared(((ClassPrepareEvent) event).referenceType());
                } else if (event instanceof BreakpointEvent) {
                    if (stops((BreakpointEvent) event)) {
                        why = (BreakpointEvent) event;
                    }
                } else if (event instanceof StepEvent) {
                    if (arrived((StepEvent) event) && why == null) {
                        why = (StepEvent) event;
                    }
                } else if (event instanceof ExceptionEvent) {
                    if (wanted((ExceptionEvent) event)) {
                        why = (ExceptionEvent) event;
                    }
                } else if (event instanceof VMDeathEvent || event instanceof VMDisconnectEvent) {
                    ended = true;
                }
            } catch (VMDisconnectedException e) {
                throw e;
            } catch (RuntimeException e) {
                System.err.println(Values.reason(e));
            }
        }
        if (why == null) {
            return start;
        }
        clearSteps(why.thread());
        if (why instanceof ExceptionEvent) {
            thrown = (ExceptionEvent) why;
            stopped("exception", why.thread(), thrown.exception().referenceType().name());
        } else {
            stopped(why instanceof StepEvent ? "step" : "breakpoint", why.thread(), null);
        }
        return true;
    }

    private void stopped(String reason, ThreadReference thread, String text) {
        Map<String, Object> body = new LinkedHashMap<>();
        body.put("reason", reason);
        body.put("threadId", thread.uniqueID());
        body.put("allThreadsStopped", true);
        if (text != null) {
            body.put("text", text);
        }
        events.accept("stopped", body);
    }

    private void running() {
        frames.clear();
        holders.clear();
        thrown = null;
    }

    private boolean wanted(ExceptionEvent event) {
        // Libraries throw and catch many of their own; what the JVM's own code catches looks as
        // if nothing did.
        return event.catchLocation() == null && uncaught
                || caught && sources.find(event.location()) != null;
    }

    /** Whether the program stops at a breakpoint: its condition holds, and it is not for a log. */
    private boolean stops(BreakpointEvent event) {
        Breakpoint breakpoint = (Breakpoint) event.request().getProperty("breakpoint");
        Frame frame = new Frame(event.thread(), 0);
        try {
            // A line may have several pieces of code. Those of a loop's are one place to stop at,
            // those of a lambda inlined several times are not.
            if (!(Boolean) event.request().getProperty("first") && inlined(frame.now()) == 0) {
                return false;
            }
            return quiet(() -> {
                if (breakpoint.condition != null
                        && !Values.truth(Expression.evaluate(breakpoint.condition, place(frame)))) {
                    return false;
                }
                breakpoint.hits++;
                if (breakpoint.hitCondition != null
                        && breakpoint.hits != Integer.parseInt(breakpoint.hitCondition.trim())) {
                    return false;
                }
                if (breakpoint.log == null) {
                    return true;
                }
                log(filled(breakpoint.log, frame));
                return false;
            });
        } catch (VMDisconnectedException e) {
            throw e;
        } catch (Exception e) {
            log(Sources.name(breakpoint.path.toString()) + ":" + breakpoint.line + ": " + Values.reason(e));
            return true;
        }
    }

    private void log(String text) {
        events.accept("output", Map.of("category", "console", "output", text + "\n"));
    }

    private String filled(String message, Frame frame) throws Exception {
        StringBuilder out = new StringBuilder();
        Matcher inserts = INSERT.matcher(message);
        while (inserts.find()) {
            Expression.Place place = place(frame);
            String text = Expression.text(Expression.evaluate(inserts.group(1), place), place);
            inserts.appendReplacement(out, Matcher.quoteReplacement(text));
        }
        return inserts.appendTail(out).toString();
    }

    // Breakpoints.

    private Object setBreakpoints(Map<String, Object> args) {
        Path path = Paths.get(String.valueOf(Values.map(args.get("source")).get("path")));
        EventRequestManager manager = vm.eventRequestManager();
        for (Breakpoint old : breakpoints.getOrDefault(path, List.of())) {
            manager.deleteEventRequests(old.requests);
        }
        ClassPrepareRequest before = prepares.remove(path);
        if (before != null) {
            manager.deleteEventRequest(before);
        }
        List<Breakpoint> wanted = new ArrayList<>();
        for (Object asked : Values.list(args.get("breakpoints"))) {
            wanted.add(new Breakpoint(++ids, path, Values.map(asked)));
        }
        breakpoints.put(path, wanted);
        if (!wanted.isEmpty()) {
            ClassPrepareRequest prepare = manager.createClassPrepareRequest();
            // Also the classes that code of the file was inlined into.
            prepare.addSourceNameFilter(Sources.name(path.toString()));
            prepare.setSuspendPolicy(EventRequest.SUSPEND_ALL);
            prepare.enable();
            prepares.put(path, prepare);
            for (ReferenceType type : vm.allClasses()) {
                // The JDK's own have no loader.
                if (type.isPrepared() && type.classLoader() != null) {
                    place(type, path, wanted, false);
                }
            }
        }
        List<Object> told = new ArrayList<>();
        for (Breakpoint breakpoint : wanted) {
            told.add(breakpoint.told());
        }
        return Map.of("breakpoints", told);
    }

    private void prepared(ReferenceType type) {
        for (Map.Entry<Path, List<Breakpoint>> file : breakpoints.entrySet()) {
            place(type, file.getKey(), file.getValue(), true);
        }
    }

    private void place(ReferenceType type, Path path, List<Breakpoint> wanted, boolean tell) {
        String name = Sources.name(path.toString());
        try {
            if (wanted.isEmpty() || !type.sourceNames(null).contains(name)) {
                return;
            }
            String folder = Sources.folder(path);
            for (Breakpoint breakpoint : wanted) {
                Map<com.sun.jdi.Method, Location> firsts = new HashMap<>();
                List<Location> all = new ArrayList<>();
                for (Location location : type.locationsOfLine(null, name, breakpoint.line)) {
                    if (Sources.folder(location).equals(folder)) {
                        firsts.merge(location.method(), location, (a, b) -> a.codeIndex() <= b.codeIndex() ? a : b);
                        all.add(location);
                    }
                }
                boolean known = !breakpoint.requests.isEmpty();
                for (Location location : all) {
                    if (breakpoint.requests.stream().anyMatch(request -> request.location().equals(location))) {
                        continue;
                    }
                    BreakpointRequest request = vm.eventRequestManager().createBreakpointRequest(location);
                    request.setSuspendPolicy(EventRequest.SUSPEND_ALL);
                    request.putProperty("breakpoint", breakpoint);
                    request.putProperty("first", firsts.containsValue(location));
                    request.enable();
                    breakpoint.requests.add(request);
                }
                if (tell && !known && !breakpoint.requests.isEmpty()) {
                    events.accept("breakpoint", Map.of("reason", "changed", "breakpoint", breakpoint.told()));
                }
            }
        } catch (AbsentInformationException e) {
            // Compiled without its lines: nothing to stop at.
        }
    }

    private void setExceptions(List<Object> filters) {
        EventRequestManager manager = vm.eventRequestManager();
        manager.deleteEventRequests(new ArrayList<>(manager.exceptionRequests()));
        caught = filters.contains("caught");
        uncaught = filters.contains("uncaught");
        if (caught || uncaught) {
            ExceptionRequest request = manager.createExceptionRequest(null, caught, uncaught);
            request.setSuspendPolicy(EventRequest.SUSPEND_ALL);
            request.enable();
        }
    }

    // Steps.

    private Object step(Map<String, Object> args, int depth) throws Exception {
        ThreadReference thread = thread(args);
        Step step = new Step(depth, thread.frameCount(), thread.frame(0));
        running();
        askStep(thread, depth, step);
        vm.resume();
        return null;
    }

    private void askStep(ThreadReference thread, int depth, Step step) {
        clearSteps(thread);
        StepRequest request = vm.eventRequestManager().createStepRequest(thread, StepRequest.STEP_LINE, depth);
        if (depth == StepRequest.STEP_INTO) {
            for (String library : LIBRARIES) {
                request.addClassExclusionFilter(library);
            }
        }
        request.addCountFilter(1);
        request.setSuspendPolicy(EventRequest.SUSPEND_ALL);
        request.putProperty("step", step);
        request.enable();
    }

    private void clearSteps(ThreadReference thread) {
        EventRequestManager manager = vm.eventRequestManager();
        for (StepRequest request : new ArrayList<>(manager.stepRequests())) {
            if (request.thread().equals(thread)) {
                manager.deleteEventRequest(request);
            }
        }
    }

    /** Whether the step ends here: not in the middle of a function inlined into the code. */
    private boolean arrived(StepEvent event) {
        Step step = (Step) event.request().getProperty("step");
        boolean goOn = inLibrary(event.location());
        try {
            if (!goOn && step.depth == StepRequest.STEP_OVER && event.thread().frameCount() == step.frames) {
                // The body of an inlined function, and the lambda given to it, are deeper.
                StackFrame now = event.thread().frame(0);
                goOn = inlined(now) > step.inlined || now.location().lineNumber() == step.line;
            }
        } catch (IncompatibleThreadStateException e) {
            // Then it stops here.
        }
        if (goOn && step.count++ < MOST_STEPS) {
            askStep(event.thread(), StepRequest.STEP_OVER, step);
            return false;
        }
        return true;
    }

    /** Whether {@code location} is of a library's function inlined into a class of the project. */
    private boolean inLibrary(Location location) {
        try {
            return sources.find(location) == null
                    && !location.sourceName().equals(location.sourceName("Java"))
                    && location.declaringType().availableStrata().contains("Kotlin");
        } catch (AbsentInformationException e) {
            return false;
        }
    }

    /** How many inlined functions and lambdas the code at {@code frame} is in. */
    private static int inlined(StackFrame frame) {
        try {
            return (int) frame.visibleVariables().stream()
                    .filter(variable -> variable.name().startsWith("$i$"))
                    .count();
        } catch (AbsentInformationException e) {
            return 0;
        }
    }

    // What the program is at.

    private static int index(Object id) {
        return ((Number) id).intValue() - 1;
    }

    private ThreadReference thread(Map<String, Object> args) {
        Object id = args.get("threadId");
        ThreadReference first = null;
        for (ThreadReference thread : vm.allThreads()) {
            if (id != null && thread.uniqueID() == ((Number) id).longValue()) {
                return thread;
            }
            if (first == null || thread.name().equals("main")) {
                first = thread;
            }
        }
        if (first == null) {
            throw new IllegalStateException("no thread");
        }
        return first;
    }

    private Object threads() {
        List<Object> found = new ArrayList<>();
        for (ThreadReference thread : vm.allThreads()) {
            found.add(Map.of("id", thread.uniqueID(), "name", thread.name()));
        }
        return Map.of("threads", found);
    }

    private Object stack(Map<String, Object> args) throws Exception {
        ThreadReference thread = thread(args);
        Object levels = args.get("levels");
        Object from = args.get("startFrame");
        int start = from == null ? 0 : ((Number) from).intValue();
        int count = Math.max(thread.frameCount() - start, 0);
        if (levels != null && ((Number) levels).intValue() > 0) {
            count = Math.min(count, ((Number) levels).intValue());
        }
        List<Object> found = new ArrayList<>();
        int depth = start;
        for (StackFrame frame : thread.frames(start, count)) {
            frames.add(new Frame(thread, depth++));
            Location location = frame.location();
            Map<String, Object> told = new LinkedHashMap<>();
            told.put("id", frames.size());
            told.put("name", Values.simple(location.declaringType().name()) + "." + location.method().name());
            told.put("line", Math.max(location.lineNumber(), 0));
            told.put("column", 1);
            Path path = sources.find(location);
            Map<String, Object> source = new LinkedHashMap<>();
            try {
                source.put("name", location.sourceName());
            } catch (AbsentInformationException e) {
                source.put("name", location.declaringType().name());
            }
            if (path == null) {
                told.put("presentationHint", "subtle");
            } else {
                source.put("path", path.toString());
            }
            told.put("source", source);
            found.add(told);
        }
        return Map.of("stackFrames", found, "totalFrames", thread.frameCount());
    }

    /** The variables of a frame by the names they have in the code. */
    private static Map<String, Value> locals(StackFrame frame) {
        Map<String, Value> found = new LinkedHashMap<>();
        ObjectReference self = frame.thisObject();
        if (self != null) {
            found.put("this", self);
        }
        try {
            for (LocalVariable variable : frame.visibleVariables()) {
                String name = variable.name();
                // The compiler's own marks for inlined functions.
                if (name.startsWith("$i$")) {
                    continue;
                }
                while (name.endsWith("$iv")) {
                    name = name.substring(0, name.length() - 3);
                }
                if (name.startsWith("$this$")) {
                    name = "this@" + name.substring(6);
                }
                found.put(name, frame.getValue(variable));
            }
        } catch (AbsentInformationException e) {
            int number = 0;
            for (Value argument : frame.getArgumentValues()) {
                found.put("arg" + number++, argument);
            }
        }
        return found;
    }

    private static Expression.Place place(Frame frame) throws IncompatibleThreadStateException {
        StackFrame now = frame.now();
        return new Expression.Place(frame.thread, locals(now), now.location().declaringType());
    }

    private Object variables(Holder holder) throws Exception {
        Map<String, Value> parts = holder.value == null
                ? locals(holder.frame.now())
                : Values.children(holder.value, holder.frame.thread);
        List<Object> found = new ArrayList<>();
        for (Map.Entry<String, Value> part : parts.entrySet()) {
            Map<String, Object> told = told(part.getValue(), holder.frame, "value");
            told.put("name", part.getKey());
            if (holder.value == null) {
                told.put("evaluateName", part.getKey());
            }
            found.add(told);
        }
        return Map.of("variables", found);
    }

    private Map<String, Object> told(Value value, Frame frame, String as) {
        Map<String, Object> told = new LinkedHashMap<>();
        told.put(as, Values.show(value, frame.thread));
        told.put("type", Values.type(value));
        int reference = 0;
        if (Values.hasChildren(value)) {
            holders.add(new Holder(frame, value));
            reference = holders.size();
        }
        told.put("variablesReference", reference);
        return told;
    }

    private Object evaluate(Map<String, Object> args) throws Exception {
        Object id = args.get("frameId");
        if (id == null) {
            throw new IllegalStateException("the program is running");
        }
        Frame frame = frames.get(index(id));
        Value value = Expression.evaluate(String.valueOf(args.get("expression")), place(frame));
        return told(value, frame, "result");
    }

    private Object exception() throws Exception {
        if (thrown == null) {
            throw new IllegalStateException("no exception");
        }
        Map<String, Object> told = new LinkedHashMap<>();
        told.put("exceptionId", thrown.exception().referenceType().name());
        Value message = Values.call(
                thrown.exception(), "getMessage", "()Ljava/lang/String;", thrown.thread(), List.of());
        if (message != null) {
            told.put("description", ((StringReference) message).value());
        }
        told.put("breakMode", thrown.catchLocation() == null ? "unhandled" : "always");
        return told;
    }

    /**
     * Does {@code work}, which may run code of the program, without stopping in that code: the
     * thread would wait for this one and this one for it.
     */
    private <T> T quiet(Work<T> work) throws Exception {
        EventRequestManager manager = vm.eventRequestManager();
        Set<EventRequest> paused = new HashSet<>();
        for (List<? extends EventRequest> all :
                List.of(manager.breakpointRequests(), manager.classPrepareRequests(), manager.exceptionRequests())) {
            for (EventRequest request : all) {
                if (request.isEnabled()) {
                    request.disable();
                    paused.add(request);
                }
            }
        }
        int before = vm.allClasses().size();
        try {
            return work.run();
        } finally {
            if (!ended) {
                paused.forEach(EventRequest::enable);
                List<ReferenceType> now = vm.allClasses();
                if (now.size() != before) {
                    for (ReferenceType type : now) {
                        if (type.isPrepared() && type.classLoader() != null) {
                            prepared(type);
                        }
                    }
                }
            }
        }
    }
}
