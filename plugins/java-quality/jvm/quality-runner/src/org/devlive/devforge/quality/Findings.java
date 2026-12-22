package org.devlive.devforge.quality;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.Function;

/**
 * Checks with one tool, for {@link QualityService}: it is loaded beside the tool, apart from the
 * service, so only the JDK's own types go between them.
 */
public final class Findings implements Function<Map<String, List<String>>, List<Map<String, Object>>> {
    @Override
    public List<Map<String, Object>> apply(Map<String, List<String>> values) {
        List<Map<String, Object>> findings = new ArrayList<>();
        try {
            Job.of(values).check(values.get("tool").get(0), finding -> findings.add(Map.of(
                    "line", finding.line(),
                    "column", finding.column(),
                    "message", Finding.oneLine(finding.message()),
                    "code", finding.rule())));
        } catch (Exception failure) {
            throw new IllegalStateException(failure.getMessage(), failure);
        }
        return findings;
    }
}
