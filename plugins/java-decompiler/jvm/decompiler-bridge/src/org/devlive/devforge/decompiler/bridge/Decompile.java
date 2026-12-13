package org.devlive.devforge.decompiler.bridge;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.Base64;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.jar.Manifest;

import org.devlive.devforge.bridge.BridgeException;
import org.jetbrains.java.decompiler.main.decompiler.BaseDecompiler; // df-allow: forbidden-words Vineflower's own package name
import org.jetbrains.java.decompiler.main.extern.IContextSource; // df-allow: forbidden-words Vineflower's own package name
import org.jetbrains.java.decompiler.main.extern.IFernflowerLogger; // df-allow: forbidden-words Vineflower's own package name
import org.jetbrains.java.decompiler.main.extern.IFernflowerPreferences; // df-allow: forbidden-words Vineflower's own package name
import org.jetbrains.java.decompiler.main.extern.IResultSaver; // df-allow: forbidden-words Vineflower's own package name

/**
 * One class decompiled by Vineflower: {@code {classes: [{name, bytes}], main}}, where each
 * {@code name} is a class file's path in its archive ({@code org/a/B.class}), {@code bytes} its
 * content in base64, and {@code main} the top-level class wanted ({@code org/a/B}); the nested
 * classes given are written inside it. Answers its Java source.
 */
final class Decompile {
    private final Map<String, byte[]> classes;
    private final String main;

    private Decompile(Map<String, byte[]> classes, String main) {
        this.classes = classes;
        this.main = main;
    }

    @SuppressWarnings("unchecked")
    static Decompile of(Map<String, Object> params) throws BridgeException {
        Object main = params.get("main");
        Object given = params.get("classes");
        if (!(main instanceof String) || !(given instanceof List)) {
            throw new BridgeException("decompiler.request-invalid");
        }
        Map<String, byte[]> classes = new LinkedHashMap<>();
        for (Object item : (List<Object>) given) {
            if (!(item instanceof Map)) {
                throw new BridgeException("decompiler.request-invalid");
            }
            Map<String, Object> entry = (Map<String, Object>) item;
            Object name = entry.get("name");
            Object bytes = entry.get("bytes");
            if (!(name instanceof String) || !(bytes instanceof String)) {
                throw new BridgeException("decompiler.request-invalid");
            }
            classes.put(strip((String) name), Base64.getDecoder().decode((String) bytes));
        }
        return new Decompile(classes, strip((String) main));
    }

    private static String strip(String name) {
        return name.endsWith(IContextSource.CLASS_SUFFIX)
            ? name.substring(0, name.length() - IContextSource.CLASS_SUFFIX.length())
            : name;
    }

    String run() throws BridgeException {
        if (!classes.containsKey(main)) {
            throw new BridgeException("decompiler.class-missing").with("class", main);
        }
        Map<String, String> written = new HashMap<>();
        Map<String, Object> options = new HashMap<>();
        options.put(IFernflowerPreferences.DECOMPILE_GENERIC_SIGNATURES, "1");
        options.put(IFernflowerPreferences.REMOVE_SYNTHETIC, "1");
        options.put(IFernflowerPreferences.REMOVE_BRIDGE, "1");
        options.put(IFernflowerPreferences.INDENT_STRING, "    ");
        options.put(IFernflowerPreferences.THREADS, "1");
        BaseDecompiler decompiler = new BaseDecompiler(NO_FILES, options, IFernflowerLogger.NO_OP);
        decompiler.addSource(new Source(written));
        decompiler.decompileContext();
        String text = written.get(main);
        if (text == null && written.size() == 1) {
            // The class is named in its class file otherwise than it was given.
            text = written.values().iterator().next();
        }
        if (text == null) {
            throw new BridgeException("decompiler.failed").with("class", main);
        }
        return text;
    }

    /** The classes given, as Vineflower reads them; what it writes goes to {@code written}. */
    private final class Source implements IContextSource {
        private final Map<String, String> written;

        Source(Map<String, String> written) {
            this.written = written;
        }

        @Override
        public String getName() {
            return "decompiled";
        }

        @Override
        public Entries getEntries() {
            List<Entry> entries = new ArrayList<>();
            for (String name : classes.keySet()) {
                entries.add(Entry.atBase(name));
            }
            return new Entries(entries, List.of(), List.of());
        }

        @Override
        public InputStream getInputStream(String resource) throws IOException {
            byte[] bytes = classes.get(strip(resource));
            if (bytes == null) {
                throw new IOException("no class " + resource);
            }
            return new ByteArrayInputStream(bytes);
        }

        @Override
        public IOutputSink createOutputSink(IResultSaver saver) {
            return new IOutputSink() {
                @Override
                public void begin() {}

                @Override
                public void acceptClass(String qualifiedName, String fileName, String content, int[] mapping) {
                    if (content != null) {
                        written.put(qualifiedName, content);
                    }
                }

                @Override
                public void acceptDirectory(String directory) {}

                @Override
                public void acceptOther(String path) {}

                @Override
                public void close() {}
            };
        }
    }

    /** Vineflower writes nothing to disk: what it decompiles goes to the output sink. */
    private static final IResultSaver NO_FILES = new IResultSaver() {
        @Override
        public void saveFolder(String path) {}

        @Override
        public void copyFile(String source, String path, String entryName) {}

        @Override
        public void saveClassFile(String path, String qualifiedName, String entryName, String content, int[] mapping) {}

        @Override
        public void createArchive(String path, String archiveName, Manifest manifest) {}

        @Override
        public void saveDirEntry(String path, String archiveName, String entryName) {}

        @Override
        public void copyEntry(String source, String path, String archiveName, String entry) {}

        @Override
        public void saveClassEntry(String path, String archiveName, String qualifiedName, String entryName, String content) {}

        @Override
        public void closeArchive(String path, String archiveName) {}
    };
}
