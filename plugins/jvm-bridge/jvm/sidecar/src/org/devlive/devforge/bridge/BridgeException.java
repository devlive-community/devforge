package org.devlive.devforge.bridge;

import java.util.LinkedHashMap;
import java.util.Map;

/**
 * A failure the IDE shows in the user's language: a code (such as {@code maven.pom-invalid})
 * whose text the calling plugin's messages hold as {@code error.<code>}, and its parameters.
 */
public class BridgeException extends Exception {
    private static final long serialVersionUID = 1L;
    private final String code;
    private final transient Map<String, Object> params = new LinkedHashMap<>();

    public BridgeException(String code) {
        super(code);
        this.code = code;
    }

    /** Adds a parameter; answers this exception. */
    public BridgeException with(String name, Object value) {
        params.put(name, value == null ? "" : value);
        return this;
    }

    public String code() {
        return code;
    }

    public Map<String, Object> params() {
        return params;
    }
}
