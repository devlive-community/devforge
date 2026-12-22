package org.devlive.devforge.quality;

import java.nio.file.Path;

/** What a tool complains about: a place in a file, how bad it is, its words and its rule. */
record Finding(Path file, int line, int column, boolean error, String message, String rule) {
    /** The line of the console the IDE reads it from. */
    String text() {
        return file + ":" + Math.max(line, 1) + ":" + Math.max(column, 1) + ": "
                + (error ? "error" : "warning") + ": " + oneLine(message) + " [" + rule + "]";
    }

    static String oneLine(String message) {
        return message == null ? "" : message.strip().replaceAll("\\s+", " ");
    }
}
