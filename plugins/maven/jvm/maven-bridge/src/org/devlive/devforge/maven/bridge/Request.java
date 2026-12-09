package org.devlive.devforge.maven.bridge;

import java.io.File;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

import org.devlive.devforge.bridge.BridgeException;

/**
 * What {@code maven/import} is asked: {@code {poms, localRepository, offline?, mirrors?:
 * [{id, url, mirrorOf}], userProperties?, activeProfiles?, inactiveProfiles?}}, the POM files
 * being the project's modules, as the plugin found them.
 */
record Request(
        List<File> poms,
        File localRepository,
        boolean offline,
        List<Mirror> mirrors,
        Map<String, String> userProperties,
        List<String> activeProfiles,
        List<String> inactiveProfiles) {

    /** A mirror of the user's {@code settings.xml}. */
    record Mirror(String id, String url, String mirrorOf) {
    }

    static Request of(Map<String, Object> params) throws BridgeException {
        List<File> poms = new ArrayList<>();
        for (Object pom : list(params, "poms")) {
            poms.add(new File(text(pom, "poms")));
        }
        if (poms.isEmpty()) {
            throw new BridgeException("bridge.params-invalid").with("reason", "poms is empty");
        }
        File repository = new File(text(params.get("localRepository"), "localRepository"));
        List<Mirror> mirrors = new ArrayList<>();
        for (Object entry : list(params, "mirrors")) {
            if (entry instanceof Map<?, ?> mirror) {
                mirrors.add(new Mirror(
                        text(mirror.get("id"), "mirrors.id"),
                        text(mirror.get("url"), "mirrors.url"),
                        text(mirror.get("mirrorOf"), "mirrors.mirrorOf")));
            }
        }
        Map<String, String> user = new LinkedHashMap<>();
        if (params.get("userProperties") instanceof Map<?, ?> given) {
            for (Map.Entry<?, ?> entry : given.entrySet()) {
                user.put(String.valueOf(entry.getKey()), String.valueOf(entry.getValue()));
            }
        }
        return new Request(
                poms,
                repository,
                Boolean.TRUE.equals(params.get("offline")),
                mirrors,
                user,
                texts(params, "activeProfiles"),
                texts(params, "inactiveProfiles"));
    }

    private static List<?> list(Map<String, Object> params, String name) throws BridgeException {
        Object value = params.get(name);
        if (value == null) {
            return List.of();
        }
        if (value instanceof List<?> list) {
            return list;
        }
        throw new BridgeException("bridge.params-invalid").with("reason", name + " is not a list");
    }

    private static List<String> texts(Map<String, Object> params, String name)
            throws BridgeException {
        List<String> out = new ArrayList<>();
        for (Object value : list(params, name)) {
            out.add(text(value, name));
        }
        return out;
    }

    private static String text(Object value, String name) throws BridgeException {
        if (value instanceof String text && !text.isEmpty()) {
            return text;
        }
        throw new BridgeException("bridge.params-invalid").with("reason", name + " is not a text");
    }
}
