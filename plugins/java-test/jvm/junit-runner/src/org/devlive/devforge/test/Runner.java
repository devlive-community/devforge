package org.devlive.devforge.test;

import java.io.FileDescriptor;
import java.io.FileOutputStream;
import java.io.PrintStream;
import java.io.UnsupportedEncodingException;
import java.lang.reflect.Method;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;

import org.junit.platform.engine.DiscoverySelector;
import org.junit.platform.engine.discovery.DiscoverySelectors;
import org.junit.platform.engine.discovery.PackageNameFilter;
import org.junit.platform.launcher.Launcher;
import org.junit.platform.launcher.core.LauncherDiscoveryRequestBuilder;
import org.junit.platform.launcher.core.LauncherFactory;

/**
 * Runs tests on the JUnit Platform and reports them on standard output, one event per line
 * (see {@link Reporter}). What runs:
 *
 * <ul>
 *   <li>{@code --class <name>}: a test class;
 *   <li>{@code --method <class>#<method>}: one test method;
 *   <li>{@code --package <name>}: the tests in a package (and below) of the class path roots;
 *   <li>{@code --root <folder>}: the tests in a class path root (the module's test classes);
 *   <li>{@code --id <unique id>}: one test, as an earlier run reported it (to run it again).
 * </ul>
 *
 * Exits with 0 when every test passed, 1 when one failed, 2 when the tests could not run.
 */
public final class Runner {
    private Runner() {}

    /**
     * Adds the methods called {@code name} of the class, whatever they take, as a parameterized
     * test takes arguments: its own, else those of the nearest class it inherits them from.
     */
    private static void addMethods(List<DiscoverySelector> selectors, String className, String name) {
        try {
            Class<?> test = Class.forName(className, false, Thread.currentThread().getContextClassLoader());
            for (Class<?> type = test; type != null; type = type.getSuperclass()) {
                int before = selectors.size();
                for (Method method : type.getDeclaredMethods()) {
                    if (method.getName().equals(name) && !method.isSynthetic()) {
                        selectors.add(DiscoverySelectors.selectMethod(test, method));
                    }
                }
                if (selectors.size() > before) {
                    return;
                }
            }
        } catch (ClassNotFoundException e) {
            // Selected by name below, for JUnit to report.
        } catch (LinkageError e) {
            // The same.
        }
        selectors.add(DiscoverySelectors.selectMethod(className, name));
    }

    public static void main(String[] args) throws UnsupportedEncodingException {
        List<DiscoverySelector> selectors = new ArrayList<DiscoverySelector>();
        Set<Path> roots = new LinkedHashSet<Path>();
        List<String> packages = new ArrayList<String>();
        for (int i = 0; i + 1 < args.length; i += 2) {
            String value = args[i + 1];
            String option = args[i];
            if ("--class".equals(option)) {
                selectors.add(DiscoverySelectors.selectClass(value));
            } else if ("--method".equals(option)) {
                int hash = value.indexOf('#');
                addMethods(selectors, value.substring(0, hash), value.substring(hash + 1));
            } else if ("--package".equals(option)) {
                packages.add(value);
            } else if ("--root".equals(option)) {
                roots.add(Paths.get(value));
            } else if ("--id".equals(option)) {
                selectors.add(DiscoverySelectors.selectUniqueId(value));
            } else {
                System.err.println("devforge test runner: unknown option " + option);
                System.exit(2);
            }
        }
        LauncherDiscoveryRequestBuilder request = LauncherDiscoveryRequestBuilder.request();
        if (!roots.isEmpty() && selectors.isEmpty()) {
            request.selectors(DiscoverySelectors.selectClasspathRoots(roots));
        }
        if (!packages.isEmpty()) {
            if (roots.isEmpty()) {
                for (String name : packages) {
                    selectors.add(DiscoverySelectors.selectPackage(name));
                }
            } else {
                request.filters(PackageNameFilter.includePackageNames(packages));
            }
        }
        request.selectors(selectors);

        // Events go straight to the output, past what tests do to System.out.
        PrintStream events = new PrintStream(new FileOutputStream(FileDescriptor.out), true, "UTF-8");
        Reporter reporter = new Reporter(events);
        Launcher launcher;
        try {
            launcher = LauncherFactory.create();
        } catch (RuntimeException e) {
            System.err.println("devforge test runner: no test engine on the class path (" + e.getMessage() + ")");
            System.exit(2);
            return;
        }
        launcher.execute(request.build(), reporter);
        events.flush();
        System.out.flush();
        System.exit(reporter.failed() ? 1 : 0);
    }
}
