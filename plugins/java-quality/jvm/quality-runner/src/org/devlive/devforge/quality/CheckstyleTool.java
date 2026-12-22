package org.devlive.devforge.quality;

import java.io.File;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.function.Consumer;

import com.puppycrawl.tools.checkstyle.Checker;
import com.puppycrawl.tools.checkstyle.ConfigurationLoader;
import com.puppycrawl.tools.checkstyle.api.AuditEvent;
import com.puppycrawl.tools.checkstyle.api.AuditListener;
import com.puppycrawl.tools.checkstyle.api.Configuration;
import com.puppycrawl.tools.checkstyle.api.SeverityLevel;

/** Checkstyle, with the project's configuration or one it brings. */
final class CheckstyleTool {
    private CheckstyleTool() {}

    static void check(Job job, Consumer<Finding> found) throws Exception {
        Path rules = Path.of(job.rules());
        String folder = Files.isRegularFile(rules) ? rules.toAbsolutePath().getParent().toString() : "";
        // The properties builds and editors define for a configuration; Java's own otherwise.
        Configuration configuration = ConfigurationLoader.loadConfiguration(
                job.rules(),
                name -> switch (name) {
                    case "config_loc", "checkstyle.config.loc", "samedir" -> folder;
                    case "basedir", "project_loc", "workspace_loc" -> job.project().toString();
                    default -> System.getProperty(name);
                },
                ConfigurationLoader.IgnoredModulesOptions.OMIT);
        Checker checker = new Checker();
        try {
            checker.setModuleClassLoader(Checker.class.getClassLoader());
            checker.configure(configuration);
            checker.addListener(new Listener(found));
            List<File> files = job.files().stream().map(Path::toFile).toList();
            checker.process(files);
        } finally {
            checker.destroy();
        }
    }

    private record Listener(Consumer<Finding> found) implements AuditListener {
        @Override
        public void auditStarted(AuditEvent event) {}

        @Override
        public void auditFinished(AuditEvent event) {}

        @Override
        public void fileStarted(AuditEvent event) {}

        @Override
        public void fileFinished(AuditEvent event) {}

        @Override
        public void addError(AuditEvent event) {
            if (event.getSeverityLevel() == SeverityLevel.IGNORE) {
                return;
            }
            String source = event.getSourceName();
            String rule = source.substring(source.lastIndexOf('.') + 1);
            found.accept(new Finding(
                    Path.of(event.getFileName()),
                    event.getLine(),
                    event.getColumn(),
                    event.getSeverityLevel() == SeverityLevel.ERROR,
                    event.getMessage(),
                    rule.endsWith("Check") ? rule.substring(0, rule.length() - 5) : rule));
        }

        @Override
        public void addException(AuditEvent event, Throwable failure) {
            found.accept(new Finding(
                    Path.of(event.getFileName()), 1, 1, true, String.valueOf(failure.getMessage()), "Checkstyle"));
        }
    }
}
