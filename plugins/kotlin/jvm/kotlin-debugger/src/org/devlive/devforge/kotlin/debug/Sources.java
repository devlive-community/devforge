package org.devlive.devforge.kotlin.debug;

import com.sun.jdi.AbsentInformationException;
import com.sun.jdi.Location;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.FileVisitResult;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.SimpleFileVisitor;
import java.nio.file.attribute.BasicFileAttributes;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * The project's Kotlin and Java files. Kotlin files need not lie in the folder of their package,
 * so files are found by their name and the package they declare.
 */
final class Sources {
    private static final Pattern PACKAGE =
            Pattern.compile("^\\s*package\\s+([\\w.`]+(?:\\s*\\.\\s*[\\w`]+)*)", Pattern.MULTILINE);

    private static final class Source {
        final Path path;
        final String folder;

        Source(Path path, String folder) {
            this.path = path;
            this.folder = folder;
        }
    }

    private final Map<String, List<Source>> byName = new HashMap<>();

    Sources(List<Path> roots) {
        for (Path root : roots) {
            try {
                Files.walkFileTree(root, new SimpleFileVisitor<>() {
                    @Override
                    public FileVisitResult visitFile(Path file, BasicFileAttributes attributes) {
                        add(file);
                        return FileVisitResult.CONTINUE;
                    }

                    @Override
                    public FileVisitResult visitFileFailed(Path file, IOException error) {
                        return FileVisitResult.CONTINUE;
                    }
                });
            } catch (IOException e) {
                System.err.println(root + ": " + e);
            }
        }
    }

    private void add(Path file) {
        String name = file.getFileName().toString();
        if (name.endsWith(".kt") || name.endsWith(".java")) {
            byName.computeIfAbsent(name, key -> new ArrayList<>()).add(new Source(file, folder(file)));
        }
    }

    /** The package that {@code file} declares, as a folder: {@code com/example}. */
    static String folder(Path file) {
        try {
            String text = new String(Files.readAllBytes(file), StandardCharsets.UTF_8);
            // A comment before it may hold the word.
            Matcher found = PACKAGE.matcher(text.replaceAll("(?s)/\\*.*?\\*/", ""));
            return found.find() ? found.group(1).replaceAll("[`\\s]", "").replace('.', '/') : "";
        } catch (IOException e) {
            return "";
        }
    }

    /** The folder of the package that holds {@code location}. */
    static String folder(Location location) throws AbsentInformationException {
        // For Kotlin the path is that of the class, `com/example/MainKt`, for Java of the file.
        String path = location.sourcePath().replace('\\', '/');
        int slash = path.lastIndexOf('/');
        return slash < 0 ? "" : path.substring(0, slash);
    }

    /** The project's file with {@code location}, or null. */
    Path find(Location location) {
        try {
            String folder = folder(location);
            for (Source source : byName.getOrDefault(location.sourceName(), List.of())) {
                if (source.folder.equals(folder)) {
                    return source.path;
                }
            }
        } catch (AbsentInformationException e) {
            // Compiled without its lines.
        }
        return null;
    }

    static String name(String path) {
        return Paths.get(path).getFileName().toString();
    }
}
