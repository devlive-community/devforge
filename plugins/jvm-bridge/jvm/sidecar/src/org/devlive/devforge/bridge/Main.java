package org.devlive.devforge.bridge;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.PrintStream;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.ServiceLoader;

/**
 * The JVM sidecar's entry point. Standard input and output carry the protocol (see
 * {@link Sidecar}); {@code System.out} is pointed at standard error first, so nothing a service
 * prints can break the stream. The services are the built-in {@code bridge} and every
 * {@link BridgeService} on the class path.
 */
public final class Main {
    private Main() {
    }

    public static void main(String[] args) throws Exception {
        OutputStream channel = new BufferedOutputStream(new FileOutputStream(FileDescriptor.out));
        InputStream input = new BufferedInputStream(System.in);
        System.setOut(new PrintStream(new FileOutputStream(FileDescriptor.err), true, "UTF-8"));

        Map<String, BridgeService> services = new LinkedHashMap<>();
        Map<String, String> clashes = new LinkedHashMap<>();
        for (BridgeService service : ServiceLoader.load(BridgeService.class)) {
            String name = service.name();
            if (name == null || name.isEmpty() || name.contains("/") || name.equals(Info.NAME)
                    || services.containsKey(name)) {
                clashes.put(service.getClass().getName(), String.valueOf(name));
                continue;
            }
            services.put(name, service);
        }
        Info info = new Info(services);
        services.put(Info.NAME, info);
        Sidecar sidecar = new Sidecar(input, channel, services);
        clashes.forEach((type, name) ->
                sidecar.log("warn", "service " + type + " left out: name '" + name + "' is taken or invalid"));
        sidecar.serve();
        System.exit(0);
    }
}
