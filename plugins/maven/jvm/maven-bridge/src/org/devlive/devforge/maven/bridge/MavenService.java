package org.devlive.devforge.maven.bridge;

import java.util.Map;

import org.devlive.devforge.bridge.BridgeException;
import org.devlive.devforge.bridge.BridgeService;
import org.devlive.devforge.bridge.Call;

/**
 * The Maven plugin's work in the JVM sidecar: {@code maven/import} reads a project the way
 * Maven does (see {@link Importer}).
 */
public final class MavenService implements BridgeService {
    @Override
    public String name() {
        return "maven";
    }

    @Override
    public Object call(String method, Map<String, Object> params, Call call) throws Exception {
        if ("import".equals(method)) {
            return new Importer(Request.of(params), call).run();
        }
        throw new BridgeException("bridge.method-unknown").with("method", "maven/" + method);
    }
}
