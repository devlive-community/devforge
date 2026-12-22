package org.devlive.devforge.quality;

import java.io.File;
import java.nio.file.Path;
import java.util.function.Consumer;
import java.util.stream.Collectors;
import java.util.stream.Stream;

import net.sourceforge.pmd.PMDConfiguration;
import net.sourceforge.pmd.PmdAnalysis;
import net.sourceforge.pmd.lang.rule.RulePriority;
import net.sourceforge.pmd.reporting.Report;
import net.sourceforge.pmd.reporting.RuleViolation;

/** PMD, with the project's rule set or its quick start rules. */
final class PmdTool {
    private PmdTool() {}

    static void check(Job job, Consumer<Finding> found) throws Exception {
        PMDConfiguration configuration = new PMDConfiguration();
        configuration.addRuleSet(job.rules().isEmpty() ? "rulesets/java/quickstart.xml" : job.rules());
        configuration.setIgnoreIncrementalAnalysis(true);
        String classes = Stream.concat(job.classes().stream(), job.libraries().stream())
                .map(Path::toString)
                .collect(Collectors.joining(File.pathSeparator));
        if (!classes.isEmpty()) {
            configuration.prependAuxClasspath(classes);
        }
        try (PmdAnalysis analysis = PmdAnalysis.create(configuration)) {
            if (analysis.getRulesets().isEmpty()) {
                throw new IllegalStateException("no rules in " + job.rules());
            }
            for (Path file : job.files()) {
                analysis.files().addFile(file);
            }
            Report report = analysis.performAnalysisAndCollectReport();
            for (RuleViolation violation : report.getViolations()) {
                found.accept(new Finding(
                        Path.of(violation.getFileId().getAbsolutePath()),
                        violation.getBeginLine(),
                        violation.getBeginColumn(),
                        violation.getRule().getPriority() == RulePriority.HIGH,
                        violation.getDescription(),
                        violation.getRule().getName()));
            }
            for (Report.ProcessingError error : report.getProcessingErrors()) {
                found.accept(new Finding(
                        Path.of(error.getFileId().getAbsolutePath()), 1, 1, true, error.getMsg(), "PMD"));
            }
        }
    }
}
