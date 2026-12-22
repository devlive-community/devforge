package org.devlive.devforge.googleformat.bridge;

import java.util.Map;

import com.google.googlejavaformat.java.Formatter;
import com.google.googlejavaformat.java.FormatterException;
import com.google.googlejavaformat.java.JavaFormatterOptions;

import org.devlive.devforge.bridge.BridgeException;
import org.devlive.devforge.bridge.BridgeService;
import org.devlive.devforge.bridge.Call;

/**
 * The Google Java Format plugin's work in the JVM sidecar: {@code google-format/format} with
 * {@code {text, style, fixImports}} answers {@code {text}}, or {@code {broken: true}} for a text
 * with syntax errors.
 */
public final class GoogleFormatService implements BridgeService {
    @Override
    public String name() {
        return "google-format";
    }

    @Override
    public Object call(String method, Map<String, Object> params, Call call) throws Exception {
        if (!"format".equals(method)) {
            throw new BridgeException("bridge.method-unknown")
                    .with("method", "google-format/" + method);
        }
        JavaFormatterOptions.Style style = "aosp".equals(params.get("style"))
                ? JavaFormatterOptions.Style.AOSP
                : JavaFormatterOptions.Style.GOOGLE;
        Formatter formatter =
                new Formatter(JavaFormatterOptions.builder().style(style).build());
        String text = String.valueOf(params.get("text"));
        try {
            return Map.of("text", Boolean.TRUE.equals(params.get("fixImports"))
                    ? formatter.formatSourceAndFixImports(text)
                    : formatter.formatSource(text));
        } catch (FormatterException broken) {
            return Map.of("broken", true);
        }
    }
}
