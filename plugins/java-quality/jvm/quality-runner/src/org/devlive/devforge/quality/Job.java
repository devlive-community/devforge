package org.devlive.devforge.quality;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;

/**
 * What a tool is asked to check: its rules, the sources, and for a tool that reads classes where
 * they are.
 *
 * @param project the project's folder
 * @param rules the rules' file, or the name of rules the tool brings; empty for its own default
 * @param sources source files, or folders of them
 * @param classes folders of compiled classes
 * @param libraries what those are compiled against
 */
record Job(Path project, String rules, List<Path> sources, List<Path> classes, List<Path> libraries) {
    static Job of(Map<String, List<String>> values) {
        return new Job(
                Path.of(first(values, "project")),
                first(values, "rules"),
                paths(values, "source"),
                paths(values, "classes"),
                paths(values, "library"));
    }

    private static String first(Map<String, List<String>> values, String key) {
        return values.getOrDefault(key, List.of("")).get(0);
    }

    private static List<Path> paths(Map<String, List<String>> values, String key) {
        return values.getOrDefault(key, List.of()).stream()
                .map(Path::of)
                .filter(Files::exists)
                .toList();
    }

    /** The Java files among the sources. */
    List<Path> files() throws java.io.IOException {
        List<Path> files = new ArrayList<>();
        for (Path source : sources) {
            try (var walk = Files.walk(source)) {
                walk.filter(path -> path.toString().endsWith(".java") && Files.isRegularFile(path))
                        .sorted()
                        .forEach(files::add);
            }
        }
        return files;
    }

    /** Checks with the tool named {@code tool}, telling {@code found} each finding. */
    void check(String tool, Consumer<Finding> found) throws Exception {
        switch (tool) {
            case "checkstyle" -> CheckstyleTool.check(this, found);
            case "pmd" -> PmdTool.check(this, found);
            case "spotbugs" -> SpotBugsTool.check(this, found);
            default -> throw new IllegalArgumentException("no tool " + tool);
        }
    }
}
