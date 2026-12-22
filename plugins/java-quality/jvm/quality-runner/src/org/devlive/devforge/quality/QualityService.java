package org.devlive.devforge.quality;

import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Function;

import org.devlive.devforge.bridge.BridgeException;
import org.devlive.devforge.bridge.BridgeService;
import org.devlive.devforge.bridge.Call;

/**
 * Checks a file in the sidecar: {@code java-quality/check} with {@code {jars, tool, project, rules,
 * source}}, each but {@code jars} a list of strings (see {@link Job}), answers {@code {findings}}.
 * Each tool is loaded from its {@code jars} once, apart from the others and their libraries.
 */
public final class QualityService implements BridgeService {
    private final Map<List<String>, Function<Object, Object>> loaded = new ConcurrentHashMap<>();

    @Override
    public String name() {
        return "java-quality";
    }

    @Override
    public Object call(String method, Map<String, Object> params, Call call) throws Exception {
        if (!"check".equals(method)) {
            throw new BridgeException("bridge.method-unknown").with("method", "java-quality/" + method);
        }
        Map<String, List<String>> values = new LinkedHashMap<>();
        params.forEach((key, value) -> values.put(key, strings(value)));
        Function<Object, Object> tool = loaded.computeIfAbsent(values.remove("jars"), QualityService::load);
        Thread thread = Thread.currentThread();
        ClassLoader before = thread.getContextClassLoader();
        thread.setContextClassLoader(tool.getClass().getClassLoader());
        try {
            return Map.of("findings", tool.apply(values));
        } finally {
            thread.setContextClassLoader(before);
        }
    }

    private static List<String> strings(Object value) {
        List<String> strings = new ArrayList<>();
        if (value instanceof List<?> list) {
            list.forEach(item -> strings.add(String.valueOf(item)));
        }
        return strings;
    }

    @SuppressWarnings("unchecked")
    private static Function<Object, Object> load(List<String> jars) {
        try {
            List<URL> urls = new ArrayList<>();
            urls.add(QualityService.class.getProtectionDomain().getCodeSource().getLocation());
            for (String jar : jars) {
                urls.add(Path.of(jar).toUri().toURL());
            }
            // Kept for as long as the sidecar runs.
            ClassLoader loader = new URLClassLoader(
                    urls.toArray(URL[]::new), ClassLoader.getPlatformClassLoader());
            return (Function<Object, Object>) loader
                    .loadClass("org.devlive.devforge.quality.Findings")
                    .getDeclaredConstructor()
                    .newInstance();
        } catch (Exception | LinkageError failure) {
            throw new IllegalStateException(failure.toString(), failure);
        }
    }
}
