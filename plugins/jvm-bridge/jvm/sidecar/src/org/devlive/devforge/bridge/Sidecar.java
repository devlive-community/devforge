package org.devlive.devforge.bridge;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * The JSON-RPC 2.0 server the IDE's JVM Bridge plugin talks to over the sidecar's standard
 * streams. Requests run on threads of their own; {@code $/cancel {id}} marks one cancelled;
 * the {@code exit} notification, a {@code bridge/shutdown} request or the end of the input stops
 * the sidecar.
 *
 * <p>Errors go back as JSON-RPC errors whose {@code data} is {@code {code, params}}: a service's
 * {@link BridgeException} as it is, {@code bridge.method-unknown {method}} for a method no
 * service answers, {@code bridge.params-invalid {reason}} for params that are not an object, and
 * {@code bridge.failed {type, message}} for anything else (logged with its stack trace).
 */
public final class Sidecar {
    static final int METHOD_NOT_FOUND = -32601;
    static final int INVALID_PARAMS = -32602;
    static final int APPLICATION = -32000;
    static final int CANCELLED = -32800;

    private final InputStream in;
    private final OutputStream out;
    private final Map<String, BridgeService> services;
    private final Map<Object, AtomicBoolean> running = new ConcurrentHashMap<>();
    private final ExecutorService workers = Executors.newCachedThreadPool(task -> {
        Thread thread = new Thread(task, "bridge-call");
        thread.setDaemon(true);
        return thread;
    });
    private volatile boolean stopping;

    public Sidecar(InputStream in, OutputStream out, Map<String, BridgeService> services) {
        this.in = in;
        this.out = out;
        this.services = services;
    }

    /** Serves until told to stop or the input ends. */
    public void serve() throws IOException {
        while (!stopping) {
            String frame = Framing.read(in);
            if (frame == null) {
                break;
            }
            Object message;
            try {
                message = Json.parse(frame);
            } catch (IllegalArgumentException bad) {
                log("error", "unreadable message: " + bad.getMessage());
                continue;
            }
            if (!(message instanceof Map<?, ?> map)) {
                continue;
            }
            dispatch(map);
        }
        workers.shutdownNow();
    }

    private void dispatch(Map<?, ?> message) {
        Object method = message.get("method");
        Object id = message.get("id");
        Object params = message.get("params");
        if (!(method instanceof String name)) {
            return;
        }
        if (id == null) {
            notification(name, params);
            return;
        }
        if (name.equals("bridge/shutdown")) {
            stopping = true;
            respond(id, null);
            return;
        }
        AtomicBoolean cancelled = new AtomicBoolean();
        running.put(id, cancelled);
        workers.execute(() -> {
            try {
                answer(id, name, params, cancelled);
            } finally {
                running.remove(id);
            }
        });
    }

    private void notification(String method, Object params) {
        switch (method) {
            case "exit" -> {
                stopping = true;
                try {
                    in.close();
                } catch (IOException ignored) {
                    // Stopping anyway.
                }
            }
            case "$/cancel" -> {
                if (params instanceof Map<?, ?> map) {
                    AtomicBoolean flag = running.get(normalize(map.get("id")));
                    if (flag != null) {
                        flag.set(true);
                    }
                }
            }
            default -> {
                // Unknown notifications are ignored, as JSON-RPC asks.
            }
        }
    }

    /** Ids compare as the parser reads them: whole numbers as {@code Long}. */
    private static Object normalize(Object id) {
        return id instanceof Number n && !(id instanceof Double) ? Long.valueOf(n.longValue()) : id;
    }

    private void answer(Object id, String method, Object params, AtomicBoolean cancelled) {
        int slash = method.indexOf('/');
        BridgeService service = slash < 0 ? null : services.get(method.substring(0, slash));
        if (service == null) {
            error(id, METHOD_NOT_FOUND, "bridge.method-unknown", Map.of("method", method));
            return;
        }
        Map<String, Object> args;
        if (params == null) {
            args = Map.of();
        } else if (params instanceof Map<?, ?> map) {
            args = new LinkedHashMap<>();
            map.forEach((k, v) -> args.put(String.valueOf(k), v));
        } else {
            error(id, INVALID_PARAMS, "bridge.params-invalid", Map.of("reason", "params is not an object"));
            return;
        }
        Call call = new Call() {
            @Override
            public boolean cancelled() {
                return cancelled.get();
            }

            @Override
            public void notify(String name, Object data) {
                Map<String, Object> wrapped = new LinkedHashMap<>();
                wrapped.put("id", id);
                wrapped.put("data", data);
                send(Map.of("jsonrpc", "2.0", "method", name, "params", wrapped));
            }
        };
        try {
            Object result = service.call(method.substring(slash + 1), args, call);
            if (cancelled.get()) {
                cancelledError(id);
            } else {
                respond(id, result);
            }
        } catch (BridgeException failure) {
            error(id, APPLICATION, failure.code(), failure.params());
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
            cancelledError(id);
        } catch (Exception | LinkageError failure) {
            StringWriter trace = new StringWriter();
            failure.printStackTrace(new PrintWriter(trace));
            log("error", method + " failed: " + trace);
            String message = failure.getMessage() == null ? "" : failure.getMessage();
            error(id, APPLICATION, "bridge.failed",
                    Map.of("type", failure.getClass().getName(), "message", message));
        }
    }

    private void respond(Object id, Object result) {
        Map<String, Object> message = new LinkedHashMap<>();
        message.put("jsonrpc", "2.0");
        message.put("id", id);
        message.put("result", result);
        send(message);
    }

    private void cancelledError(Object id) {
        Map<String, Object> error = new LinkedHashMap<>();
        error.put("code", CANCELLED);
        error.put("message", "cancelled");
        send(Map.of("jsonrpc", "2.0", "id", id, "error", error));
    }

    private void error(Object id, int code, String what, Map<String, Object> params) {
        Map<String, Object> error = new LinkedHashMap<>();
        error.put("code", code);
        error.put("message", what);
        error.put("data", Map.of("code", what, "params", params));
        send(Map.of("jsonrpc", "2.0", "id", id, "error", error));
    }

    /** Sends a log line to the IDE. */
    void log(String level, String text) {
        send(Map.of("jsonrpc", "2.0", "method", "$/log",
                "params", Map.of("level", level, "text", text)));
    }

    private void send(Map<String, Object> message) {
        String text = Json.write(message);
        synchronized (out) {
            try {
                Framing.write(out, text);
            } catch (IOException gone) {
                // The IDE closed the stream; reading ends soon.
                stopping = true;
            }
        }
    }

    /** The names of the services, sorted. */
    public List<String> serviceNames() {
        return services.keySet().stream().sorted().toList();
    }
}
