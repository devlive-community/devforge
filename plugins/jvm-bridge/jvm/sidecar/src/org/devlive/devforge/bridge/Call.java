package org.devlive.devforge.bridge;

/** One request a service is answering. */
public interface Call {
    /** Whether the caller gave up on it; long work checks this and stops. */
    boolean cancelled();

    /** Sends the caller a notification about this call ({@code $/progress}, {@code $/log}...). */
    void notify(String method, Object params);

    /** A line for the IDE's log: {@code level} is debug, info, warn or error. */
    default void log(String level, String text) {
        notify("$/log", java.util.Map.of("level", level, "text", text));
    }
}
