package org.devlive.devforge.decompiler.bridge;

import java.util.Map;

import org.devlive.devforge.bridge.BridgeException;
import org.devlive.devforge.bridge.BridgeService;
import org.devlive.devforge.bridge.Call;

/**
 * The Java decompiler plugin's work in the JVM sidecar: {@code decompiler/decompile} turns a
 * class file, with its nested classes, into Java source (see {@link Decompile}).
 */
public final class DecompilerService implements BridgeService {
    @Override
    public String name() {
        return "decompiler";
    }

    @Override
    public Object call(String method, Map<String, Object> params, Call call) throws Exception {
        if ("decompile".equals(method)) {
            return Map.of("text", Decompile.of(params).run());
        }
        throw new BridgeException("bridge.method-unknown").with("method", "decompiler/" + method);
    }
}
