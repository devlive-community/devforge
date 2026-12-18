package org.devlive.devforge.gradle.bridge;

import java.io.File;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

import org.devlive.devforge.bridge.BridgeException;
import org.devlive.devforge.bridge.Call;
import org.gradle.tooling.CancellationTokenSource;
import org.gradle.tooling.GradleConnectionException;
import org.gradle.tooling.GradleConnector;
import org.gradle.tooling.ModelBuilder;
import org.gradle.tooling.ProjectConnection;
import org.gradle.tooling.BuildCancelledException;
import org.gradle.tooling.model.GradleModuleVersion;
import org.gradle.tooling.model.GradleProject;
import org.gradle.tooling.model.GradleTask;
import org.gradle.tooling.model.build.BuildEnvironment;
import org.gradle.tooling.model.idea.IdeaContentRoot;
import org.gradle.tooling.model.idea.IdeaDependency;
import org.gradle.tooling.model.idea.IdeaModule;
import org.gradle.tooling.model.idea.IdeaModuleDependency;
import org.gradle.tooling.model.idea.IdeaProject;
import org.gradle.tooling.model.idea.IdeaSingleEntryLibraryDependency;
import org.gradle.tooling.model.idea.IdeaSourceDirectory;

/**
 * Reads a Gradle build through the Tooling API's {@code IdeaProject} model: its modules (one
 * per Gradle project), their content roots with source, test, resource and excluded folders,
 * build folder, language level, tasks (name, path, group, description) and dependencies (other
 * modules, and libraries with their coordinates, jar, sources and javadoc, by scope).
 *
 * <p>Asked with {@code project} (the build's folder) and optionally {@code gradleHome} (a Gradle
 * installation; the build's wrapper otherwise), {@code javaHome} (the JDK Gradle runs on),
 * {@code offline} and {@code arguments}. Answers {@code {gradleVersion, javaHome?, languageLevel?,
 * modules: [...]}}, paths as plain absolute paths. Gradle's output becomes log lines of the call.
 */
final class Importer {
    private final Map<String, Object> params;
    private final Call call;

    Importer(Map<String, Object> params, Call call) {
        this.params = params;
        this.call = call;
    }

    private String text(String name) {
        Object value = params.get(name);
        return value instanceof String && !((String) value).isEmpty() ? (String) value : null;
    }

    Map<String, Object> run() throws BridgeException {
        String project = text("project");
        if (project == null || !new File(project).isDirectory()) {
            throw new BridgeException("gradle.project-missing").with("dir", String.valueOf(project));
        }
        GradleConnector connector = GradleConnector.newConnector().forProjectDirectory(new File(project));
        String home = text("gradleHome");
        if (home != null) {
            connector.useInstallation(new File(home));
        }
        CancellationTokenSource cancel = GradleConnector.newCancellationTokenSource();
        Thread watch = new Thread(() -> {
            while (!Thread.currentThread().isInterrupted()) {
                if (call.cancelled()) {
                    cancel.cancel();
                    return;
                }
                try {
                    Thread.sleep(200);
                } catch (InterruptedException e) {
                    return;
                }
            }
        }, "gradle-import-cancel");
        watch.setDaemon(true);
        watch.start();
        try (ProjectConnection connection = connector.connect()) {
            List<String> arguments = new ArrayList<>();
            if (Boolean.TRUE.equals(params.get("offline"))) {
                arguments.add("--offline");
            }
            Object extra = params.get("arguments");
            if (extra instanceof List) {
                for (Object argument : (List<?>) extra) {
                    arguments.add(String.valueOf(argument));
                }
            }
            String javaHome = text("javaHome");
            BuildEnvironment environment = configure(connection.model(BuildEnvironment.class), javaHome, arguments, cancel).get();
            IdeaProject idea = configure(connection.model(IdeaProject.class), javaHome, arguments, cancel).get();
            Map<String, Object> answer = new LinkedHashMap<>();
            answer.put("gradleVersion", environment.getGradle().getGradleVersion());
            answer.put("javaHome", environment.getJava().getJavaHome().getAbsolutePath());
            String level = level(idea);
            if (level != null) {
                answer.put("languageLevel", level);
            }
            List<Object> modules = new ArrayList<>();
            for (IdeaModule module : idea.getModules()) {
                modules.add(module(module));
            }
            answer.put("modules", modules);
            return answer;
        } catch (BuildCancelledException e) {
            throw new BridgeException("task.cancelled");
        } catch (GradleConnectionException | IllegalStateException e) {
            if (call.cancelled()) {
                throw new BridgeException("task.cancelled");
            }
            throw new BridgeException("gradle.import-failed").with("reason", reason(e));
        } finally {
            watch.interrupt();
        }
    }

    private <T> ModelBuilder<T> configure(ModelBuilder<T> builder, String javaHome, List<String> arguments,
            CancellationTokenSource cancel) {
        if (javaHome != null) {
            builder.setJavaHome(new File(javaHome));
        }
        if (!arguments.isEmpty()) {
            builder.withArguments(arguments);
        }
        LogLines lines = new LogLines(call);
        builder.setStandardOutput(lines);
        builder.setStandardError(lines);
        builder.withCancellationToken(cancel.token());
        org.gradle.tooling.ProgressListener progress = event -> call.notify("$/progress", Map.of("text", event.getDescription()));
        builder.addProgressListener(progress);
        return builder;
    }

    /** The innermost cause's message, which says what went wrong in the build. */
    static String reason(Throwable problem) {
        Throwable cause = problem;
        String message = problem.getMessage();
        while (cause.getCause() != null && cause.getCause() != cause) {
            cause = cause.getCause();
            if (cause.getMessage() != null && !cause.getMessage().isEmpty()) {
                message = cause.getMessage();
            }
        }
        return message == null ? problem.getClass().getName() : message;
    }

    private static String level(IdeaProject idea) {
        try {
            if (idea.getJavaLanguageSettings() != null && idea.getJavaLanguageSettings().getLanguageLevel() != null) {
                return idea.getJavaLanguageSettings().getLanguageLevel().getMajorVersion();
            }
        } catch (RuntimeException e) {
            // An older Gradle without Java language settings.
        }
        return null;
    }

    private static String path(File file) {
        return file == null ? null : file.getAbsolutePath();
    }

    private static Map<String, Object> module(IdeaModule module) {
        Map<String, Object> out = new LinkedHashMap<>();
        out.put("name", module.getName());
        GradleProject gradle = module.getGradleProject();
        out.put("path", gradle.getPath());
        out.put("dir", path(gradle.getProjectDirectory()));
        try {
            out.put("buildDir", path(gradle.getBuildDirectory()));
        } catch (RuntimeException e) {
            // Older Gradle: the build folder is not known; the convention applies.
        }
        try {
            if (module.getJavaLanguageSettings() != null && module.getJavaLanguageSettings().getLanguageLevel() != null) {
                out.put("languageLevel", module.getJavaLanguageSettings().getLanguageLevel().getMajorVersion());
            }
        } catch (RuntimeException e) {
            // Older Gradle.
        }
        List<Object> roots = new ArrayList<>();
        for (IdeaContentRoot root : module.getContentRoots()) {
            Map<String, Object> content = new LinkedHashMap<>();
            content.put("path", path(root.getRootDirectory()));
            List<Object> folders = new ArrayList<>();
            folders(folders, root.getSourceDirectories(), "main");
            folders(folders, root.getTestDirectories(), "test");
            try {
                folders(folders, root.getResourceDirectories(), "resources");
                folders(folders, root.getTestResourceDirectories(), "test-resources");
            } catch (RuntimeException e) {
                // Older Gradle lists resources with the sources.
            }
            content.put("sourceRoots", folders);
            List<Object> excluded = new ArrayList<>();
            for (File dir : root.getExcludeDirectories()) {
                excluded.add(path(dir));
            }
            content.put("excluded", excluded);
            roots.add(content);
        }
        out.put("contentRoots", roots);
        out.put("tasks", tasks(gradle));
        List<Object> dependencies = new ArrayList<>();
        for (IdeaDependency dependency : module.getDependencies()) {
            Map<String, Object> entry = new LinkedHashMap<>();
            entry.put("scope", dependency.getScope() == null ? "COMPILE" : dependency.getScope().getScope());
            if (dependency instanceof IdeaModuleDependency) {
                entry.put("kind", "module");
                entry.put("name", ((IdeaModuleDependency) dependency).getTargetModuleName());
            } else if (dependency instanceof IdeaSingleEntryLibraryDependency) {
                IdeaSingleEntryLibraryDependency library = (IdeaSingleEntryLibraryDependency) dependency;
                entry.put("kind", "library");
                entry.put("file", path(library.getFile()));
                entry.put("source", path(library.getSource()));
                entry.put("javadoc", path(library.getJavadoc()));
                GradleModuleVersion version = library.getGradleModuleVersion();
                if (version != null) {
                    entry.put("group", version.getGroup());
                    entry.put("artifact", version.getName());
                    entry.put("version", version.getVersion());
                }
            } else {
                continue;
            }
            dependencies.add(entry);
        }
        out.put("dependencies", dependencies);
        return out;
    }

    /** The project's own tasks; the group and description where Gradle has them. */
    private static List<Object> tasks(GradleProject gradle) {
        List<Object> out = new ArrayList<>();
        for (GradleTask task : gradle.getTasks()) {
            Map<String, Object> entry = new LinkedHashMap<>();
            entry.put("name", task.getName());
            entry.put("path", task.getPath());
            try {
                if (task.getGroup() != null && !task.getGroup().isEmpty()) {
                    entry.put("group", task.getGroup());
                }
            } catch (RuntimeException e) {
                // Older Gradle without task groups.
            }
            if (task.getDescription() != null && !task.getDescription().isEmpty()) {
                entry.put("description", task.getDescription());
            }
            out.add(entry);
        }
        return out;
    }

    private static void folders(List<Object> out, Iterable<? extends IdeaSourceDirectory> dirs, String kind) {
        if (dirs == null) {
            return;
        }
        for (IdeaSourceDirectory dir : dirs) {
            Map<String, Object> folder = new LinkedHashMap<>();
            folder.put("path", path(dir.getDirectory()));
            folder.put("kind", kind);
            if (dir.isGenerated()) {
                folder.put("generated", true);
            }
            out.add(folder);
        }
    }

    /** Gradle's output, a line at a time, as log lines of the call. */
    private static final class LogLines extends OutputStream {
        private final Call call;
        private final StringBuilder line = new StringBuilder();
        private final java.io.ByteArrayOutputStream bytes = new java.io.ByteArrayOutputStream();

        LogLines(Call call) {
            this.call = call;
        }

        @Override
        public synchronized void write(int b) {
            if (b == '\n') {
                line.append(bytes.toString(StandardCharsets.UTF_8));
                bytes.reset();
                call.log("info", line.toString());
                line.setLength(0);
            } else if (b != '\r') {
                bytes.write(b);
            }
        }
    }
}
