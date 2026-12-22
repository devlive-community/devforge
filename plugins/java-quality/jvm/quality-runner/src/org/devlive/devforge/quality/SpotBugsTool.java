package org.devlive.devforge.quality;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.function.Consumer;

import edu.umd.cs.findbugs.BugCollectionBugReporter;
import edu.umd.cs.findbugs.BugInstance;
import edu.umd.cs.findbugs.DetectorFactoryCollection;
import edu.umd.cs.findbugs.FindBugs2;
import edu.umd.cs.findbugs.Priorities;
import edu.umd.cs.findbugs.Project;
import edu.umd.cs.findbugs.SourceLineAnnotation;
import edu.umd.cs.findbugs.config.UserPreferences;

/** SpotBugs, on the compiled classes, less what the project's exclude filter names. */
final class SpotBugsTool {
    private SpotBugsTool() {}

    static void check(Job job, Consumer<Finding> found) throws Exception {
        if (job.classes().isEmpty()) {
            return;
        }
        try (Project project = new Project(); FindBugs2 engine = new FindBugs2()) {
            job.classes().forEach(classes -> project.addFile(classes.toString()));
            job.libraries().forEach(library -> project.addAuxClasspathEntry(library.toString()));
            BugCollectionBugReporter reporter = new BugCollectionBugReporter(project);
            reporter.setPriorityThreshold(Priorities.NORMAL_PRIORITY);
            engine.setProject(project);
            engine.setBugReporter(reporter);
            engine.setDetectorFactoryCollection(DetectorFactoryCollection.instance());
            engine.setUserPreferences(UserPreferences.createDefaultUserPreferences());
            if (!job.rules().isEmpty()) {
                engine.addFilter(job.rules(), false);
            }
            engine.execute();
            for (BugInstance bug : reporter.getBugCollection()) {
                SourceLineAnnotation place = bug.getPrimarySourceLineAnnotation();
                Path file = source(job, place);
                if (file != null) {
                    found.accept(new Finding(
                            file,
                            place.getStartLine(),
                            1,
                            bug.getPriority() == Priorities.HIGH_PRIORITY,
                            bug.getMessageWithoutPrefix(),
                            bug.getBugPattern().getType()));
                }
            }
        }
    }

    /** The source file of {@code place}; none for a class generated without one in the project. */
    private static Path source(Job job, SourceLineAnnotation place) {
        if (place == null || !place.isSourceFileKnown()) {
            return null;
        }
        return job.sources().stream()
                .map(root -> root.resolve(place.getSourcePath()))
                .filter(Files::isRegularFile)
                .findFirst()
                .orElse(null);
    }
}
