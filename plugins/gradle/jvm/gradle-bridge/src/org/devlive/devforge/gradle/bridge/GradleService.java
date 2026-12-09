package org.devlive.devforge.gradle.bridge;

import java.util.Map;

import org.devlive.devforge.bridge.BridgeException;
import org.devlive.devforge.bridge.BridgeService;
import org.devlive.devforge.bridge.Call;

/**
 * The Gradle plugin's work in the JVM sidecar: {@code gradle/import} reads a build the way
 * Gradle sees it, through its Tooling API (see {@link Importer}).
 */
public final class GradleService implements BridgeService {
    @Override
    public String name() {
        return "gradle";
    }

    @Override
    public Object call(String method, Map<String, Object> params, Call call) throws Exception {
        if ("import".equals(method)) {
            return new Importer(params, call).run();
        }
        throw new BridgeException("bridge.method-unknown").with("method", "gradle/" + method);
    }
}
