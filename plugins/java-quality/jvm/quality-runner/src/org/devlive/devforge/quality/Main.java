package org.devlive.devforge.quality;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Checks a project with one tool and prints each finding on a line of its own. Its arguments are
 * the tool ({@code checkstyle}, {@code pmd} or {@code spotbugs}), its name and version to show, and
 * a file saying what to check, lines of {@code key=value} (see {@link Job}).
 *
 * <p>Findings do not fail it: the other tools still run. A tool that cannot run does.
 */
public final class Main {
    private Main() {}

    public static void main(String[] arguments) throws Exception {
        Map<String, List<String>> values = new LinkedHashMap<>();
        for (String line : Files.readAllLines(Path.of(arguments[2]))) {
            int at = line.indexOf('=');
            if (at > 0) {
                values.computeIfAbsent(line.substring(0, at), key -> new ArrayList<>())
                        .add(line.substring(at + 1));
            }
        }
        System.out.println(arguments[1]);
        int[] count = {0};
        try {
            Job.of(values).check(arguments[0], finding -> {
                count[0]++;
                System.out.println(finding.text());
            });
        } catch (Exception | LinkageError failure) {
            Throwable cause = failure;
            while (cause.getCause() != null) {
                cause = cause.getCause();
            }
            System.err.println(arguments[1] + ": " + failure.getMessage()
                    + (cause == failure ? "" : " (" + cause.getMessage() + ")"));
            System.exit(1);
        }
        System.out.println(arguments[1] + ": " + count[0]);
        System.exit(0);
    }
}
