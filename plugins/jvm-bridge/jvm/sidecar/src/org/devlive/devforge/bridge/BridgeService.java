package org.devlive.devforge.bridge;

import java.util.Map;

/**
 * Work the sidecar does for a plugin, found with {@link java.util.ServiceLoader} in the jars on
 * its class path (each listed in {@code META-INF/services/org.devlive.devforge.bridge.BridgeService}).
 * A request {@code <name>/<method>} goes to the service with that name. Calls come on threads of
 * their own and may run at the same time.
 */
public interface BridgeService {
    /** The first part of the methods it answers; unique among the loaded services. */
    String name();

    /**
     * Answers {@code method} (without the service's name) with a JSON value (see {@link Json});
     * throws {@link BridgeException} for a failure the user should read about, anything else for
     * a bug.
     */
    Object call(String method, Map<String, Object> params, Call call) throws Exception;
}
