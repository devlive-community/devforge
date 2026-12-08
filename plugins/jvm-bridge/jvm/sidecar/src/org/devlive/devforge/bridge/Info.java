package org.devlive.devforge.bridge;

import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * The built-in service {@code bridge}: {@code bridge/info} answers the runtime and the services
 * loaded; {@code bridge/ping} answers its params. ({@code bridge/shutdown} is the sidecar's own.)
 */
final class Info implements BridgeService {
    static final String NAME = "bridge";
    /** The protocol's version; the plugin checks it after starting the sidecar. */
    static final int PROTOCOL = 1;
    private final Map<String, BridgeService> services;

    Info(Map<String, BridgeService> services) {
        this.services = services;
    }

    @Override
    public String name() {
        return NAME;
    }

    @Override
    public Object call(String method, Map<String, Object> params, Call call) throws BridgeException {
        switch (method) {
            case "info" -> {
                Map<String, Object> info = new LinkedHashMap<>();
                info.put("protocol", PROTOCOL);
                info.put("javaVersion", System.getProperty("java.version"));
                info.put("javaVendor", System.getProperty("java.vendor"));
                info.put("javaHome", System.getProperty("java.home"));
                info.put("pid", ProcessHandle.current().pid());
                List<String> names = services.keySet().stream().sorted().toList();
                info.put("services", names);
                return info;
            }
            case "ping" -> {
                return params;
            }
            default -> throw new BridgeException("bridge.method-unknown").with("method", NAME + "/" + method);
        }
    }
}
